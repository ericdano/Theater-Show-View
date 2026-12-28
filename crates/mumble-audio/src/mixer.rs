//! Mixes all speakers into one playback stream.

use std::collections::{HashMap, VecDeque};

use mumble_core::voice::IncomingAudio;

use crate::codec::Decoder;
use crate::jitter::{JitterBuffer, Next};

struct Stream {
    jitter: JitterBuffer,
    decoder: Decoder,
    pcm: VecDeque<f32>,
    /// User-chosen volume (local only).
    gain: f32,
    /// Server-requested volume from the last packet.
    server_gain: f32,
}

/// Turns incoming audio into one 48 kHz mono stream.
///
/// The network side calls [`Mixer::push`]; the audio device callback calls
/// [`Mixer::fill`]. Share it between threads behind a mutex. Both calls are
/// short and never block on I/O.
pub struct Mixer {
    streams: HashMap<u32, Stream>,
    gains: HashMap<u32, f32>,
    target_frames: u64,
    max_frames: u64,
    pub master_gain: f32,
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new(4, 30)
    }
}

impl Mixer {
    /// See [`JitterBuffer::new`] for the frame counts.
    pub fn new(target_frames: u64, max_frames: u64) -> Self {
        Self { streams: HashMap::new(), gains: HashMap::new(), target_frames, max_frames, master_gain: 1.0 }
    }

    pub fn push(&mut self, audio: &IncomingAudio) {
        if !self.streams.contains_key(&audio.session) {
            let Ok(decoder) = Decoder::new() else { return };
            let gain = self.gains.get(&audio.session).copied().unwrap_or(1.0);
            self.streams.insert(
                audio.session,
                Stream {
                    jitter: JitterBuffer::new(self.target_frames, self.max_frames),
                    decoder,
                    pcm: VecDeque::new(),
                    gain,
                    server_gain: 1.0,
                },
            );
        }
        let s = self.streams.get_mut(&audio.session).unwrap();
        s.server_gain = audio.volume_adjustment;
        s.jitter.push(audio.frame_number, audio.opus.clone(), audio.is_terminator);
    }

    /// Sets a user's local volume (1.0 = unchanged). Kept across talk spurts.
    pub fn set_user_gain(&mut self, session: u32, gain: f32) {
        self.gains.insert(session, gain);
        if let Some(s) = self.streams.get_mut(&session) {
            s.gain = gain;
        }
    }

    /// Forgets a user (call when they leave the server).
    pub fn remove_user(&mut self, session: u32) {
        self.streams.remove(&session);
        self.gains.remove(&session);
    }

    pub fn clear(&mut self) {
        self.streams.clear();
    }

    /// Sessions that are currently audible, for "talking" indicators.
    pub fn talking(&self) -> Vec<u32> {
        let mut v: Vec<u32> =
            self.streams.iter().filter(|(_, s)| !s.pcm.is_empty() || s.jitter.is_playing()).map(|(&k, _)| k).collect();
        v.sort_unstable();
        v
    }

    /// Overwrites `out` with the next block of mixed audio.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        for s in self.streams.values_mut() {
            while s.pcm.len() < out.len() {
                let decoded = match s.jitter.pop() {
                    Next::Packet(p) => s.decoder.decode(&p),
                    Next::Lost { frames, next } => s.decoder.conceal(frames as usize, next.as_deref()),
                    Next::Idle => break,
                };
                match decoded {
                    Ok(pcm) => s.pcm.extend(pcm),
                    Err(e) => tracing::debug!("decode failed: {e}"),
                }
            }
            let gain = s.gain * s.server_gain * self.master_gain;
            let n = s.pcm.len().min(out.len());
            for (o, x) in out.iter_mut().zip(s.pcm.drain(..n)) {
                *o += x * gain;
            }
        }
        for o in out.iter_mut() {
            *o = o.clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Encoder;
    use mumble_core::voice::AudioContext;

    fn audio(session: u32, frame_number: u64, opus: Vec<u8>, is_terminator: bool) -> IncomingAudio {
        IncomingAudio {
            session,
            context: AudioContext::Normal,
            frame_number,
            opus,
            is_terminator,
            position: None,
            volume_adjustment: 1.0,
        }
    }

    #[test]
    fn mixes_two_speakers() {
        let mut enc_a = Encoder::new(20, 40_000).unwrap();
        let mut enc_b = Encoder::new(20, 40_000).unwrap();
        let mut mixer = Mixer::new(2, 30);
        let tone = |f: f32| -> Vec<f32> { (0..960).map(|i| (i as f32 * f * std::f32::consts::TAU / 48e3).sin() * 0.3).collect() };
        for k in 0..5u64 {
            mixer.push(&audio(1, k * 2, enc_a.encode(&tone(300.0)).unwrap(), k == 4));
            mixer.push(&audio(2, k * 2, enc_b.encode(&tone(500.0)).unwrap(), k == 4));
        }
        assert_eq!(mixer.talking(), Vec::<u32>::new(), "nothing decoded yet");
        let mut out = vec![0.0; 960];
        let mut total = 0.0;
        for _ in 0..5 {
            mixer.fill(&mut out);
            total += out.iter().map(|s| s * s).sum::<f32>();
            assert!(out.iter().all(|s| s.abs() <= 1.0));
        }
        assert!(total > 10.0, "audio should come out, got energy {total}");
        // After the terminators, everything is silent again.
        mixer.fill(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
        assert!(mixer.talking().is_empty());
    }

    #[test]
    fn muted_user_is_silent() {
        let mut enc = Encoder::new(20, 40_000).unwrap();
        let mut mixer = Mixer::new(1, 30);
        mixer.set_user_gain(7, 0.0);
        mixer.push(&audio(7, 0, enc.encode(&[0.5; 960]).unwrap(), true));
        let mut out = vec![1.0; 960];
        mixer.fill(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
    }
}
