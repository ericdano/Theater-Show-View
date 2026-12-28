//! The send side: frames captured audio, decides when to transmit, and
//! encodes Opus packets ready for [`mumble_core::Client::send_audio`].

use mumble_core::AudioFrame;
use mumble_core::voice::TARGET_NORMAL;

use crate::AudioError;
use crate::codec::Encoder;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransmitMode {
    Continuous,
    PushToTalk,
    /// Transmit while the input level is above `threshold_db` (dBFS, e.g.
    /// -40.0), plus a short hold time so word endings are not cut off.
    VoiceActivity { threshold_db: f32 },
}

/// Keep transmitting this long after voice activity drops.
const VAD_HOLD_MS: u32 = 300;

pub struct Transmitter {
    encoder: Encoder,
    packet_ms: u32,
    pub mode: TransmitMode,
    /// Push-to-talk button state.
    pub ptt_pressed: bool,
    /// Self-mute: nothing is sent.
    pub muted: bool,
    /// Voice target: 0 = normal, 1–30 = whisper/shout, 31 = loopback.
    pub target: u8,
    buf: Vec<f32>,
    frame_number: u64,
    transmitting: bool,
    hold_left: u32,
    level_db: f32,
}

impl Transmitter {
    pub fn new(mode: TransmitMode, packet_ms: u32, bitrate: i32) -> Result<Self, AudioError> {
        Ok(Self {
            encoder: Encoder::new(packet_ms, bitrate)?,
            packet_ms,
            mode,
            ptt_pressed: false,
            muted: false,
            target: TARGET_NORMAL,
            buf: Vec::new(),
            frame_number: 0,
            transmitting: false,
            hold_left: 0,
            level_db: f32::NEG_INFINITY,
        })
    }

    /// Whether the last packet was sent (for a "talking" indicator).
    pub fn is_transmitting(&self) -> bool {
        self.transmitting
    }

    /// Input level of the last packet in dBFS, for a level meter.
    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    pub fn set_bitrate(&mut self, bitrate: i32) -> Result<(), AudioError> {
        self.encoder.set_bitrate(bitrate)
    }

    /// Feeds captured 48 kHz mono samples (any amount) and returns the frames
    /// to send, in order.
    pub fn push(&mut self, samples: &[f32]) -> Vec<AudioFrame> {
        self.buf.extend_from_slice(samples);
        let n = self.encoder.samples_per_packet();
        let mut out = Vec::new();
        while self.buf.len() >= n {
            let packet: Vec<f32> = self.buf.drain(..n).collect();
            if let Some(f) = self.process(&packet) {
                out.push(f);
            }
        }
        out
    }

    fn wants_to_send(&mut self) -> bool {
        if self.muted {
            return false;
        }
        match self.mode {
            TransmitMode::Continuous => true,
            TransmitMode::PushToTalk => self.ptt_pressed,
            TransmitMode::VoiceActivity { threshold_db } => {
                if self.level_db >= threshold_db {
                    self.hold_left = VAD_HOLD_MS / self.packet_ms;
                    true
                } else if self.hold_left > 0 {
                    self.hold_left -= 1;
                    true
                } else {
                    false
                }
            }
        }
    }

    fn process(&mut self, pcm: &[f32]) -> Option<AudioFrame> {
        let rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len() as f32).sqrt();
        self.level_db = 20.0 * rms.max(1e-9).log10();

        let send = self.wants_to_send();
        if !send && !self.transmitting {
            return None;
        }
        // The packet after the last active one carries the terminator flag.
        let is_terminator = !send;
        let opus = match self.encoder.encode(pcm) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("Opus encode failed: {e}");
                return None;
            }
        };
        let frame = AudioFrame { target: self.target, frame_number: self.frame_number, opus, is_terminator, position: None };
        self.frame_number += self.encoder.frames_per_packet();
        self.transmitting = send;
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: [f32; 960] = [0.3; 960];
    const QUIET: [f32; 960] = [0.0001; 960];

    #[test]
    fn push_to_talk_sends_terminator_on_release() {
        let mut tx = Transmitter::new(TransmitMode::PushToTalk, 20, 40_000).unwrap();
        assert!(tx.push(&LOUD).is_empty(), "button not pressed");
        tx.ptt_pressed = true;
        // Odd chunk sizes are re-framed into 960-sample packets.
        let mut frames = tx.push(&LOUD[..500]);
        frames.extend(tx.push(&LOUD));
        frames.extend(tx.push(&LOUD[..460]));
        assert_eq!(frames.len(), 2);
        assert_eq!((frames[0].frame_number, frames[1].frame_number), (0, 2));
        assert!(frames.iter().all(|f| !f.is_terminator));
        tx.ptt_pressed = false;
        let end = tx.push(&LOUD);
        assert_eq!(end.len(), 1);
        assert!(end[0].is_terminator);
        assert_eq!(end[0].frame_number, 4);
        assert!(tx.push(&LOUD).is_empty());
    }

    #[test]
    fn voice_activity_with_hold() {
        let mut tx = Transmitter::new(TransmitMode::VoiceActivity { threshold_db: -40.0 }, 20, 40_000).unwrap();
        assert!(tx.push(&QUIET).is_empty());
        assert_eq!(tx.push(&LOUD).len(), 1);
        // 300 ms hold = 15 packets of 20 ms still sent, then the terminator.
        let frames: Vec<_> = (0..20).flat_map(|_| tx.push(&QUIET)).collect();
        assert_eq!(frames.len(), 16);
        assert!(frames[15].is_terminator && !frames[14].is_terminator);
    }

    #[test]
    fn mute_stops_transmission() {
        let mut tx = Transmitter::new(TransmitMode::Continuous, 10, 32_000).unwrap();
        assert_eq!(tx.push(&LOUD[..480]).len(), 1);
        tx.muted = true;
        let f = tx.push(&LOUD[..480]);
        assert!(f[0].is_terminator);
        assert!(tx.push(&LOUD[..480]).is_empty());
    }
}
