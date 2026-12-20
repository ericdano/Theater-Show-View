//! The app's pages, built into the program (see `build.rs`), so a browser
//! pointed at the server shows Stage view: TV screens (kiosks).

include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// A file by its path (`index.html`, `_app/…`), with its content type.
pub fn file(path: &str) -> Option<(&'static [u8], &'static str)> {
    let path = path.trim_start_matches('/');
    let bytes = FILES.iter().find(|(p, _)| *p == path)?.1;
    Some((bytes, content_type(path)))
}

/// Whether the pages were built into this program.
pub fn available() -> bool {
    file("index.html").is_some()
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
