//! Programs that start with Windows: everything Task Manager shows on its Startup apps page, switched the same way
//! Task Manager does it, so the entries themselves are never touched.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::registry::{Registry, Value};
use crate::{Ctx, shortcut, sys};

/// Where the entry is written down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Source {
    /// The Run key of this user.
    User,
    /// The Run key of all users, and the one for 32-bit programs.
    System,
    System32,
    /// The Startup folder of this user, and the common one.
    Folder,
    FolderAll,
    /// An app from Microsoft Store.
    Store,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub source: Source,
    /// The name Windows knows it by.
    pub name: String,
    /// The name to show.
    pub title: String,
    pub command: String,
    pub enabled: bool,
    /// Set by an administrator's policy: cannot be switched.
    pub locked: bool,
    /// The key that holds the on/off state.
    state: String,
}

impl Entry {
    /// The same after the list was read again, so a click never lands on the wrong row.
    pub fn id(&self) -> String {
        format!("{:?}|{}", self.source, self.name)
    }

    /// The state of entries for all users can only be changed by an administrator.
    pub fn needs_admin(&self) -> bool {
        self.state.starts_with("HKLM")
    }
}

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const RUN_KEYS: [(Source, &str, &str, &str); 3] = [
    (Source::User, r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "HKCU", "Run"),
    (Source::System, r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run", "HKLM", "Run"),
    (Source::System32, r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", "HKLM", "Run32"),
];
const STORE: &str =
    r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// The folder Windows has under this name now; people move them.
pub(crate) fn shell_folder(reg: &impl Registry, root: &str, name: &str) -> Option<PathBuf> {
    let key = format!(r"{root}\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders");
    let value = reg.value(&key, name)?;
    Some(PathBuf::from(sys::expand_vars(value.text()?))).filter(|p| !p.as_os_str().is_empty())
}

/// Odd first byte: switched off. No value: nobody ever switched it, so it is on.
fn is_on(reg: &impl Registry, state: &str, name: &str) -> bool {
    match reg.value(state, name) {
        Some(Value::Bytes(_, bytes)) => bytes.first().is_none_or(|b| b & 1 == 0),
        _ => true,
    }
}

/// `titles` are the names of Store apps by family name, from [`sys::store_titles`].
pub fn entries(ctx: &Ctx, reg: &impl Registry, titles: &[(String, String)]) -> Vec<Entry> {
    let mut out = Vec::new();
    for (source, key, root, list) in RUN_KEYS {
        let state = format!(r"{root}\{APPROVED}\{list}");
        for (name, value) in reg.values(key) {
            let Some(command) = value.text().filter(|_| !name.is_empty()) else { continue };
            let enabled = is_on(reg, &state, &name);
            let (title, command) = (name.clone(), command.trim().to_string());
            out.push(Entry { source, title, command, enabled, locked: false, state: state.clone(), name });
        }
    }
    let menu = |base: &PathBuf| {
        ["Microsoft", "Windows", "Start Menu", "Programs", "Startup"].iter().fold(base.clone(), |p, part| p.join(part))
    };
    let folders = [
        (Source::Folder, "HKCU", shell_folder(reg, "HKCU", "Startup").unwrap_or_else(|| menu(&ctx.env.app_data))),
        (
            Source::FolderAll,
            "HKLM",
            shell_folder(reg, "HKLM", "Common Startup").unwrap_or_else(|| menu(&ctx.env.program_data)),
        ),
    ];
    for (source, root, folder) in folders {
        let state = format!(r"{root}\{APPROVED}\StartupFolder");
        for file in fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.is_file()) {
            let text = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
            let name = text(file.file_name());
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let target = shortcut::read(&file).map(|t| format!("{} {}", t.program, t.arguments).trim().to_string());
            out.push(Entry {
                source,
                title: text(file.file_stem()),
                command: target.unwrap_or_else(|| file.to_string_lossy().into_owned()),
                enabled: is_on(reg, &state, &name),
                locked: false,
                state: state.clone(),
                name,
            });
        }
    }
    let titles: HashMap<String, &str> = titles.iter().map(|(f, t)| (f.to_lowercase(), t.as_str())).collect();
    for family in reg.subkeys(STORE) {
        let title = titles.get(&family.to_lowercase());
        if title.is_none() && !titles.is_empty() {
            continue; // the app is gone, only its settings are left
        }
        for name in reg.subkeys(&format!(r"{STORE}\{family}")) {
            let state = format!(r"{STORE}\{family}\{name}");
            let Some(value) = reg.value(&state, "State").and_then(|v| v.number()) else { continue };
            out.push(Entry {
                source: Source::Store,
                title: match title {
                    Some(t) if !t.is_empty() => t.to_string(),
                    _ => family.split('_').next().unwrap_or_default().to_string(),
                },
                command: family.clone(),
                enabled: value == 2 || value == 4,
                locked: value == 3 || value == 4,
                state,
                name,
            });
        }
    }
    out
}

/// Switch an entry on or off, the way Task Manager does. Fails when Windows refuses or takes the change back.
pub fn set(reg: &impl Registry, entry: &Entry, on: bool) -> io::Result<()> {
    let refused = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, format!("{}: {why}", entry.name));
    if entry.locked {
        return Err(refused("set by a policy"));
    }
    let (name, value) = if entry.source == Source::Store {
        ("State", Value::Number(if on { 2 } else { 1 })) // 1 is "switched off by the user"
    } else {
        let mut bytes = vec![0u8; 12];
        bytes[0] = if on { 2 } else { 3 };
        if !on {
            bytes[4..].copy_from_slice(&windows_time().to_le_bytes()); // since when it is off
        }
        (entry.name.as_str(), Value::Bytes(3, bytes))
    };
    reg.set(&entry.state, name, &value)?;
    if reg.value(&entry.state, name) != Some(value) {
        return Err(refused("the change did not stay"));
    }
    Ok(())
}

/// Now, in the units of Windows: 100 ns since 1601.
fn windows_time() -> u64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    since_1970.as_nanos() as u64 / 100 + 116_444_736_000_000_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::registry::MemoryRegistry;

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    #[test]
    fn everything_task_manager_shows() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        r.set(RUN_KEYS[0].1, "Дискорд", &text(r"C:\Discord\Update.exe --start ")).unwrap();
        r.set(RUN_KEYS[0].1, "", &text("nameless")).unwrap();
        r.set(RUN_KEYS[1].1, "Audio", &Value::Expand(r"%windir%\audio.exe".into())).unwrap();
        r.set(RUN_KEYS[2].1, "Old", &text(r"C:\old.exe")).unwrap();
        r.set(&format!(r"HKLM\{APPROVED}\Run32"), "Old", &Value::Bytes(3, vec![7, 0, 0])).unwrap();
        r.set(&format!(r"HKCU\{APPROVED}\Run"), "Дискорд", &Value::Bytes(3, vec![6, 0, 0])).unwrap();
        // the user's folder was moved, the common one is where it always is
        let moved = t.path().join("moved");
        let folders = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
        r.set(folders, "Startup", &Value::Expand(moved.to_string_lossy().into())).unwrap();
        fs::create_dir_all(&moved).unwrap();
        fs::write(moved.join("notes.bat"), "").unwrap();
        fs::write(moved.join("Desktop.ini"), "").unwrap();
        let common = c.env.program_data.join("Microsoft/Windows/Start Menu/Programs/Startup");
        fs::create_dir_all(&common).unwrap();
        fs::write(common.join("broken.lnk"), "x").unwrap();
        r.set(&format!(r"{STORE}\Spotify_abc\Task"), "State", &Value::Number(2)).unwrap();
        r.set(&format!(r"{STORE}\Spotify_abc\Other"), "Something", &Value::Number(2)).unwrap();
        r.set(&format!(r"{STORE}\Gone_abc\Task"), "State", &Value::Number(2)).unwrap();
        r.set(&format!(r"{STORE}\Policy_abc\Task"), "State", &Value::Number(4)).unwrap();
        let titles = [("spotify_ABC".to_string(), "Spotify".to_string()), ("Policy_abc".to_string(), String::new())];

        let got = entries(&c, &r, &titles);
        let brief: Vec<_> = got.iter().map(|e| (e.source, e.title.as_str(), e.enabled, e.locked)).collect();
        assert_eq!(
            brief,
            [
                (Source::User, "Дискорд", true, false),
                (Source::System, "Audio", true, false),
                (Source::System32, "Old", false, false),
                (Source::Folder, "notes", true, false),
                (Source::FolderAll, "broken", true, false),
                (Source::Store, "Policy", true, true),
                (Source::Store, "Spotify", true, false),
            ]
        );
        assert_eq!(got[0].command, r"C:\Discord\Update.exe --start");
        assert_eq!(got[0].id(), "User|Дискорд");
        assert!(!got[0].needs_admin() && got[1].needs_admin() && got[4].needs_admin() && !got[6].needs_admin());

        for (n, e) in got.iter().enumerate().filter(|(_, e)| !e.locked) {
            set(&r, e, false).unwrap();
            assert!(!entries(&c, &r, &titles)[n].enabled, "{}", e.title);
            set(&r, e, true).unwrap();
            assert!(entries(&c, &r, &titles)[n].enabled, "{}", e.title);
        }
        assert!(set(&r, &got[5], false).is_err());
        assert_eq!(r.value(&got[6].state, "State"), Some(Value::Number(2)));
        assert_eq!(entries(&c, &r, &[]).len(), 8, "without the list of apps nothing is hidden");
    }

    #[test]
    fn windows_time_is_in_this_century() {
        let year = windows_time() / 10_000_000 / 31_556_952 + 1601;
        assert!((2026..2100).contains(&year), "{year}");
    }
}
