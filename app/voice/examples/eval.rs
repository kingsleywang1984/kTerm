use kshell_voice::Recognizer;
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut recognizer = Recognizer::load(Path::new(&args[1])).expect("load model");
    let sentences = std::fs::read_to_string(&args[2]).expect("read sentences");
    for (i, expected) in sentences.lines().enumerate() {
        let wav = Path::new(&args[3]).join(format!("{:02}.wav", i + 1));
        let samples: Vec<f32> = hound::WavReader::open(&wav)
            .expect("open wav")
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();
        let start = Instant::now();
        let got = recognizer.transcribe(&samples).expect("transcribe").unwrap_or_default();
        println!("{:02} | {expected} | {got} | {} ms", i + 1, start.elapsed().as_millis());
    }
}
