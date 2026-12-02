//! OSC helpers: SLIP framing (OSC 1.1 over TCP, used by QLab and Eos) and
//! convenience constructors / accessors on top of `rosc`.

use rosc::{OscMessage, OscPacket, OscType};

const END: u8 = 0xC0;
const ESC: u8 = 0xDB;
const ESC_END: u8 = 0xDC;
const ESC_ESC: u8 = 0xDD;

/// Build an OSC message.
pub fn msg(addr: impl Into<String>, args: Vec<OscType>) -> OscMessage {
    OscMessage { addr: addr.into(), args }
}

/// Encode a message as a double-ended SLIP frame.
pub fn slip_encode(message: &OscMessage) -> Vec<u8> {
    let bytes = rosc::encoder::encode(&OscPacket::Message(message.clone())).unwrap_or_default();
    let mut out = Vec::with_capacity(bytes.len() + 8);
    out.push(END);
    for b in bytes {
        match b {
            END => out.extend_from_slice(&[ESC, ESC_END]),
            ESC => out.extend_from_slice(&[ESC, ESC_ESC]),
            _ => out.push(b),
        }
    }
    out.push(END);
    out
}

/// Incremental SLIP decoder. Feed it bytes as they arrive from the socket;
/// it returns every complete OSC message found (bundles are flattened).
#[derive(Default)]
pub struct SlipDecoder {
    buf: Vec<u8>,
    escaped: bool,
}

/// Frames larger than this are discarded rather than growing without bound.
const MAX_FRAME: usize = 16 * 1024 * 1024;

impl SlipDecoder {
    pub fn feed(&mut self, data: &[u8]) -> Vec<OscMessage> {
        let mut out = Vec::new();
        for &b in data {
            if self.escaped {
                self.escaped = false;
                match b {
                    ESC_END => self.buf.push(END),
                    ESC_ESC => self.buf.push(ESC),
                    other => self.buf.push(other), // protocol violation: keep byte
                }
                continue;
            }
            match b {
                END => {
                    if !self.buf.is_empty() {
                        match rosc::decoder::decode_udp(&self.buf) {
                            Ok((_, packet)) => flatten(packet, &mut out),
                            Err(e) => log::debug!("dropping undecodable OSC frame: {e:?}"),
                        }
                        self.buf.clear();
                    }
                }
                ESC => self.escaped = true,
                _ => {
                    if self.buf.len() < MAX_FRAME {
                        self.buf.push(b);
                    }
                }
            }
        }
        out
    }
}

pub fn flatten(packet: OscPacket, out: &mut Vec<OscMessage>) {
    match packet {
        OscPacket::Message(m) => out.push(m),
        OscPacket::Bundle(b) => {
            for p in b.content {
                flatten(p, out);
            }
        }
    }
}

pub fn arg_str(m: &OscMessage, i: usize) -> Option<&str> {
    match m.args.get(i)? {
        OscType::String(s) => Some(s.as_str()),
        _ => None,
    }
}

/// Numeric argument as f64 regardless of OSC numeric type (strings are parsed too).
pub fn arg_f64(m: &OscMessage, i: usize) -> Option<f64> {
    match m.args.get(i)? {
        OscType::Int(v) => Some(*v as f64),
        OscType::Long(v) => Some(*v as f64),
        OscType::Float(v) => Some(*v as f64),
        OscType::Double(v) => Some(*v),
        OscType::String(s) => s.trim().parse().ok(),
        OscType::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Any argument rendered as a string (numbers formatted without trailing ".0").
pub fn arg_text(m: &OscMessage, i: usize) -> Option<String> {
    match m.args.get(i)? {
        OscType::String(s) => Some(s.clone()),
        OscType::Int(v) => Some(v.to_string()),
        OscType::Long(v) => Some(v.to_string()),
        OscType::Float(v) => Some(fmt_num(*v as f64)),
        OscType::Double(v) => Some(fmt_num(*v)),
        _ => None,
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slip_roundtrip_with_escapes_and_split_reads() {
        let m = msg("/test", vec![OscType::Int(0xC0DB), OscType::String("a\u{c0}b".into())]);
        let frame = slip_encode(&m);
        let mut dec = SlipDecoder::default();
        // feed in awkward chunks
        let mut got = Vec::new();
        for chunk in frame.chunks(3) {
            got.extend(dec.feed(chunk));
        }
        assert_eq!(got, vec![m]);
    }

    #[test]
    fn multiple_frames_in_one_read() {
        let a = msg("/a", vec![]);
        let b = msg("/b", vec![OscType::Float(1.5)]);
        let mut bytes = slip_encode(&a);
        bytes.extend(slip_encode(&b));
        let got = SlipDecoder::default().feed(&bytes);
        assert_eq!(got, vec![a, b]);
    }
}
