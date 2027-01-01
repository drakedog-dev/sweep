//! Cleaning the registry: six safe kinds of entries, always with a `.reg` backup first.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;

use crate::registry::{Registry, Value};
use crate::{Ctx, Text, fsx, host, quarantine, sys};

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
    /// Values named after a file that is gone.
    FilesOfGone,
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

pub const CATEGORIES: [Category; 6] = [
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
        id: "compat",
        name: Text::new("Совместимость удалённых программ", "Compatibility of removed programs"),
        hint: Text::new(
            "Отметки и настройки совместимости для файлов, которых уже нет на диске",
            "Compatibility marks and settings for files that are no longer on the disk",
        ),
        keys: &[
            r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
            r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
        ],
        rule: Rule::FilesOfGone,
        problem: true,
    },
    Category {
        id: "shared",
        name: Text::new("Счётчики удалённых библиотек (SharedDLLs)", "Counters of removed libraries (SharedDLLs)"),
        hint: Text::new(
            "Установщики считают, сколько программ пользуется общим файлом. Здесь только файлы, которых уже нет",
            "Installers count how many programs use a shared file. Only files that no longer exist are here",
        ),
        keys: &[
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs",
            r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\SharedDLLs",
        ],
        rule: Rule::FilesOfGone,
        problem: true,
    },
    Category {
        id: "deadrun",
        name: Text::new("Автозагрузка несуществующих программ", "Startup entries for missing programs"),
        hint: Text::new("Записи Run, чей файл удалён с диска", "Run entries whose file was deleted"),
        keys: &[
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKCU\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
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
/// WindowsApps is not an ordinary file, and a disk that is not connected says nothing about its files. Nor does an
/// external one: another disk may have its letter now, and the games on the first one are not gone.
pub fn is_gone(path: &str) -> bool {
    let drive = path.get(..3).filter(|p| p.as_bytes()[0].is_ascii_alphabetic() && p.ends_with(r":\"));
    let Some(root) = drive else { return false };
    // Letters that no file name has: the path came through an encoding that does not know them, nobody can say what it was
    let unreadable = path.contains(['?', '*', '\u{FFFD}']);
    if unreadable || path.to_lowercase().contains(r"\windowsapps\") || fs::metadata(root).is_err() {
        return false;
    }
    fs::symlink_metadata(path).is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
        && !sys::is_portable(char::from(path.as_bytes()[0]))
}

/// The program in a command line: `"C:\a b\c.exe" /x` and `C:\a b\c.exe /x` both give `C:\a b\c.exe`.
/// For names and comparisons; whether the program is there is a question for [`is_dead_command`].
pub fn program_of(command: &str) -> String {
    let command = sys::expand_vars(command.trim());
    if let Some(program) = quoted(&command) {
        return program.to_string();
    }
    let lower = command.to_ascii_lowercase();
    // The end of a name, not a piece of a folder such as `C:\Users\ivan.company\`
    let ends = |at: usize| lower[at..].chars().next().is_none_or(|c| c.is_whitespace() || matches!(c, '"' | ','));
    let of = |e: &str| lower.match_indices(e).map(|(at, _)| at + e.len()).find(|at| ends(*at));
    match [".exe", ".cmd", ".bat", ".com"].iter().filter_map(|e| of(e)).min() {
        Some(end) => command[..end].to_string(),
        None => command.split(' ').next().unwrap_or_default().to_string(),
    }
}

fn quoted(command: &str) -> Option<&str> {
    let rest = command.strip_prefix('"')?;
    Some(&rest[..rest.find('"')?])
}

/// Does this command line start a program that is gone? Read the way Windows reads it: without quotes every space may
/// be the end of the program, and `.exe` may be left out. Only when nothing of that exists the program is gone.
pub fn is_dead_command(command: &str, gone: &dyn Fn(&str) -> bool) -> bool {
    let command = sys::expand_vars(command.trim());
    let is_gone = |program: &str| gone(program) && gone(&format!("{program}.exe"));
    if let Some(program) = quoted(&command) {
        return is_gone(program);
    }
    let spaces = command.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(at, _)| at);
    let programs = spaces.chain([command.len()]).map(|end| command[..end].trim_end());
    // From the first sign that no file name has, only arguments follow
    let named = |p: &&str| {
        !p.chars().enumerate().any(|(n, c)| matches!(c, '"' | '<' | '>' | '|' | '?' | '*') || c == ':' && n != 1)
    };
    let mut any = false;
    for program in programs.take_while(named) {
        // `C:\Program Files (x86)\...` begins with a folder that is there and has nothing to do with it
        let only_a_folder = program.len() < command.len() && Path::new(program).is_dir();
        if !is_gone(program) && !only_a_folder {
            return false;
        }
        any = true;
    }
    any
}

/// What a category would remove. Changes nothing.
pub fn scan(category: &Category, reg: &impl Registry) -> Vec<Found> {
    let windows = sys::expand_vars("%SystemRoot%").to_lowercase() + "\\";
    // What Windows wrote about its own files is its business: an update brings it back anyway
    scan_with(category, reg, &|path| is_gone(path) && !path.to_lowercase().starts_with(&windows))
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
                    if reg.value(&k, "").is_some_and(|v| v.text().is_some_and(|command| is_dead_command(command, gone)))
                    {
                        add(k, None);
                    }
                }
            }
            Rule::CommandsOfGone => {
                for (name, value) in reg.values(key) {
                    let (Value::Text(command) | Value::Expand(command)) = value else { continue };
                    if is_dead_command(&command, gone) {
                        add(key.into(), Some(name));
                    }
                }
            }
            Rule::FilesOfGone => {
                for (name, _) in reg.values(key) {
                    if gone(&name) {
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
            // Some antivirus programs say yes and keep the entry
            let stays = || match &f.value {
                Some(name) => reg.value(&f.key, name).is_some(),
                None => reg.key_exists(&f.key),
            };
            match removed {
                Ok(()) if stays() => ctx.log(&format!("registry: {} is still there after the removal", f.key)),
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
    let xml = sys::decode_text(&fs::read(file)?);
    let Some(name) = host::between(&xml, "URI").map(host::unescaped).filter(|n| !n.is_empty()) else {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "no task name in the file"));
    };
    sys::run_hidden("schtasks.exe", &["/Create", "/TN", &name, "/XML", &file.to_string_lossy(), "/F"])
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

    const RUN32: &str = r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const STORE: &str =
        r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store";
    const SHARED: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs";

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
        r.set(RUN32, "Gone32", &text(r"C:\Gone\old one.exe")).unwrap();
        r.set(STORE, r"C:\Gone\x.exe", &Value::Bytes(3, vec![1])).unwrap();
        r.set(STORE, r"C:\Here\y.exe", &Value::Bytes(3, vec![1])).unwrap();
        r.set(STORE, "SIGN.MEDIA=1C2F0 setup.exe", &Value::Bytes(3, vec![1])).unwrap();
        r.set(SHARED, r"C:\Gone\lib.dll", &Value::Number(1)).unwrap();
        r.set(SHARED, r"C:\Here\lib.dll", &Value::Number(2)).unwrap();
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
            (r"C:\Users\ivan.company\app.exe -t", r"C:\Users\ivan.company\app.exe"),
            (r"C:\tools.exe.old\x.bat", r"C:\tools.exe.old\x.bat"),
            (r"C:\a b\c.exe,-1", r"C:\a b\c.exe"),
            ("", ""),
        ] {
            assert_eq!(program_of(command), program, "{command}");
        }
    }

    #[test]
    fn a_command_is_dead_only_when_no_reading_of_it_finds_a_program() {
        // What exists on this made-up disk
        let there = [
            r"C:\Users\ivan.company\app.exe",
            r"C:\Program Files\Tool Box\tool.exe",
            r"C:\Мои файлы\start me.vbs",
            r"C:\Program Files\Player\skin.scr",
        ];
        let gone = |p: &str| p.get(1..3) == Some(r":\") && !there.contains(&p);
        for alive in [
            r"C:\Users\ivan.company\app.exe",
            r"C:\Users\ivan.company\app.exe --url=http://x?y",
            r"C:\Program Files\Tool Box\tool -min",
            r#""C:\Program Files\Tool Box\tool" -min"#,
            r"C:\Мои файлы\start me.vbs",
            r"C:\Program Files\Player\skin.scr /s",
            "rundll32.exe x.dll,Run",
            r"%NoSuchVariable%\x.exe",
            "",
            "   ",
        ] {
            assert!(!is_dead_command(alive, &gone), "{alive}");
        }
        for dead in [
            r"C:\Users\ivan.company\old.exe",
            r#""C:\Program Files\Gone App\gone.exe" /quiet"#,
            r"C:\Program Files\Gone App\gone.exe /url:http://x?y",
            r#"C:\Gone\gone.exe "C:\Users\ivan.company\app.exe""#,
            r"C:\gone.vbs",
        ] {
            assert!(is_dead_command(dead, &gone), "{dead}");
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
        assert_eq!(names("deadrun"), [(RUN.into(), Some("Gone".into())), (RUN32.into(), Some("Gone32".into()))]);
        assert_eq!(names("compat"), [(STORE.into(), Some(r"C:\Gone\x.exe".into()))]);
        assert_eq!(names("shared"), [(SHARED.into(), Some(r"C:\Gone\lib.dll".into()))]);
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
        assert_eq!(clean(&c, &found, "20261227_120000", &r), 2);
        assert!(r.value(RUN, "Gone").is_none() && r.value(RUN, "Here").is_some());
        let b = backups(&c);
        assert_eq!((b.len(), b[0].session.as_str(), b[0].files), (1, "20261227_120000", 2));
        assert_eq!(restore(&c, "20261227_120000", &r), 2);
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
