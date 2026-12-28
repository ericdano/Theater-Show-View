//! Fitting the outgoing audio into the server's bandwidth limit, ported from
//! the desktop client's `AudioInput::adjustBandwidth`.
//!
//! The server announces a per-user limit (`ServerSync.max_bandwidth`,
//! `ServerConfig.max_bandwidth`) and drops voice from clients that exceed
//! it. The limit covers the whole packet, headers included, so longer
//! packets (fewer headers per second) are tried first, then lower bitrates.

/// Lowest bitrate the adjustment goes to, as in the desktop client.
pub const MIN_BITRATE: i32 = 8_000;

/// Settings that change the per-packet overhead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overhead {
    /// Positional audio adds 12 bytes per packet.
    pub positional: bool,
    /// Tunnelling through TCP adds 12 bytes per packet.
    pub tcp: bool,
}

/// Bits per second on the wire for `bitrate` and `frames` 10 ms frames per
/// packet (desktop `getNetworkBandwidth`).
pub fn network_bandwidth(bitrate: i32, frames: u32, overhead: Overhead) -> i32 {
    // IP 20 + UDP 8 + crypto 4 + header 1 + sequence 2, in bytes per packet.
    let per_packet = 20
        + 8
        + 4
        + 1
        + 2
        + if overhead.positional { 12 } else { 0 }
        + if overhead.tcp { 12 } else { 0 }
        + frames as i32;
    // 100 / frames packets per second, 8 bits per byte.
    per_packet * (800 / frames as i32) + bitrate
}

/// Returns the `(bitrate, frames)` to use under `max_bandwidth` (bits per
/// second; `None` means no limit), starting from the user's choice.
pub fn fit(max_bandwidth: Option<u32>, bitrate: i32, frames: u32, overhead: Overhead) -> (i32, u32) {
    let (mut bitrate, mut frames) = (bitrate, frames);
    if let Some(max) = max_bandwidth {
        let max = max.min(i32::MAX as u32) as i32;
        if network_bandwidth(bitrate, frames, overhead) > max {
            if frames <= 4 && max <= 32_000 {
                frames = 4;
            } else if frames == 1 && max <= 64_000 {
                frames = 2;
            } else if frames == 2 && max <= 48_000 {
                frames = 4;
            }
            while bitrate > MIN_BITRATE && network_bandwidth(bitrate, frames, overhead) > max {
                bitrate -= 1000;
            }
        }
    }
    (bitrate.max(MIN_BITRATE), frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overhead_matches_desktop() {
        // 35 + 2 frames = 37 bytes × 400 packets/s = 14800 bits/s of overhead.
        assert_eq!(network_bandwidth(40_000, 2, Overhead::default()), 54_800);
        assert_eq!(network_bandwidth(40_000, 2, Overhead { positional: true, tcp: true }), 64_400);
    }

    #[test]
    fn unlimited_keeps_settings() {
        assert_eq!(fit(None, 40_000, 2, Overhead::default()), (40_000, 2));
        assert_eq!(fit(Some(558_000), 72_000, 1, Overhead::default()), (72_000, 1));
    }

    #[test]
    fn tight_limits_lengthen_packets_then_lower_bitrate() {
        // 48 kbit/s: 20 ms packets become 40 ms, then the bitrate drops.
        let (b, f) = fit(Some(48_000), 40_000, 2, Overhead::default());
        assert_eq!(f, 4);
        assert!(network_bandwidth(b, f, Overhead::default()) <= 48_000);
        // 40 ms packets fit 40 kbit/s: 39 bytes × 25 packets/s × 8 = 7800, + 40000.
        assert_eq!(b, 40_000);

        let (b, f) = fit(Some(32_000), 40_000, 2, Overhead::default());
        assert_eq!(f, 4);
        assert!(network_bandwidth(b, f, Overhead::default()) <= 32_000);

        // Never below the floor, even if that still exceeds the limit.
        assert_eq!(fit(Some(1_000), 40_000, 2, Overhead::default()).0, MIN_BITRATE);
    }
}
