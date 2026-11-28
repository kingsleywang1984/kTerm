pub const SAMPLE_RATE: u32 = 16_000;

pub fn to_16k(samples: &[f32], channels: u16, rate: u32) -> Vec<f32> {
    let channels = channels.max(1) as usize;
    let frames = samples.len() / channels;
    let mono = |i: usize| samples[i * channels..(i + 1) * channels].iter().sum::<f32>() / channels as f32;
    if frames == 0 {
        return Vec::new();
    }
    let out_len = frames * SAMPLE_RATE as usize / rate as usize;
    let step = rate as f64 / SAMPLE_RATE as f64;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let index = pos as usize;
            let frac = (pos - index as f64) as f32;
            mono(index) * (1.0 - frac) + mono((index + 1).min(frames - 1)) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_and_resample() {
        let stereo = vec![0.5f32; 48_000 * 2];
        let out = to_16k(&stereo, 2, 48_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-4));
    }
}
