//! Audio processing between the network and the device: Opus coding,
//! per-speaker jitter buffering and mixing, and the transmit pipeline.
//!
//! Everything works on 48 kHz mono `f32` samples, Mumble's native format.
//! Device I/O stays outside this crate: the platform layer (AVAudioEngine on
//! iOS, Oboe/AAudio on Android, cpal in the CLI) pushes captured samples into a
//! [`Transmitter`] and pulls playback samples from a [`Mixer`].

pub mod bandwidth;
pub mod codec;
pub mod jitter;
pub mod mixer;
pub mod resample;
pub mod transmit;

pub use codec::{Decoder, Encoder};
pub use jitter::JitterBuffer;
pub use mixer::Mixer;
pub use resample::Resampler;
pub use transmit::{TransmitMode, Transmitter};

pub const SAMPLE_RATE: u32 = 48_000;
/// Mumble counts audio in 10 ms frames.
pub const FRAME_SAMPLES: usize = 480;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("Opus error: {0}")]
    Opus(#[from] opus::Error),
    #[error("unsupported packet length of {0} ms (use 10, 20, 40 or 60)")]
    FrameLength(u32),
}
