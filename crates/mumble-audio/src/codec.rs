//! Opus wrappers with Mumble's settings: 48 kHz mono, encoder configured
//! like the desktop client's `AudioInput`.

use opus::{Application, Bitrate, Channels};

use crate::{AudioError, FRAME_SAMPLES, SAMPLE_RATE};

/// Largest Opus packet we produce (fits Mumble's 1020-byte voice packet with headroom).
const MAX_PACKET: usize = 960;
/// Longest Opus packet: 120 ms.
const MAX_DECODE_SAMPLES: usize = SAMPLE_RATE as usize * 120 / 1000;

pub struct Encoder {
    inner: opus::Encoder,
    frames_per_packet: usize,
}

impl Encoder {
    /// `packet_ms` is 10, 20, 40 or 60; `bitrate` is in bits per second.
    ///
    /// As in the desktop client, the Opus mode follows the bitrate: 64 kbit/s
    /// and up uses the low-delay music mode, 32 kbit/s and up the general
    /// audio mode, and lower rates the speech-optimised VoIP mode.
    pub fn new(packet_ms: u32, bitrate: i32) -> Result<Self, AudioError> {
        if !matches!(packet_ms, 10 | 20 | 40 | 60) {
            return Err(AudioError::FrameLength(packet_ms));
        }
        let mut inner = opus::Encoder::new(SAMPLE_RATE, Channels::Mono, application_for(bitrate))?;
        inner.set_bitrate(Bitrate::Bits(bitrate))?;
        // Constant bitrate, as in the desktop client: with VBR the packet
        // sizes follow the speech and can reveal what is said even though
        // the packets are encrypted. It also keeps the bandwidth predictable
        // under the server's limit.
        inner.set_vbr(false)?;
        // In-band FEC lets the receiver rebuild a lost packet from the next
        // one. Desktop does not enable it, but mobile networks lose more
        // packets; Opus only uses it in its speech (SILK) modes.
        inner.set_inband_fec(true)?;
        inner.set_packet_loss_perc(5)?;
        Ok(Self { inner, frames_per_packet: packet_ms as usize / 10 })
    }

    /// Samples one packet must contain.
    pub fn samples_per_packet(&self) -> usize {
        self.frames_per_packet * FRAME_SAMPLES
    }

    /// How far `frame_number` advances per packet.
    pub fn frames_per_packet(&self) -> u64 {
        self.frames_per_packet as u64
    }

    /// Changes the bitrate. The Opus mode chosen at creation stays; create a
    /// new encoder to change it.
    pub fn set_bitrate(&mut self, bitrate: i32) -> Result<(), AudioError> {
        Ok(self.inner.set_bitrate(Bitrate::Bits(bitrate))?)
    }

    /// Encodes exactly [`Self::samples_per_packet`] samples.
    pub fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>, AudioError> {
        Ok(self.inner.encode_vec_float(pcm, MAX_PACKET)?)
    }
}

fn application_for(bitrate: i32) -> Application {
    if bitrate >= 64_000 {
        Application::LowDelay
    } else if bitrate >= 32_000 {
        Application::Audio
    } else {
        Application::Voip
    }
}

pub struct Decoder {
    inner: opus::Decoder,
    buf: Vec<f32>,
}

impl Decoder {
    pub fn new() -> Result<Self, AudioError> {
        Ok(Self { inner: opus::Decoder::new(SAMPLE_RATE, Channels::Mono)?, buf: vec![0.0; MAX_DECODE_SAMPLES] })
    }

    /// Decodes a packet into samples.
    pub fn decode(&mut self, packet: &[u8]) -> Result<&[f32], AudioError> {
        let n = self.inner.decode_float(packet, &mut self.buf, false)?;
        Ok(&self.buf[..n])
    }

    /// Produces `frames` × 10 ms of concealment audio for lost packets. If the
    /// packet after the gap is known, its FEC data rebuilds the last frame.
    pub fn conceal(&mut self, frames: usize, next_packet: Option<&[u8]>) -> Result<&[f32], AudioError> {
        let total = (frames * FRAME_SAMPLES).min(MAX_DECODE_SAMPLES);
        let mut done = 0;
        let fec_samples = if next_packet.is_some() { FRAME_SAMPLES.min(total) } else { 0 };
        while done < total - fec_samples {
            let n = (total - fec_samples - done).min(FRAME_SAMPLES);
            done += self.inner.decode_float(&[], &mut self.buf[done..done + n], false)?;
        }
        if let Some(p) = next_packet
            && fec_samples > 0
        {
            done += self.inner.decode_float(p, &mut self.buf[done..done + fec_samples], true)?;
        }
        Ok(&self.buf[..done])
    }

    /// Samples in an Opus packet at 48 kHz.
    pub fn packet_samples(packet: &[u8]) -> Option<usize> {
        opus::packet::get_nb_samples(packet, SAMPLE_RATE).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(samples: usize, offset: usize) -> Vec<f32> {
        (0..samples).map(|i| ((i + offset) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect()
    }

    #[test]
    fn encode_decode_roundtrip() {
        let mut enc = Encoder::new(20, 40_000).unwrap();
        let mut dec = Decoder::new().unwrap();
        assert_eq!(enc.samples_per_packet(), 960);
        let mut energy = 0.0;
        for k in 0..10 {
            let pkt = enc.encode(&tone(960, k * 960)).unwrap();
            assert!(!pkt.is_empty() && pkt.len() < 400);
            assert_eq!(Decoder::packet_samples(&pkt), Some(960));
            let out = dec.decode(&pkt).unwrap();
            assert_eq!(out.len(), 960);
            energy = out.iter().map(|s| s * s).sum::<f32>() / out.len() as f32;
        }
        // A 0.5-amplitude sine has mean power 0.125; the codec keeps most of it.
        assert!(energy > 0.08, "energy {energy}");
    }

    #[test]
    fn concealment_lengths() {
        let mut enc = Encoder::new(10, 32_000).unwrap();
        let mut dec = Decoder::new().unwrap();
        let p1 = enc.encode(&tone(480, 0)).unwrap();
        let p2 = enc.encode(&tone(480, 480)).unwrap();
        dec.decode(&p1).unwrap();
        assert_eq!(dec.conceal(3, None).unwrap().len(), 1440);
        assert_eq!(dec.conceal(2, Some(&p2)).unwrap().len(), 960);
    }

    #[test]
    fn constant_bitrate_packets() {
        // CBR: speech and silence give the same packet size.
        for bitrate in [16_000, 40_000, 72_000] {
            let mut enc = Encoder::new(20, bitrate).unwrap();
            let loud = enc.encode(&tone(960, 0)).unwrap().len();
            let quiet = enc.encode(&vec![0.0; 960]).unwrap().len();
            assert_eq!(loud, quiet, "bitrate {bitrate}");
            assert_eq!(loud, (bitrate as usize / 8) / 50, "bitrate {bitrate}");
        }
    }

    #[test]
    fn rejects_bad_packet_length() {
        assert!(Encoder::new(15, 32_000).is_err());
    }
}
