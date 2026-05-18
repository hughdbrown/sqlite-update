use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default = "default_version")]
    pub version: u32,
    pub tables: BTreeMap<String, BTreeMap<String, TableState>>,
}
fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TableState {
    pub column_order: Vec<String>,
}

/// Canonicalize and stringify a path for use as a state.json key.
/// Falls back to the original lossy string if canonicalize fails (e.g. file deleted).
pub fn canonicalize_path(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_string()
}

impl State {
    pub fn get_order(&self, key: &str, table: &str) -> Option<&Vec<String>> {
        self.tables.get(key)?.get(table).map(|t| &t.column_order)
    }
    pub fn set_order(&mut self, key: &str, table: &str, order: Vec<String>) {
        self.tables.entry(key.to_string()).or_default().insert(
            table.to_string(),
            TableState {
                column_order: order,
            },
        );
    }
}

pub fn state_file_path() -> Option<PathBuf> {
    let pd = directories::ProjectDirs::from("", "", "sqlite-update")?;
    Some(pd.config_dir().join("state.json"))
}

pub fn load(path: &Path) -> std::io::Result<State> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<State>(&bytes) {
        Ok(s) => Ok(s),
        Err(e) => {
            eprintln!(
                "warning: failed to parse {}: {e}; using defaults",
                path.display()
            );
            Ok(State::default())
        }
    }
}

pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|e| std::io::Error::other(format!("serializing state.json: {e}")))?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn load_missing_returns_default() {
        let d = tempdir().unwrap();
        assert_eq!(
            load(&d.path().join("state.json")).unwrap(),
            State::default()
        );
    }
    #[test]
    fn save_then_load_roundtrip() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        let mut s = State::default();
        s.set_order(
            "/abs/foo.db",
            "users",
            vec!["id".into(), "email".into(), "name".into()],
        );
        save(&p, &s).unwrap();
        assert_eq!(
            load(&p).unwrap().get_order("/abs/foo.db", "users"),
            Some(&vec!["id".into(), "email".into(), "name".into()])
        );
    }
    #[test]
    fn corrupt_file_yields_default() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(load(&p).unwrap(), State::default());
    }
    #[test]
    fn atomic_save_leaves_no_tmp() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        save(&p, &State::default()).unwrap();
        assert!(!p.with_extension("json.tmp").exists());
    }
    #[cfg(unix)]
    #[test]
    fn canonicalize_path_collapses_symlinks() {
        // Two different spellings (a file and a symlink to it) must produce the same key.
        // Avoids `std::env::set_current_dir`, which would race other parallel tests.
        let d = tempdir().unwrap();
        let real = d.path().join("real.db");
        std::fs::write(&real, b"x").unwrap();
        let link = d.path().join("link.db");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(canonicalize_path(&real), canonicalize_path(&link));
    }
}
