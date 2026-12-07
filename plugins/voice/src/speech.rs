use crate::resample::resample;
use crate::speech_text::{clean, SpeechSettings};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig, OfflineTtsModelConfig};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const END_TIMEOUT: Duration = Duration::from_secs(2);
const THREADS: i32 = 4;
const SPEAKERS: &[&str] = &[
    "af_maple", "af_sol", "bf_vale", "zf_001", "zf_002", "zf_003", "zf_004", "zf_005", "zf_006", "zf_007", "zf_008",
    "zf_017", "zf_018", "zf_019", "zf_021", "zf_022", "zf_023", "zf_024", "zf_026", "zf_027", "zf_028", "zf_032",
    "zf_036", "zf_038", "zf_039", "zf_040", "zf_042", "zf_043", "zf_044", "zf_046", "zf_047", "zf_048", "zf_049",
    "zf_051", "zf_059", "zf_060", "zf_067", "zf_070", "zf_071", "zf_072", "zf_073", "zf_074", "zf_075", "zf_076",
    "zf_077", "zf_078", "zf_079", "zf_083", "zf_084", "zf_085", "zf_086", "zf_087", "zf_088", "zf_090", "zf_092",
    "zf_093", "zf_094", "zf_099", "zm_009", "zm_010", "zm_011", "zm_012", "zm_013", "zm_014", "zm_015", "zm_016",
    "zm_020", "zm_025", "zm_029", "zm_030", "zm_031", "zm_033", "zm_034", "zm_035", "zm_037", "zm_041", "zm_045",
    "zm_050", "zm_052", "zm_053", "zm_054", "zm_055", "zm_056", "zm_057", "zm_058", "zm_061", "zm_062", "zm_063",
    "zm_064", "zm_065", "zm_066", "zm_068", "zm_069", "zm_080", "zm_081", "zm_082", "zm_089", "zm_091", "zm_095",
    "zm_096", "zm_097", "zm_098", "zm_100",
];

pub struct Gate {
    guard: Duration,
    closed_until: Option<Instant>,
}

impl Gate {
    pub fn new(guard: Duration) -> Self {
        Self { guard, closed_until: None }
    }

    pub fn playing(&mut self, now: Instant, remaining: Duration) {
        self.closed_until = Some(now + remaining + END_TIMEOUT);
    }

    pub fn ended(&mut self, now: Instant) {
        self.closed_until = Some(now + self.guard);
    }

    pub fn is_open(&self, now: Instant) -> bool {
        self.closed_until.is_none_or(|t| now >= t)
    }
}

fn speaker_id(speakers: &[&str], voice: &str, default: &str) -> (i32, bool) {
    let index = |name: &str| speakers.iter().position(|s| *s == name);
    match index(voice) {
        Some(id) => (id as i32, true),
        None => (index(default).unwrap_or(0) as i32, false),
    }
}

pub struct Speaker {
    tts: OfflineTts,
    sid: i32,
    speed: f32,
    words: HashSet<String>,
    pub voice_fallback: bool,
}

impl Speaker {
    pub fn load(dir: &Path, settings: &SpeechSettings) -> Result<Self, String> {
        let files = |names: &[&str]| names.iter().map(|n| dir.join(n).to_string_lossy().into_owned()).collect::<Vec<_>>().join(",");
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                kokoro: OfflineTtsKokoroModelConfig {
                    model: Some(files(&["model.onnx"])),
                    voices: Some(files(&["voices.bin"])),
                    tokens: Some(files(&["tokens.txt"])),
                    lexicon: Some(files(&["lexicon-us-en.txt", "lexicon-zh.txt"])),
                    length_scale: 1.0,
                    ..Default::default()
                },
                num_threads: THREADS,
                ..Default::default()
            },
            rule_fsts: Some(files(&["phone-zh.fst", "date-zh.fst", "number-zh.fst"])),
            ..Default::default()
        };
        let tts = OfflineTts::create(&config).ok_or("cannot load the speech model")?;
        let lexicon = std::fs::read_to_string(dir.join("lexicon-us-en.txt")).map_err(|e| e.to_string())?;
        let words = lexicon.lines().filter_map(|line| line.split_whitespace().next()).map(str::to_string).collect();
        let (sid, known) = speaker_id(SPEAKERS, &settings.voice, &SpeechSettings::default().voice);
        Ok(Self { tts, sid, speed: settings.speed, words, voice_fallback: !known })
    }

    pub fn known(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    pub fn synthesize(&self, text: &str, rate: u32) -> Vec<f32> {
        let config = GenerationConfig { sid: self.sid, speed: self.speed, ..Default::default() };
        self.tts
            .generate_with_config(text, &config, None::<fn(&[f32], f32) -> bool>)
            .map(|audio| resample(audio.samples(), self.tts.sample_rate() as u32, rate))
            .unwrap_or_default()
    }
}

struct Shared {
    epoch: AtomicU64,
    samples: Mutex<VecDeque<f32>>,
    gate: Arc<Mutex<Gate>>,
    on_speaking: Box<dyn Fn(bool) + Send + Sync>,
}

impl Shared {
    fn play(&self, epoch: u64, audio: Vec<f32>, rate: u32) {
        let mut samples = self.samples.lock().unwrap();
        if audio.is_empty() || self.epoch.load(Ordering::SeqCst) != epoch {
            return;
        }
        if samples.is_empty() {
            (self.on_speaking)(true);
        }
        samples.extend(audio);
        let remaining = Duration::from_secs_f64(samples.len() as f64 / rate as f64);
        self.gate.lock().unwrap().playing(Instant::now(), remaining);
    }

    fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.consume(VecDeque::clear);
    }

    fn fill<T: SizedSample + FromSample<f32>>(&self, data: &mut [T], channels: usize) {
        self.consume(|samples| {
            for frame in data.chunks_mut(channels) {
                frame.fill(T::from_sample(samples.pop_front().unwrap_or(0.0)));
            }
        });
    }

    fn consume(&self, take: impl FnOnce(&mut VecDeque<f32>)) {
        let mut samples = self.samples.lock().unwrap();
        let playing = !samples.is_empty();
        take(&mut samples);
        if playing && samples.is_empty() {
            self.gate.lock().unwrap().ended(Instant::now());
            (self.on_speaking)(false);
        }
    }
}

pub struct Speech {
    tx: Sender<(u64, String)>,
    shared: Arc<Shared>,
}

impl Speech {
    pub fn start(
        speaker: Speaker,
        gate: Arc<Mutex<Gate>>,
        on_speaking: impl Fn(bool) + Send + Sync + 'static,
        on_error: impl FnMut() + Send + 'static,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared { epoch: AtomicU64::new(0), samples: Mutex::default(), gate, on_speaking: Box::new(on_speaking) });
        let (tx, rx) = mpsc::channel::<(u64, String)>();
        let (opened_tx, opened_rx) = mpsc::channel();
        let worker = shared.clone();
        std::thread::spawn(move || {
            let (_stream, rate) = match open_output(worker.clone(), on_error) {
                Ok(opened) => opened,
                Err(e) => return drop(opened_tx.send(Err(e))),
            };
            let _ = opened_tx.send(Ok(()));
            for (epoch, sentence) in rx {
                if worker.epoch.load(Ordering::SeqCst) != epoch {
                    continue;
                }
                let audio = speaker.synthesize(&clean(&sentence, &|word| speaker.known(word)), rate);
                worker.play(epoch, audio, rate);
            }
        });
        opened_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { tx, shared })
    }

    pub fn speak(&self, sentence: String) {
        let _ = self.tx.send((self.shared.epoch.load(Ordering::SeqCst), sentence));
    }

    pub fn stop(&self) {
        self.shared.stop();
    }
}

fn open_output(shared: Arc<Shared>, on_error: impl FnMut() + Send + 'static) -> Result<(Stream, u32), String> {
    let device = cpal::default_host().default_output_device().ok_or("no audio output found")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let rate = config.sample_rate;
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build_output::<f32>(&device, config, shared, on_error),
        SampleFormat::I16 => build_output::<i16>(&device, config, shared, on_error),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}

fn build_output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: Arc<Shared>,
    mut on_error: impl FnMut() + Send + 'static,
) -> Result<Stream, cpal::Error> {
    let channels = config.channels.max(1) as usize;
    let mut reported = false;
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &_| shared.fill(data, channels),
        move |e| {
            eprintln!("audio output error: {e}");
            if !reported && !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied) {
                reported = true;
                on_error();
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn gate_discards_while_playing_and_for_the_guard_time() {
        let t0 = Instant::now();
        let mut gate = Gate::new(ms(300));
        assert!(gate.is_open(t0));
        gate.playing(t0, ms(1000));
        assert!(!gate.is_open(t0 + ms(500)));
        gate.ended(t0 + ms(1000));
        assert!(!gate.is_open(t0 + ms(1200)));
        assert!(gate.is_open(t0 + ms(1300)));
        gate.playing(t0 + ms(1310), ms(500));
        assert!(!gate.is_open(t0 + ms(1400)));
    }

    #[test]
    fn gate_reopens_after_timeout() {
        let t0 = Instant::now();
        let mut gate = Gate::new(ms(300));
        gate.playing(t0, ms(1000));
        assert!(!gate.is_open(t0 + ms(2900)));
        assert!(gate.is_open(t0 + ms(3000)));
    }

    #[test]
    fn reports_speaking_when_audio_starts_and_when_it_drains_or_stops() {
        let (tx, rx) = mpsc::channel();
        let gate = Arc::new(Mutex::new(Gate::new(ms(300))));
        let shared = Shared { epoch: AtomicU64::new(0), samples: Mutex::default(), gate, on_speaking: Box::new(move |active| {
            let _ = tx.send(active);
        }) };
        shared.play(0, vec![0.1; 4], 16_000);
        shared.play(0, vec![0.1; 4], 16_000);
        shared.fill(&mut [0.0f32; 8], 1);
        shared.play(0, vec![0.1; 4], 16_000);
        shared.stop();
        shared.stop();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false, true, false]);
    }

    #[test]
    fn voice_name_maps_to_speaker_id_and_unknown_falls_back() {
        let speakers = ["af_maple", "zf_001", "zf_002"];
        assert_eq!(speaker_id(&speakers, "zf_002", "zf_001"), (2, true));
        assert_eq!(speaker_id(&speakers, "nobody", "zf_001"), (1, false));
    }
}
