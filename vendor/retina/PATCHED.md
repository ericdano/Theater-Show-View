# Patched retina 0.4.22

This is [retina](https://github.com/scottlamb/retina) 0.4.22 from crates.io
(MIT OR Apache-2.0), used through `[patch.crates-io]` in the workspace
`Cargo.toml`.

One change, in `src/client/rtp.rs` (`InorderParser::rtcp`): an RTCP compound
packet that fails validation is dropped, with one warning per stream, instead
of ending the session. Some cameras send RTCP whose header length runs past
the end of the packet ("RTCP packet header has length 24 bytes; have only
22"); VLC ignores this, and the video doesn't depend on RTCP. Test:
`malformed_rtcp_dropped`.

Drop this copy once upstream retina tolerates such packets.
