use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use kterm_voice::{
    ensure_kokoro, ensure_model, status_text, to_16k, Gate, Input, Output, Recognizer, Segmenter, Sentences, Speaker,
    Speech, SpeechSettings, State,
};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_QUEUED_AUDIO_CHUNKS: usize = 4096;
const SPEECH_RELEASE: Duration = Duration::from_secs(5 * 60);
const MAX_PENDING_SENTENCES: usize = 32;

static QUEUED_AUDIO: AtomicUsize = AtomicUsize::new(0);

enum Message {
    Audio(Option<Vec<f32>>),
    Input(Input),
    Loaded(Result<Recognizer, String>),
    SpeakerLoaded(Result<Speaker, String>),
    ReleaseSpeech(u64),
    AudioError(String),
    SpeechError,
    Speaking(bool),
}

fn emit(output: Output) {
    let _ = writeln!(std::io::stdout().lock(), "{}", output.to_line());
}

fn status(state: State, detail: &str) {
    emit(Output::Status(status_text(state, detail)));
}

fn exit_now(code: i32) -> ! {
    let _ = std::io::stdout().flush();
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(not(unix))]
    std::process::exit(code)
}

fn finish() -> ! {
    emit(Output::Status(String::new()));
    exit_now(0);
}

fn fail(message: String) -> ! {
    status(State::Error, &message);
    exit_now(1);
}

fn build<T>(device: &cpal::Device, config: StreamConfig, tx: Sender<Message>, gate: Arc<Mutex<Gate>>) -> Result<Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let (channels, rate) = (config.channels, config.sample_rate);
    let errors = tx.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _: &_| {
            if QUEUED_AUDIO.load(Ordering::SeqCst) >= MAX_QUEUED_AUDIO_CHUNKS {
                return;
            }
            let open = gate.lock().unwrap().is_open(Instant::now());
            let audio = open.then(|| to_16k(&data.iter().map(|s| s.to_sample::<f32>()).collect::<Vec<_>>(), channels, rate));
            if tx.send(Message::Audio(audio)).is_ok() {
                QUEUED_AUDIO.fetch_add(1, Ordering::SeqCst);
            }
        },
        move |e| {
            let _ = errors.send(Message::AudioError(e.to_string()));
        },
        None,
    )
}

fn open_stream(tx: Sender<Message>, gate: Arc<Mutex<Gate>>) -> Result<Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("no microphone found")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, tx, gate),
        SampleFormat::I16 => build::<i16>(&device, config, tx, gate),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn load(tx: Sender<Message>) {
    std::thread::spawn(move || {
        let result = ensure_model(|percent| status(State::Downloading, &format!("{percent}%"))).and_then(|model| {
            status(State::Loading, "");
            Recognizer::load(&model)
        });
        let _ = tx.send(Message::Loaded(result));
    });
}

fn load_speaker(loading: &mut bool, tx: &Sender<Message>, settings: &SpeechSettings) {
    *loading = true;
    let (tx, settings) = (tx.clone(), settings.clone());
    std::thread::spawn(move || {
        let result = ensure_kokoro(|percent| status(State::Downloading, &format!("voice {percent}%"))).and_then(|dir| {
            status(State::Loading, "voice");
            Speaker::load(&dir, &settings)
        });
        let _ = tx.send(Message::SpeakerLoaded(result));
    });
}

fn start_turn(
    speech: Option<&Speech>,
    sentences: &mut Sentences,
    turn: &mut Option<String>,
    pending: &mut Vec<String>,
    id: Option<String>,
) {
    if let Some(speech) = speech {
        speech.stop();
    }
    (*sentences, *turn) = (Sentences::default(), id);
    pending.clear();
}

fn release_speech_later(tx: Sender<Message>, mode: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(SPEECH_RELEASE);
        let _ = tx.send(Message::ReleaseSpeech(mode));
    });
}

fn main() {
    let (tx, rx) = mpsc::channel();
    let inputs = tx.clone();
    std::thread::spawn(move || {
        let mut started = false;
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match Input::parse(&line) {
                Some(Input::Command(name)) if name == "toggle" && started => finish(),
                Some(input) => {
                    started |= matches!(&input, Input::Command(name) if name == "toggle");
                    let _ = inputs.send(Message::Input(input));
                }
                None => {}
            }
        }
        finish();
    });

    let mut focused = true;
    let mut recognizer: Option<Recognizer> = None;
    let mut stream: Option<Stream> = None;
    let mut segmenter = Segmenter::new();
    let settings = SpeechSettings::from_env();
    let gate = Arc::new(Mutex::new(Gate::new(Duration::from_millis(settings.guard_ms))));
    let (mut speech, mut speech_loading, mut mode, mut active) = (None::<Speech>, false, 0u64, false);
    let (mut sentences, mut turn, mut pending) = (Sentences::default(), None::<String>, Vec::<String>::new());

    for message in rx {
        match message {
            Message::Input(Input::Command(name)) if name == "toggle" => load(tx.clone()),
            Message::Input(Input::Command(_)) => {}
            Message::Input(Input::Mode(now)) => {
                if !settings.enabled {
                    continue;
                }
                (active, mode) = (now, mode + 1);
                if active && speech.is_none() && !speech_loading {
                    load_speaker(&mut speech_loading, &tx, &settings);
                } else if !active {
                    start_turn(speech.as_ref(), &mut sentences, &mut turn, &mut pending, None);
                    release_speech_later(tx.clone(), mode);
                }
            }
            Message::Input(Input::Reply { turn: id, text, done }) => {
                if !active {
                    continue;
                }
                if turn.as_ref() != Some(&id) {
                    start_turn(speech.as_ref(), &mut sentences, &mut turn, &mut pending, Some(id));
                }
                let mut ready = sentences.push(&text);
                if done {
                    ready.extend(sentences.finish());
                }
                if let Some(speech) = &speech {
                    ready.into_iter().for_each(|sentence| speech.speak(sentence));
                } else if speech_loading {
                    let room = MAX_PENDING_SENTENCES.saturating_sub(pending.len());
                    pending.extend(ready.into_iter().take(room));
                }
            }
            Message::SpeakerLoaded(result) => {
                speech_loading = false;
                let queued = std::mem::take(&mut pending);
                let started = result.and_then(|speaker| {
                    if speaker.voice_fallback {
                        emit(Output::Notice(format!("voice: unknown voice \"{}\", using the default", settings.voice)));
                    }
                    let (speaking, errors) = (tx.clone(), tx.clone());
                    Speech::start(
                        speaker,
                        gate.clone(),
                        move |active| {
                            let _ = speaking.send(Message::Speaking(active));
                        },
                        move || {
                            let _ = errors.send(Message::SpeechError);
                        },
                    )
                });
                match started {
                    Ok(started) => {
                        if active {
                            queued.into_iter().for_each(|sentence| started.speak(sentence));
                        }
                        speech = Some(started);
                    }
                    Err(e) => emit(Output::Notice(format!("voice: speech unavailable: {e}"))),
                }
                if !active {
                    release_speech_later(tx.clone(), mode);
                }
                if recognizer.is_some() {
                    status(if stream.is_some() { State::Listening } else { State::Paused }, "");
                }
            }
            Message::ReleaseSpeech(at) => {
                if at == mode && !active {
                    speech = None;
                }
            }
            Message::Input(Input::Focus(now)) => {
                focused = now;
                if recognizer.is_none() {
                    continue;
                }
                if !focused && stream.is_some() {
                    stream = None;
                    segmenter = Segmenter::new();
                    status(State::Paused, "");
                } else if focused && stream.is_none() {
                    stream = Some(open_stream(tx.clone(), gate.clone()).unwrap_or_else(|e| fail(e)));
                    status(State::Listening, "");
                }
            }
            Message::Loaded(result) => {
                recognizer = Some(result.unwrap_or_else(|e| fail(e)));
                if focused {
                    stream = Some(open_stream(tx.clone(), gate.clone()).unwrap_or_else(|e| fail(e)));
                    status(State::Listening, "");
                } else {
                    status(State::Paused, "");
                }
            }
            Message::Audio(audio) => {
                QUEUED_AUDIO.fetch_sub(1, Ordering::SeqCst);
                let (Some(recognizer), Some(_)) = (recognizer.as_mut(), stream.as_ref()) else { continue };
                let Some(samples) = audio else {
                    segmenter = Segmenter::new();
                    continue;
                };
                for utterance in segmenter.push(&samples) {
                    status(State::Transcribing, "");
                    match recognizer.transcribe(&utterance) {
                        Ok(Some(text)) => emit(Output::InsertText(text)),
                        Ok(None) => {}
                        Err(e) => eprintln!("transcription failed: {e}"),
                    }
                    status(State::Listening, "");
                }
            }
            Message::SpeechError => {
                if let Some(old) = speech.take() {
                    old.stop();
                    if active {
                        load_speaker(&mut speech_loading, &tx, &settings);
                    }
                }
            }
            Message::Speaking(active) => emit(Output::Speaking(active)),
            Message::AudioError(e) => {
                eprintln!("audio error: {e}");
                if stream.take().is_some() {
                    stream = Some(open_stream(tx.clone(), gate.clone()).unwrap_or_else(|e| fail(e)));
                }
            }
        }
    }
}
