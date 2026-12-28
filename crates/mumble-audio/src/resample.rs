//! Sample-rate conversion between the device rate and Mumble's 48 kHz.

/// Streaming linear resampler, for devices that do not run at 48 kHz.
///
/// Good enough for speech. The native audio layer (phase 3) should prefer the
/// platform's own resampling (AVAudioEngine / Oboe).
pub struct Resampler {
    step: f64,
    pos: f64,
    prev: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: from as f64 / to as f64, pos: 0.0, prev: 0.0 }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < f64::EPSILON {
            out.extend_from_slice(input);
            return;
        }
        // Position 0 is `prev`, the last sample of the previous chunk;
        // position k (k >= 1) is input[k - 1].
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.prev } else { input[i - 1] };
            out.push(a + (input[i] - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(&last) = input.last() {
            self.prev = last;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Resampler;

    #[test]
    fn resampler_ratio() {
        let mut rs = Resampler::new(48_000, 44_100);
        let mut out = Vec::new();
        for _ in 0..100 {
            rs.process(&[0.5; 480], &mut out);
        }
        // 48 000 samples in, about 44 100 out.
        assert!((out.len() as i64 - 44_100).abs() <= 1, "{}", out.len());
        assert!(out[10..].iter().all(|&s| (s - 0.5).abs() < 1e-6));
    }
}
