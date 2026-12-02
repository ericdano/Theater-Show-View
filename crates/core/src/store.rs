//! Small JSON persistence helpers. Writes are atomic (temp file + rename) so a
//! crash or power loss mid-save never leaves a half-written file behind.

use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub fn load_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            // Keep the unreadable file for inspection rather than overwriting it.
            log::error!("could not read {}: {e}", path.display());
            let _ = std::fs::copy(path, path.with_extension("json.corrupt"));
            None
        }
    }
}

pub fn save_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("cueview-test-{}", std::process::id()));
        let p = dir.join("x.json");
        super::save_json(&p, &vec![1, 2, 3]).unwrap();
        assert_eq!(super::load_json::<Vec<i32>>(&p), Some(vec![1, 2, 3]));
        std::fs::write(&p, "{broken").unwrap();
        assert_eq!(super::load_json::<Vec<i32>>(&p), None);
        assert!(p.with_extension("json.corrupt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
