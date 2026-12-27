//! Cleaning the registry: four safe kinds of entries, always with a `.reg` backup first.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;

use crate::registry::{Registry, Value};
use crate::{Ctx, Text, fsx, quarantine, sys};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// Everything inside the key.
    Everything,
    /// Values named after a program (`C:\x\app.exe.FriendlyAppName`) that is gone.
    NamesOfGone,
    /// Subkeys whose default value is a program that is gone.
    KeysOfGone,
    /// Values that start a program that is gone.
    CommandsOfGone,
}

pub struct Category {
    pub id: &'static str,
    pub name: Text,
    pub hint: Text,
    pub keys: &'static [&'static str],
    rule: Rule,
    /// False for the user's own history: it is not an error and is cleaned only when ticked by hand.
    pub problem: bool,
}

pub const CATEGORIES: [Category; 4] = [
    Category {
        id: "mru",
        name: Text::new("Списки недавних документов и команд", "Recent documents and commands"),
        hint: Text::new(
            "RecentDocs, RunMRU, история диалогов «Открыть» и «Сохранить». Это ваша история, а не ошибки, поэтому не отмечено",
            "RecentDocs, RunMRU, Open and Save dialog history. This is your history, not errors, so it is not ticked",
        ),
        keys: &[
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RecentDocs",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\OpenSavePidlMRU",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ComDlg32\LastVisitedPidlMRU",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\TypedPaths",
        ],
        rule: Rule::Everything,
        problem: false,
    },
    // Only names of programs that are gone: clearing the whole cache makes "Open with" and Default apps lose
    // their names until Windows reads them again
    Category {
        id: "muicache",
        name: Text::new("Кэш названий программ (MuiCache)", "Program name cache (MuiCache)"),
        hint: Text::new(
            "Названия удалённых программ. Записи установленных программ остаются",
            "Names of removed programs. Entries of installed programs stay",
        ),
        keys: &[r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"],
        rule: Rule::NamesOfGone,
        problem: true,
    },
    Category {
        id: "apppaths",
        name: Text::new("Пути к удалённым программам (App Paths)", "Paths to removed programs (App Paths)"),
        hint: Text::new(
            "Записи, у которых исполняемый файл уже не существует",
            "Entries whose executable no longer exists",
        ),
        keys: &[
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths",
        ],
        rule: Rule::KeysOfGone,
        problem: true,
    },
    Category {
        id: "deadrun",
        name: Text::new("Автозагрузка несуществующих программ", "Startup entries for missing programs"),
        hint: Text::new("Записи Run, чей файл удалён с диска", "Run entries whose file was deleted"),
        keys: &[
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        ],
        rule: Rule::CommandsOfGone,
        problem: true,
    },
];

/// One thing to remove.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Found {
    /// The key that is exported before the removal.
    pub backup: String,
    pub key: String,
    /// The value to remove; `None` means the whole key.
    pub value: Option<String>,
}

/// Is the program behind this path gone for sure?
///
/// Missing only when surely missing: a bare name (`rundll32.exe`) is found through PATH, a Store app alias in
/// WindowsApps is not an ordinary file, and a disk that is not connected says nothing about its files.
pub fn is_gone(path: &str) -> bool {
    let drive = path.get(..3).filter(|p| p.as_bytes()[0].is_ascii_alphabetic() && p.ends_with(r":\"));
    let Some(root) = drive else { return false };
    if path.to_lowercase().contains(r"\windowsapps\") || fs::metadata(root).is_err() {
        return false;
    }
    fs::symlink_metadata(path).is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// The program in a command line: `"C:\a b\c.exe" /x` and `C:\a b\c.exe /x` both give `C:\a b\c.exe`.
pub fn program_of(command: &str) -> String {
    let command = sys::expand_vars(command.trim());
    if let Some(rest) = command.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].to_string();
    }
    let lower = command.to_ascii_lowercase();
    let end = [".exe", ".cmd", ".bat", ".com"].iter().filter_map(|e| lower.find(e).map(|at| at + e.len())).min();
    match end {
        Some(end) => command[..end].to_string(),
        None => command.split(' ').next().unwrap_or_default().to_string(),
    }
}

/// What a category would remove. Changes nothing.
pub fn scan(category: &Category, reg: &impl Registry) -> Vec<Found> {
    scan_with(category, reg, &is_gone)
}

fn scan_with(category: &Category, reg: &impl Registry, gone: &dyn Fn(&str) -> bool) -> Vec<Found> {
    let mut out = Vec::new();
    for &key in category.keys {
        let subkeys = || reg.subkeys(key).into_iter().map(move |s| format!("{key}\\{s}"));
        let mut add = |key: String, value: Option<String>| {
            let backup = category.keys.iter().find(|k| key.starts_with(**k)).unwrap_or(&key.as_str()).to_string();
            out.push(Found { backup, key, value });
        };
        match category.rule {
            Rule::Everything => {
                subkeys().for_each(|k| add(k, None));
                reg.values(key).into_iter().for_each(|(name, _)| add(key.into(), Some(name)));
            }
            Rule::NamesOfGone => {
                for (name, _) in reg.values(key) {
                    let program = name.strip_suffix(".FriendlyAppName").or(name.strip_suffix(".ApplicationCompany"));
                    if program.is_some_and(gone) {
                        add(key.into(), Some(name));
                    }
                }
            }
            Rule::KeysOfGone => {
                for k in subkeys() {
                    let command = reg.value(&k, "").and_then(|v| v.text().map(program_of)).unwrap_or_default();
                    if !command.is_empty() && gone(&command) {
                        add(k, None);
                    }
                }
            }
            Rule::CommandsOfGone => {
                for (name, value) in reg.values(key) {
                    let (Value::Text(command) | Value::Expand(command)) = value else { continue };
                    if gone(&program_of(&command)) {
                        add(key.into(), Some(name));
                    }
                }
            }
        }
    }
    out
}

/// Remove what was found. Each key is exported first; if that fails, nothing in it is touched.
/// Returns how many entries were removed.
pub fn clean(ctx: &Ctx, found: &[Found], session: &str, reg: &impl Registry) -> usize {
    let mut groups: BTreeMap<&str, Vec<&Found>> = BTreeMap::new();
    for f in found {
        groups.entry(&f.backup).or_default().push(f);
    }
    let mut done = 0;
    for (root, entries) in groups {
        let file = ctx.dirs.reg_backup.join(backup_name(session, root));
        // The first backup of a session has everything the later ones would, so it is never written over
        if !file.exists()
            && let Err(e) = reg.export(root, &file)
        {
            ctx.log(&format!("registry: {root} left as it is, the backup failed: {e}"));
            let _ = fsx::remove(&file);
            continue;
        }
        for f in entries {
            let removed = match &f.value {
                Some(name) => reg.delete_value(&f.key, name),
                None => reg.delete_key(&f.key),
            };
            match removed {
                Ok(()) => done += 1,
                Err(e) => ctx.log(&format!("registry: {} {}: {e}", f.key, f.value.as_deref().unwrap_or_default())),
            }
        }
    }
    done
}

/// `20261227_140509_HKCU_Software_..._Run.reg`, the way Sweep 1.x names them.
fn backup_name(session: &str, key: &str) -> String {
    let key: String = key
        .chars()
        .map(|c| if c == '\\' || c == ':' { '_' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
        .collect();
    format!("{session}_{key}.reg")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Backup {
    pub session: String,
    /// Seconds since 1970.
    pub time: i64,
    pub files: usize,
}

/// Backups by session, newest first.
pub fn backups(ctx: &Ctx) -> Vec<Backup> {
    let mut sessions: BTreeMap<String, usize> = BTreeMap::new();
    for f in quarantine::backups(ctx, None) {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(session) = name.get(..15).filter(|s| quarantine::session_time(s).is_some()) {
            *sessions.entry(session.to_string()).or_default() += 1;
        }
    }
    let time = |s: &str| quarantine::session_time(s).map_or(0, |t| t.timestamp());
    sessions.into_iter().rev().map(|(s, files)| Backup { time: time(&s), session: s, files }).collect()
}

/// Bring back the registry keys and scheduled tasks saved in a session. A backup that did not go back stays.
/// Returns how many did.
pub fn restore(ctx: &Ctx, session: &str, reg: &impl Registry) -> usize {
    let mut done = 0;
    for f in quarantine::backups(ctx, Some(session)) {
        let is_task = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"));
        let back = if is_task { restore_task(&f) } else { reg.import(&f) };
        match back.and_then(|()| fsx::remove(&f)) {
            Ok(()) => done += 1,
            Err(e) => ctx.log(&format!("restore {}: {e}", f.display())),
        }
    }
    done
}

fn restore_task(file: &Path) -> std::io::Result<()> {
    let bytes = fs::read(file)?;
    let xml = match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let name = xml.split_once("<URI>").and_then(|(_, rest)| rest.split_once("</URI>")).map(|(name, _)| name.trim());
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "no task name in the file"));
    };
    sys::run_hidden("schtasks.exe", &["/Create", "/TN", name, "/XML", &file.to_string_lossy(), "/F"])
}

/// How many separate entries were found, by category id. For the summary on the overview.
pub fn problems(reg: &impl Registry) -> usize {
    CATEGORIES.iter().filter(|c| c.problem).map(|c| scan(c, reg).into_iter().collect::<BTreeSet<_>>().len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::registry::MemoryRegistry;

    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const PATHS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths";
    const MUI: &str = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";

    fn category(id: &str) -> &'static Category {
        CATEGORIES.iter().find(|c| c.id == id).unwrap()
    }

    fn gone(path: &str) -> bool {
        path.starts_with(r"C:\Gone\")
    }

    fn sample() -> MemoryRegistry {
        let r = MemoryRegistry::default();
        let text = |s: &str| Value::Text(s.to_string());
        r.set(RUN, "Bare", &text("rundll32.exe shell32.dll,Control_RunDLL")).unwrap();
        r.set(RUN, "Gone", &text(r#""C:\Gone\app.exe" /quiet"#)).unwrap();
        r.set(RUN, "Here", &text(r"C:\Here\my app.exe -tray")).unwrap();
        r.set(RUN, "Number", &Value::Number(5)).unwrap();
        r.set(&format!(r"{PATHS}\gone.exe"), "", &text(r"C:\Gone\gone.exe")).unwrap();
        r.set(&format!(r"{PATHS}\here.exe"), "", &text(r"C:\Here\here.exe")).unwrap();
        r.set(&format!(r"{PATHS}\empty.exe"), "Path", &text(r"C:\Gone")).unwrap();
        r.set(MUI, r"C:\Gone\x.exe.FriendlyAppName", &text("X")).unwrap();
        r.set(MUI, r"C:\Here\y.exe.FriendlyAppName", &text("Y")).unwrap();
        r.set(MUI, "LangID", &Value::Bytes(3, vec![9, 4])).unwrap();
        r
    }

    #[test]
    fn programs_in_command_lines() {
        for (command, program) in [
            (r#""C:\a b\c.exe" /x "y.exe""#, r"C:\a b\c.exe"),
            (r"C:\a b\c.EXE /x", r"C:\a b\c.EXE"),
            ("rundll32.exe x.dll,Run", "rundll32.exe"),
            (r"C:\tool /x", r"C:\tool"),
            (r"  C:\Программы\игра.exe -t", r"C:\Программы\игра.exe"),
            (r"C:\x.cmd y.exe", r"C:\x.cmd"),
            ("", ""),
        ] {
            assert_eq!(program_of(command), program, "{command}");
        }
    }

    #[test]
    fn only_what_is_surely_missing_is_gone() {
        for path in ["rundll32.exe", "", r"\\server\share\app.exe", "Ж:\\x.exe", "C:x"] {
            assert!(!is_gone(path), "{path:?}");
        }
        assert!(!is_gone(r"C:\Users\a\AppData\Local\Microsoft\WindowsApps\python.exe"));
        assert!(!is_gone(r"Q:\Games\game.exe"), "the disk is not connected");
        #[cfg(windows)]
        {
            assert!(is_gone(r"C:\SweepGone\gone.exe"));
            assert!(!is_gone(r"C:\Windows\notepad.exe"));
        }
    }

    #[test]
    fn finds_only_leftovers_of_missing_programs() {
        let r = sample();
        let names = |id: &str| -> Vec<(String, Option<String>)> {
            scan_with(category(id), &r, &gone).into_iter().map(|f| (f.key, f.value)).collect()
        };
        assert_eq!(names("deadrun"), [(RUN.into(), Some("Gone".into()))]);
        assert_eq!(names("apppaths"), [(format!(r"{PATHS}\gone.exe"), None)]);
        assert_eq!(names("muicache"), [(MUI.into(), Some(r"C:\Gone\x.exe.FriendlyAppName".into()))]);
    }

    #[test]
    fn history_lists_are_not_problems_and_are_emptied_whole() {
        let r = MemoryRegistry::default();
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RecentDocs";
        r.set(key, "MRUListEx", &Value::Bytes(3, vec![1])).unwrap();
        r.set(&format!(r"{key}\.txt"), "0", &Value::Bytes(3, vec![1])).unwrap();
        let mru = category("mru");
        assert!(!mru.problem && CATEGORIES.iter().filter(|c| !c.problem).count() == 1);
        let found = scan(mru, &r);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|f| f.backup == key));
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        assert_eq!(clean(&c, &found, "20261227_120000", &r), 2);
        assert!(scan(mru, &r).is_empty() && r.key_exists(key));
        assert_eq!(problems(&r), 0);
    }

    #[test]
    fn nothing_is_removed_without_a_backup() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = sample();
        let found = scan_with(category("deadrun"), &r, &gone);
        // a file where the backup folder should be
        std::fs::remove_dir(&c.dirs.reg_backup).unwrap();
        std::fs::write(&c.dirs.reg_backup, "").unwrap();
        assert_eq!(clean(&c, &found, "20261227_120000", &r), 0);
        assert!(r.value(RUN, "Gone").is_some());
        std::fs::remove_file(&c.dirs.reg_backup).unwrap();
        std::fs::create_dir(&c.dirs.reg_backup).unwrap();
        assert_eq!(clean(&c, &found, "20261227_120000", &r), 1);
        assert!(r.value(RUN, "Gone").is_none() && r.value(RUN, "Here").is_some());
        let b = backups(&c);
        assert_eq!((b.len(), b[0].session.as_str(), b[0].files), (1, "20261227_120000", 1));
        assert_eq!(restore(&c, "20261227_120000", &r), 1);
        assert!(backups(&c).is_empty(), "a restored backup leaves the list");
    }

    #[test]
    fn file_types_and_default_programs_are_out_of_reach() {
        for key in CATEGORIES.iter().flat_map(|c| c.keys) {
            let key = key.to_lowercase();
            assert!(!["fileexts", "associations", r"\classes\."].iter().any(|x| key.contains(x)), "{key}");
            assert!(!key.ends_with(r"\classes"));
        }
        assert_eq!(
            backup_name("20261227_120000", r"HKLM\SOFTWARE\App Paths"),
            "20261227_120000_HKLM_SOFTWARE_AppPaths.reg"
        );
    }
}
