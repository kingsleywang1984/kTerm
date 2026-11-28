use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use kshell_voice::{to_16k, Command, Event, Recognizer, Segmenter, State};
use std::io::BufRead;
use std::path::Path;
use std::sync::mpsc::{self, SyncSender};

const QUEUE_CHUNKS: usize = 256;

enum Message {
    Audio(Vec<f32>),
    Command(Command),
    Eof,
}

fn emit(event: Event) {
    println!("{}", event.to_line());
}

fn emit_state(state: State) {
    emit(Event::State { state });
}

fn fail(message: String) -> ! {
    emit(Event::Error { message });
    std::process::exit(1);
}

fn build<T>(device: &cpal::Device, config: StreamConfig, tx: SyncSender<Message>) -> Result<Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let (channels, rate) = (config.channels, config.sample_rate);
    device.build_input_stream(
        config,
        move |data: &[T], _: &_| {
            let floats: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
            let _ = tx.try_send(Message::Audio(to_16k(&floats, channels, rate)));
        },
        |e| eprintln!("audio error: {e}"),
        None,
    )
}

fn open_stream(tx: SyncSender<Message>) -> Result<Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("no microphone found")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, tx),
        SampleFormat::I16 => build::<i16>(&device, config, tx),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn main() {
    let model = std::env::args().nth(1).unwrap_or_else(|| fail("usage: kshell-voice <model>".into()));
    emit_state(State::Loading);
    let mut recognizer = Recognizer::load(Path::new(&model)).unwrap_or_else(|e| fail(e));

    let (tx, rx) = mpsc::sync_channel(QUEUE_CHUNKS);
    let commands = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Some(command) = Command::parse(&line) {
                let _ = commands.send(Message::Command(command));
            }
        }
        let _ = commands.send(Message::Eof);
    });

    let mut stream = Some(open_stream(tx.clone()).unwrap_or_else(|e| fail(e)));
    let mut segmenter = Segmenter::new();
    emit_state(State::Listening);

    for message in rx {
        match message {
            Message::Audio(samples) if stream.is_some() => {
                for utterance in segmenter.push(&samples) {
                    emit_state(State::Transcribing);
                    match recognizer.transcribe(&utterance) {
                        Ok(Some(text)) => emit(Event::Text { text }),
                        Ok(None) => {}
                        Err(e) => eprintln!("transcription failed: {e}"),
                    }
                    emit_state(State::Listening);
                }
            }
            Message::Audio(_) => {}
            Message::Command(Command::Pause) => {
                stream = None;
                segmenter = Segmenter::new();
                emit_state(State::Paused);
            }
            Message::Command(Command::Resume) => {
                if stream.is_none() {
                    stream = Some(open_stream(tx.clone()).unwrap_or_else(|e| fail(e)));
                }
                emit_state(State::Listening);
            }
            Message::Eof => break,
        }
    }
}
