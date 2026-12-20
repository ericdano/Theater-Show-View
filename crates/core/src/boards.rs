//! Stage view boards saved on the server, by name, for TV screens (kiosks).
//!
//! A board is arranged in any app's Stage view (panel positions and sizes,
//! colours, text size) and saved here under a name. A kiosk, a browser
//! showing `http://<server>:47100/?board=<name>`, shows that board and follows
//! every change to it. The layout itself is the app's business: it is stored
//! as given, as JSON.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Emit;
use crate::store::{load_json, save_json};

/// Largest layout accepted, as JSON text.
const MAX_LAYOUT: usize = 256 * 1024;
const MAX_BOARDS: usize = 100;
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub name: String,
    /// The app's Stage view layout: panels, colours, text size.
    pub layout: Value,
    /// Unix time in ms.
    pub updated_at: u64,
}

pub struct Boards {
    path: Option<PathBuf>,
    list: Mutex<Vec<Board>>,
    emit: Arc<dyn Emit>,
}

/// Names match whatever their case and surrounding spaces.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl Boards {
    pub fn new(emit: Arc<dyn Emit>, path: Option<PathBuf>) -> Boards {
        let list = path.as_deref().and_then(load_json::<Vec<Board>>).unwrap_or_default();
        Boards { path, list: Mutex::new(list), emit }
    }

    /// Every board, by name.
    pub fn snapshot(&self) -> Vec<Board> {
        let mut list = self.list.lock().unwrap().clone();
        list.sort_by_key(|b| b.name.to_lowercase());
        list
    }

    /// Save a board, replacing any board of the same name.
    pub fn save(&self, name: &str, layout: Value) -> Result<Board, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("give the board a name".into());
        }
        if name.chars().count() > MAX_NAME {
            return Err(format!("board names can be at most {MAX_NAME} characters"));
        }
        if !layout.is_object() {
            return Err("not a Stage view layout".into());
        }
        if layout.to_string().len() > MAX_LAYOUT {
            return Err("this layout is too large to save".into());
        }
        let updated_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let board = Board { name: name.to_string(), layout, updated_at };
        {
            let mut list = self.list.lock().unwrap();
            match list.iter().position(|b| same(&b.name, name)) {
                Some(i) => list[i] = board.clone(),
                None if list.len() >= MAX_BOARDS => return Err(format!("at most {MAX_BOARDS} boards")),
                None => list.push(board.clone()),
            }
        }
        self.changed();
        Ok(board)
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        {
            let mut list = self.list.lock().unwrap();
            let before = list.len();
            list.retain(|b| !same(&b.name, name));
            if list.len() == before {
                return Err(format!("no board called “{}”", name.trim()));
            }
        }
        self.changed();
        Ok(())
    }

    fn changed(&self) {
        let list = self.snapshot();
        if let Some(p) = &self.path
            && let Err(e) = save_json(p, &list)
        {
            log::error!("could not save boards: {e}");
        }
        self.emit.emit("boards", json!({ "boards": list }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl Emit for Quiet {
        fn emit(&self, _: &str, _: Value) {}
    }

    #[test]
    fn save_replace_remove() {
        let dir = std::env::temp_dir().join(format!("cueview-boards-{}", std::process::id()));
        let path = dir.join("boards.json");
        let b = Boards::new(Arc::new(Quiet), Some(path.clone()));
        assert!(b.save("  ", json!({})).is_err());
        assert!(b.save("TV", json!([])).is_err());
        b.save("Backstage TV", json!({ "panels": [1] })).unwrap();
        b.save(" backstage tv ", json!({ "panels": [2] })).unwrap();
        b.save("Booth", json!({})).unwrap();
        let list = b.snapshot();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "backstage tv");
        assert_eq!(list[0].layout, json!({ "panels": [2] }));
        // Kept across restarts.
        let again = Boards::new(Arc::new(Quiet), Some(path));
        assert_eq!(again.snapshot().len(), 2);
        again.remove("BOOTH").unwrap();
        assert!(again.remove("Booth").is_err());
        assert_eq!(again.snapshot().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
