//! What the user has set, in `settings.json`. The names are those of Sweep 1.x, so its file can be taken over; what
//! this version does not know stays in the file, and one spoiled value never costs the rest.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::{Ctx, fsx, guard};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `ru` or `en`; empty means the language of Windows.
    #[serde(deserialize_with = "lenient")]
    pub lang: String,
    /// Kinds of junk that were ticked or unticked by hand, by id.
    #[serde(deserialize_with = "lenient")]
    pub junk: BTreeMap<String, bool>,
    /// Drives the user switched on or off for the search for forgotten files, by letter. The others are looked at.
    #[serde(deserialize_with = "lenient")]
    pub search_drives: BTreeMap<String, bool>,
    /// Files and folders that are never touched.
    #[serde(deserialize_with = "lenient")]
    pub keep: Vec<String>,
    /// Empty copies in quarantine after 30 days.
    #[serde(deserialize_with = "lenient_yes")]
    pub auto_purge: bool,
    /// A Windows restore point before big changes.
    #[serde(deserialize_with = "lenient_yes")]
    pub restore_point: bool,
    /// Local time of the last one, `2026-12-27T14:05:09`.
    #[serde(deserialize_with = "lenient")]
    pub last_restore_point: String,
    #[serde(deserialize_with = "lenient")]
    pub prog_updates: ProgramUpdates,
    /// `auto`, `ask` or `off`: Sweep's own updates.
    #[serde(deserialize_with = "lenient")]
    pub update_mode: UpdateMode,
    #[serde(deserialize_with = "lenient")]
    pub skip_version: String,
    #[serde(deserialize_with = "lenient")]
    pub last_self_check: String,
    /// The new version a notification has told about, and when.
    #[serde(deserialize_with = "lenient")]
    pub told_version: String,
    #[serde(deserialize_with = "lenient")]
    pub told_at: String,
    /// The version that was open last: a newer one tells what is new.
    #[serde(deserialize_with = "lenient")]
    pub ran_version: String,
    /// What the cross of the window does.
    #[serde(deserialize_with = "lenient")]
    pub close_action: CloseAction,
    /// Startup entries that were there last time; `None` before the first look.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub startup_seen: Option<Vec<String>>,
    /// The version of the terms the user agreed to.
    #[serde(deserialize_with = "lenient")]
    pub terms_accepted: u32,
    #[serde(deserialize_with = "lenient")]
    pub guard: guard::State,
    /// Everything else in the file: the look of the window and what other versions wrote.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: String::new(),
            junk: BTreeMap::new(),
            search_drives: BTreeMap::new(),
            keep: Vec::new(),
            auto_purge: true,
            restore_point: true,
            last_restore_point: String::new(),
            prog_updates: ProgramUpdates::default(),
            update_mode: UpdateMode::default(),
            skip_version: String::new(),
            last_self_check: String::new(),
            told_version: String::new(),
            told_at: String::new(),
            ran_version: String::new(),
            close_action: CloseAction::default(),
            startup_seen: None,
            terms_accepted: 0,
            guard: guard::State::default(),
            other: Map::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramUpdates {
    /// Look for updates once a day.
    pub auto: bool,
    /// Programs the user does not want to update, by id.
    pub skip: Vec<String>,
    pub last_check: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    Auto,
    #[default]
    Ask,
    Off,
}

/// The names are those of Sweep 1.x.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseAction {
    #[default]
    Ask,
    /// The window goes to the icon next to the clock.
    Tray,
    Quit,
}

fn read<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(from: D) -> Result<T, D::Error> {
    read(from).map(Option::unwrap_or_default)
}

fn lenient_yes<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    read(from).map(|v| v.unwrap_or(true))
}

fn file(ctx: &Ctx) -> std::path::PathBuf {
    ctx.dirs.root.join("settings.json")
}

impl Settings {
    pub fn searches(&self, drive: char) -> bool {
        self.search_drives.get(drive.encode_utf8(&mut [0; 4]) as &str).copied().unwrap_or(true)
    }
}

pub fn load(ctx: &Ctx) -> Settings {
    std::fs::read_to_string(file(ctx)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Settings that cannot be written are only noted in the log: the program goes on with them until it is closed.
pub fn save(ctx: &Ctx, settings: &Settings) {
    let text = serde_json::to_string_pretty(settings).map_err(std::io::Error::other);
    if let Err(e) = text.and_then(|t| fsx::write_whole(&file(ctx), &t)) {
        ctx.log(&format!("settings: not saved: {e}"));
    }
}

/// Now, the way times are written in the settings.
pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// More than `hours` have passed since a time from the settings, or it is not there, or it is in the future.
pub fn is_older(time: &str, hours: i64) -> bool {
    let parsed = ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(time, f).ok());
    parsed.is_none_or(|t| {
        let passed = chrono::Local::now().naive_local() - t;
        passed > chrono::Duration::hours(hours) || passed < chrono::Duration::hours(-1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;

    fn ctx(dir: &std::path::Path) -> Ctx {
        Ctx::at(Env::sandbox(dir), dir.join("data")).unwrap()
    }

    #[test]
    fn settings_of_sweep_1_are_understood_and_kept() {
        let t = tempfile::tempdir().unwrap();
        let c = ctx(t.path());
        assert_eq!(load(&c), Settings::default());
        let old = r#"{"lang": "ru", "theme": "dark", "accent": "violet", "window": {"max": true}, "junk": {"temp": false},
            "restorePoint": false, "closeAction": "tray", "progUpdates": {"auto": true, "skip": ["Git.Git"], "lastCheck": ""}, "updateMode": "off",
            "guard": {"enabled": true, "auto": false, "privacy": ["adid"], "apps": [], "lastRun": "2026-12-01T12:00", "lastBuild": "26100.1",
                      "events": [{"t": "2026-11-01T12:00", "build": "26100.1", "buildChanged": true, "privacy": ["adid"], "apps": [], "fixed": true}], "pending": {}}}"#;
        std::fs::write(file(&c), old).unwrap();
        let s = load(&c);
        assert_eq!((s.lang.as_str(), s.junk["temp"], s.restore_point, s.auto_purge), ("ru", false, false, true));
        assert_eq!((s.prog_updates.auto, s.update_mode, s.close_action), (true, UpdateMode::Off, CloseAction::Tray));
        assert_eq!((s.guard.enabled, s.guard.events.len(), s.guard.pending.is_some()), (true, 1, false));
        assert_eq!(s.other["theme"], "dark");
        save(&c, &s);
        assert_eq!(load(&c), s, "nothing is lost on the way");
        assert!(std::fs::read_to_string(file(&c)).unwrap().contains("\"max\": true"));
    }

    #[test]
    fn one_spoiled_value_costs_only_itself() {
        let t = tempfile::tempdir().unwrap();
        let c = ctx(t.path());
        std::fs::write(
            file(&c),
            r#"{"lang": 5, "junk": [], "autoPurge": "yes", "guard": 1, "updateMode": "?", "skipVersion": "2.0.1"}"#,
        )
        .unwrap();
        assert_eq!(load(&c), Settings { skip_version: "2.0.1".into(), ..Settings::default() });
        std::fs::write(file(&c), "not json").unwrap();
        assert_eq!(load(&c), Settings::default());
    }

    #[test]
    fn times() {
        assert!(
            !is_older(&now(), 1)
                && is_older("", 1)
                && is_older("2020-01-01T00:00:00", 24)
                && is_older("2020-01-01T00:00", 24)
        );
        assert!(is_older("2999-01-01T00:00:00", 24), "a clock that was wrong once does not stop the checks for good");
    }
}
