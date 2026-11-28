use crate::resample::SAMPLE_RATE;
use std::collections::VecDeque;

const FRAME_LEN: usize = SAMPLE_RATE as usize * 30 / 1000;
const START_FRAMES: usize = 3;
const PREROLL_LEN: usize = 10 * FRAME_LEN;
const END_SILENCE_FRAMES: usize = 700 / 30;
const TAIL_FRAMES: usize = 200 / 30;
const MIN_SPEECH_FRAMES: usize = 300 / 30;
const MAX_LEN: usize = 30 * SAMPLE_RATE as usize;
const MIN_THRESHOLD: f32 = 0.01;

#[derive(Default)]
pub struct Segmenter {
    pending: Vec<f32>,
    preroll: VecDeque<f32>,
    noise_floor: f32,
    speech_run: usize,
    recording: Option<Recording>,
}

struct Recording {
    audio: Vec<f32>,
    speech_frames: usize,
    silence_run: usize,
    min_rms: f32,
}

impl Segmenter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        let mut pending = std::mem::take(&mut self.pending);
        pending.extend_from_slice(samples);
        let consumed = pending.len() - pending.len() % FRAME_LEN;
        let emitted = pending[..consumed].chunks_exact(FRAME_LEN).filter_map(|frame| self.frame(frame)).collect();
        pending.drain(..consumed);
        self.pending = pending;
        emitted
    }

    fn frame(&mut self, frame: &[f32]) -> Option<Vec<f32>> {
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
        let speech = rms > (self.noise_floor * 3.0).max(MIN_THRESHOLD);
        let Some(rec) = self.recording.as_mut() else {
            self.idle(frame, rms, speech);
            return None;
        };
        rec.audio.extend_from_slice(frame);
        rec.min_rms = rec.min_rms.min(rms);
        if speech {
            rec.speech_frames += 1;
            rec.silence_run = 0;
        } else {
            rec.silence_run += 1;
        }
        if rec.audio.len() >= MAX_LEN {
            self.noise_floor = self.noise_floor.max(rec.min_rms);
            let mut rec = self.recording.take()?;
            rec.audio.truncate(MAX_LEN);
            return Some(rec.audio);
        }
        if rec.silence_run < END_SILENCE_FRAMES {
            return None;
        }
        let mut rec = self.recording.take()?;
        if rec.speech_frames < MIN_SPEECH_FRAMES {
            return None;
        }
        let trailing = (rec.silence_run - TAIL_FRAMES) * FRAME_LEN;
        rec.audio.truncate(rec.audio.len() - trailing);
        Some(rec.audio)
    }

    fn idle(&mut self, frame: &[f32], rms: f32, speech: bool) {
        if !speech {
            self.noise_floor = self.noise_floor * 0.95 + rms * 0.05;
        }
        self.speech_run = if speech { self.speech_run + 1 } else { 0 };
        self.preroll.extend(frame);
        let excess = self.preroll.len().saturating_sub(PREROLL_LEN);
        self.preroll.drain(..excess);
        if self.speech_run >= START_FRAMES {
            self.speech_run = 0;
            let audio = self.preroll.drain(..).collect();
            self.recording = Some(Recording { audio, speech_frames: START_FRAMES, silence_run: 0, min_rms: rms });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn sine(seconds: f32, amplitude: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize)
            .map(|i| amplitude * (i as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect()
    }

    fn noise(seconds: f32, amplitude: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| if i % 2 == 0 { amplitude } else { -amplitude }).collect()
    }

    fn feed(segmenter: &mut Segmenter, audio: &[f32]) -> Vec<Vec<f32>> {
        audio.chunks(160).flat_map(|chunk| segmenter.push(chunk)).collect()
    }

    #[test]
    fn silence_never_emits() {
        let mut s = Segmenter::new();
        assert!(feed(&mut s, &noise(10.0, 0.001)).is_empty());
    }

    #[test]
    fn speech_then_pause_emits_once() {
        let mut s = Segmenter::new();
        let audio = [noise(0.5, 0.001), sine(1.0, 0.3), noise(1.0, 0.001)].concat();
        let utterances = feed(&mut s, &audio);
        assert_eq!(utterances.len(), 1);
        let seconds = utterances[0].len() as f32 / RATE as f32;
        assert!((1.2..=1.8).contains(&seconds), "{seconds}");
    }

    #[test]
    fn long_speech_is_cut_at_cap() {
        let mut s = Segmenter::new();
        let utterances = feed(&mut s, &sine(35.0, 0.3));
        assert_eq!(utterances[0].len(), 30 * RATE as usize);
    }

    #[test]
    fn one_push_with_two_utterances_returns_both() {
        let mut s = Segmenter::new();
        let audio = [noise(0.5, 0.001), sine(1.0, 0.3), noise(1.0, 0.001), sine(1.0, 0.3), noise(1.0, 0.001)].concat();
        assert_eq!(s.push(&audio).len(), 2);
    }

    #[test]
    fn steady_background_noise_stops_triggering() {
        let mut s = Segmenter::new();
        let audio = [noise(0.5, 0.002), noise(180.0, 0.015)].concat();
        assert!(feed(&mut s, &audio).len() <= 2);
    }

    #[test]
    fn speech_after_a_long_utterance_is_still_heard() {
        let mut s = Segmenter::new();
        let word = [sine(0.2, 0.3), sine(0.2, 0.03)].concat();
        let speech: Vec<f32> = word.iter().copied().cycle().take(45 * RATE as usize).collect();
        let audio = [noise(0.5, 0.002), speech, noise(1.0, 0.002)].concat();
        assert!(feed(&mut s, &audio).len() >= 2);
    }

    #[test]
    fn short_blip_is_dropped() {
        let mut s = Segmenter::new();
        let audio = [noise(0.5, 0.001), sine(0.1, 0.3), noise(1.0, 0.001)].concat();
        assert!(feed(&mut s, &audio).is_empty());
    }
}
