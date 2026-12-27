//! A plain record of what Sweep did and when. It only remembers: undoing is done by the quarantine and the
//! `.reg` backups, found by the session name stored with the entry. The file stays on this PC.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::{Ctx, fsx};

const KEEP: usize = 300;
static WRITING: Mutex<()> = Mutex::new(());

/// One action. The file format is the one Sweep 1.x writes, so its history can be taken over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Local time, `2026-12-27T14:05:09`.
    pub t: String,
    /// clean, found, drives, registry, updates, install, uninstall, privacy, startup, service, restored, regrestored
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
}

impl Entry {
    pub fn new(kind: &str) -> Self {
        Self {
            t: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            kind: kind.to_string(),
            ..Self::default()
        }
    }
}

fn file(ctx: &Ctx) -> std::path::PathBuf {
    ctx.dirs.root.join("history.json")
}

/// Newest first. Entries that cannot be read are left out, the rest is kept.
pub fn load(ctx: &Ctx) -> Vec<Entry> {
    let text = std::fs::read_to_string(file(ctx)).unwrap_or_default();
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
    rows.into_iter()
        .filter_map(|r| serde_json::from_value::<Entry>(r).ok())
        .filter(|e| !e.t.is_empty() && !e.kind.is_empty())
        .collect()
}

/// A history that cannot be written is only noted in the log: the action itself has already happened.
pub fn add(ctx: &Ctx, entry: Entry) {
    let _turn = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = load(ctx);
    rows.insert(0, entry);
    rows.truncate(KEEP);
    let saved = serde_json::to_string_pretty(&rows).map_err(std::io::Error::other);
    if let Err(e) = saved.and_then(|text| fsx::write_whole(&file(ctx), &text)) {
        ctx.log(&format!("history: not saved: {e}"));
    }
}

/// Forget the list. The quarantine and the backups stay.
pub fn clear(ctx: &Ctx) {
    let _turn = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = fsx::remove(&file(ctx)) {
        ctx.log(&format!("history: not cleared: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;

    fn ctx(dir: &std::path::Path) -> Ctx {
        Ctx::at(Env::sandbox(dir), dir.join("data")).unwrap()
    }

    #[test]
    fn newest_first_and_limited() {
        let t = tempfile::tempdir().unwrap();
        let c = ctx(t.path());
        for n in 0..KEEP as i64 + 5 {
            add(&c, Entry { n: Some(n), ..Entry::new("clean") });
        }
        let rows = load(&c);
        assert_eq!((rows.len(), rows[0].n), (KEEP, Some(KEEP as i64 + 4)));
        clear(&c);
        assert!(load(&c).is_empty());
    }

    #[test]
    fn reads_what_sweep_1_wrote_and_survives_rubbish() {
        let t = tempfile::tempdir().unwrap();
        let c = ctx(t.path());
        let old = r#"[{"t": "2026-11-14T21:10:00", "kind": "found", "freed": 5046586572.8, "n": 28, "session": "20261114_211000"},
                      {"t": "2026-11-13T10:00:00", "kind": "startup", "what": "Discord", "on": false},
                      {"kind": "no time"}, 5, {"t": "x", "kind": "updates", "n": 2, "names": ["Git", "7-Zip"], "later": 1}]"#;
        std::fs::write(file(&c), old).unwrap();
        let rows = load(&c);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            (rows[0].freed, rows[0].n, rows[0].session.as_str()),
            (Some(5046586572.8), Some(28), "20261114_211000")
        );
        assert_eq!((rows[1].what.as_str(), rows[1].on), ("Discord", Some(false)));
        assert_eq!(rows[2].names, ["Git", "7-Zip"]);
        std::fs::write(file(&c), "not json").unwrap();
        assert!(load(&c).is_empty());
        add(&c, Entry::new("clean"));
        assert_eq!(load(&c).len(), 1);
    }
}
