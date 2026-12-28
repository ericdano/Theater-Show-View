//! Per-speaker jitter buffer.
//!
//! Packets arrive late, out of order or not at all. The buffer holds a few of
//! them, reorders them by frame number, and tells the decoder what to do next:
//! play a packet, conceal a gap, or stay silent. Times are in 10 ms frames.

use std::collections::BTreeMap;

use crate::FRAME_SAMPLES;
use crate::codec::Decoder;

/// A frame number this far behind the play position means the sender started
/// a new stream (for example after reconnecting), not that the packet is late.
const RESTART_DISTANCE: u64 = 100;

#[derive(Debug, Clone, PartialEq)]
struct Pkt {
    data: Vec<u8>,
    frames: u64,
    terminator: bool,
}

/// What the decoder should do next.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    Packet(Vec<u8>),
    /// `frames` are missing. `next` is the packet after the gap, for FEC.
    Lost { frames: u64, next: Option<Vec<u8>> },
    /// Nothing to play (buffering or silent).
    Idle,
}

#[derive(Debug, Clone)]
pub struct JitterBuffer {
    packets: BTreeMap<u64, Pkt>,
    next: Option<u64>,
    target: u64,
    max: u64,
}

impl JitterBuffer {
    /// `target_frames` is how much to buffer before playing (default 4 = 40 ms);
    /// above `max_frames` buffered, playback skips ahead to catch up.
    pub fn new(target_frames: u64, max_frames: u64) -> Self {
        Self { packets: BTreeMap::new(), next: None, target: target_frames.max(1), max: max_frames.max(target_frames + 2) }
    }

    pub fn is_playing(&self) -> bool {
        self.next.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    fn span(&self) -> u64 {
        match (self.packets.first_key_value(), self.packets.last_key_value()) {
            (Some((&first, _)), Some((&last, p))) => last + p.frames - first,
            _ => 0,
        }
    }

    pub fn push(&mut self, frame_number: u64, data: Vec<u8>, terminator: bool) {
        let frames = Decoder::packet_samples(&data).map(|s| (s / FRAME_SAMPLES) as u64).unwrap_or(0);
        if frames == 0 && !terminator {
            return; // not a valid Opus packet
        }
        if let Some(n) = self.next
            && frame_number + frames <= n
        {
            if n - frame_number > RESTART_DISTANCE {
                self.packets.clear();
                self.next = None;
            } else {
                return; // too late, already played past it
            }
        }
        self.packets.insert(frame_number, Pkt { data, frames, terminator });

        if self.span() > self.max {
            // Too far behind: drop the oldest audio until back at the target.
            while self.span() > self.target {
                self.packets.pop_first();
            }
            if self.next.is_some() {
                self.next = self.packets.first_key_value().map(|(&k, _)| k);
            }
        }
    }

    pub fn pop(&mut self) -> Next {
        let n = match self.next {
            Some(n) => n,
            None => {
                let ready = self.span() >= self.target || self.packets.values().any(|p| p.terminator);
                match self.packets.first_key_value() {
                    Some((&first, _)) if ready => {
                        self.next = Some(first);
                        first
                    }
                    _ => return Next::Idle,
                }
            }
        };

        // Anything starting before the play position overlaps audio already played.
        while let Some((&k, _)) = self.packets.first_key_value() {
            if k >= n {
                break;
            }
            self.packets.pop_first();
        }

        match self.packets.first_key_value() {
            None => {
                // Underrun: the sender paused or packets are delayed. Rebuffer.
                self.next = None;
                Next::Idle
            }
            Some((&k, _)) if k == n => {
                let p = self.packets.pop_first().unwrap().1;
                self.next = if p.terminator { None } else { Some(n + p.frames) };
                if p.data.is_empty() { Next::Idle } else { Next::Packet(p.data) }
            }
            Some((&k, p)) => {
                let next = (!p.data.is_empty()).then(|| p.data.clone());
                self.next = Some(k);
                Next::Lost { frames: k - n, next }
            }
        }
    }
}

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new(4, 30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Encoder;

    /// Real 20 ms Opus packets (2 frames each).
    fn packets(n: usize) -> Vec<Vec<u8>> {
        let mut enc = Encoder::new(20, 32_000).unwrap();
        (0..n).map(|_| enc.encode(&[0.1; 960]).unwrap()).collect()
    }

    #[test]
    fn buffers_then_plays_in_order() {
        let p = packets(4);
        let mut jb = JitterBuffer::new(4, 30);
        jb.push(2, p[1].clone(), false);
        assert_eq!(jb.pop(), Next::Idle, "only 20 ms buffered");
        jb.push(0, p[0].clone(), false);
        assert_eq!(jb.pop(), Next::Packet(p[0].clone()));
        assert_eq!(jb.pop(), Next::Packet(p[1].clone()));
        assert_eq!(jb.pop(), Next::Idle, "underrun rebuffers");
        assert!(!jb.is_playing());
    }

    #[test]
    fn gaps_become_concealment_with_fec_hint() {
        let p = packets(3);
        let mut jb = JitterBuffer::new(2, 30);
        jb.push(0, p[0].clone(), false);
        jb.push(4, p[2].clone(), false);
        assert_eq!(jb.pop(), Next::Packet(p[0].clone()));
        assert_eq!(jb.pop(), Next::Lost { frames: 2, next: Some(p[2].clone()) });
        assert_eq!(jb.pop(), Next::Packet(p[2].clone()));
    }

    #[test]
    fn late_packets_are_dropped_and_terminator_ends_stream() {
        let p = packets(3);
        let mut jb = JitterBuffer::new(2, 30);
        jb.push(0, p[0].clone(), false);
        assert_eq!(jb.pop(), Next::Packet(p[0].clone()));
        jb.push(0, p[0].clone(), false);
        assert!(jb.is_empty(), "duplicate of played packet is dropped");
        jb.push(2, p[1].clone(), true);
        assert_eq!(jb.pop(), Next::Packet(p[1].clone()));
        assert!(!jb.is_playing());
        // A short new talk spurt plays without waiting for the full target,
        // because its terminator says nothing more is coming.
        jb.push(4, p[2].clone(), true);
        assert_eq!(jb.pop(), Next::Packet(p[2].clone()));
    }

    #[test]
    fn restart_and_overflow() {
        let p = packets(40);
        let mut jb = JitterBuffer::new(4, 10);
        jb.push(1000, p[0].clone(), false);
        jb.push(1002, p[1].clone(), false);
        assert_eq!(jb.pop(), Next::Packet(p[0].clone()));
        // The sender restarted its counter.
        jb.push(0, p[2].clone(), false);
        jb.push(2, p[3].clone(), false);
        assert_eq!(jb.pop(), Next::Packet(p[2].clone()));

        // Flood: the buffer trims itself back to the target.
        for i in 0..20 {
            jb.push(4 + 2 * i, p[4 + i as usize].clone(), false);
        }
        assert!(jb.span() <= 10);
    }
}
