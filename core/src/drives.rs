//! Junk scattered over a whole drive: leftovers of downloads, old logs, thumbnails, old Windows installations. Projects and
//! the folders of programs and games are not entered, wherever they are.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::games::{self, Homes};
use crate::keep::Keep;
use crate::quarantine::{self, Moved};
use crate::{Ctx, Job, Text, fsx, sys, work};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bin,
    Tmp,
    Logs,
    Thumbs,
    #[serde(rename = "oldwin")]
    OldWindows,
}

pub struct Row {
    pub kind: Kind,
    pub id: &'static str,
    pub name: Text,
    pub hint: Text,
}

pub const ROWS: [Row; 5] = [
    Row {
        kind: Kind::Bin,
        id: "bin",
        name: Text::new("Корзина на этом диске", "Recycle Bin on this drive"),
        hint: Text::new("Удалённые файлы, которые ещё занимают место", "Deleted files that still take up space"),
    },
    Row {
        kind: Kind::Tmp,
        id: "tmp",
        name: Text::new("Временные и недокачанные файлы", "Temporary and unfinished downloads"),
        hint: Text::new(
            "*.tmp, *.temp и ~$-файлы Office старше суток, недокачанные *.crdownload и *.part старше недели. В папки программ и игр Sweep не заходит",
            "*.tmp, *.temp and Office ~$ files older than a day, unfinished *.crdownload and *.part older than a week. Folders of programs and games are not entered",
        ),
    },
    Row {
        kind: Kind::Logs,
        id: "logs",
        name: Text::new("Старые журналы и дампы", "Old logs and dumps"),
        hint: Text::new(
            "*.log старше 30 дней, кроме лежащих среди ваших документов и в папках программ и игр, дампы сбоев *.dmp, обрывки файлов в found.000",
            "*.log older than 30 days, except among your documents and in folders of programs and games, crash dumps *.dmp, pieces of files in found.000",
        ),
    },
    Row {
        kind: Kind::Thumbs,
        id: "thumbs",
        name: Text::new("Служебные файлы эскизов", "Thumbnail leftovers"),
        hint: Text::new("Thumbs.db, ehthumbs.db, .DS_Store", "Thumbs.db, ehthumbs.db, .DS_Store"),
    },
    Row {
        kind: Kind::OldWindows,
        id: "oldwin",
        name: Text::new("Старые установки Windows", "Old Windows installations"),
        hint: Text::new(
            "Windows.old и $WINDOWS.~BT после обновления системы. Внутри могут быть ваши прежние документы",
            "Windows.old and $WINDOWS.~BT left after a system upgrade. Your earlier documents may be inside",
        ),
    },
];

const TMP: [&str; 3] = ["tmp", "temp", "bak~"];
/// Downloads that can still be resumed for a while.
const UNFINISHED: [&str; 4] = ["crdownload", "part", "partial", "download"];
const OFFICE: [&str; 6] = ["docx", "xlsx", "pptx", "doc", "xls", "ppt"];
const THUMBS: [&str; 4] = ["thumbs.db", "ehthumbs.db", "ehthumbs_vista.db", ".ds_store"];
const OLD_WINDOWS: [&str; 3] = ["windows.old", "$windows.~bt", "$windows.~ws"];
/// Not entered in the root of a drive.
const ROOT_SKIP: [&str; 9] = [
    "$recycle.bin",
    "system volume information",
    "windows",
    "windows.old",
    "$windows.~bt",
    "$windows.~ws",
    "program files",
    "program files (x86)",
    "programdata",
];
/// Not entered anywhere. Programs keep live data in AppData and in databases: a LevelDB ".log" is a journal, not a log.
const NEVER: [&str; 10] = [
    "appdata",
    "leveldb",
    "indexeddb",
    "local storage",
    "session storage",
    "databases",
    ".git",
    "node_modules",
    "$sysreset",
    "recovery",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Pile {
    pub bytes: u64,
    pub items: u64,
    /// What goes to quarantine. Empty for the Recycle Bin, which Windows empties itself.
    pub paths: Vec<PathBuf>,
}

impl Pile {
    fn add(&mut self, path: &Path, bytes: u64) {
        self.bytes += bytes;
        self.items += 1;
        self.paths.push(path.to_path_buf());
    }
}

/// Junk on one drive, a pile for every row of [`ROWS`], in the same order.
#[derive(Clone, Debug, Default, Serialize)]
pub struct DriveJunk {
    pub bin: Pile,
    pub tmp: Pile,
    pub logs: Pile,
    pub thumbs: Pile,
    #[serde(rename = "oldwin")]
    pub old_windows: Pile,
}

impl DriveJunk {
    pub fn pile(&self, kind: Kind) -> &Pile {
        match kind {
            Kind::Bin => &self.bin,
            Kind::Tmp => &self.tmp,
            Kind::Logs => &self.logs,
            Kind::Thumbs => &self.thumbs,
            Kind::OldWindows => &self.old_windows,
        }
    }

    /// The user wants something never touched: it leaves the piles without another look at the drive.
    pub fn leave_out(&mut self, keep: &Keep) {
        for pile in [&mut self.tmp, &mut self.logs, &mut self.thumbs, &mut self.old_windows] {
            let (out, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pile.paths).into_iter().partition(|p| keep.has(p));
            pile.paths = rest;
            pile.items = pile.items.saturating_sub(out.len() as u64);
            pile.bytes = pile.bytes.saturating_sub(out.iter().map(|p| fsx::size(p)).sum());
        }
    }

    pub fn bytes(&self) -> u64 {
        ROWS.iter().map(|r| self.pile(r.kind).bytes).sum()
    }
}

/// Look through a drive. Changes nothing. A cancelled scan returns what it has found so far.
pub fn scan(ctx: &Ctx, letter: char, job: &Job) -> DriveJunk {
    let homes = Homes::read(&ctx.env, &sys::registry());
    let mut out = scan_folder(Path::new(&format!("{letter}:\\")), &Keep::load(ctx), &homes, job);
    let bin = sys::recycle_bin(Some(letter));
    out.bin = Pile { bytes: bin.bytes, items: bin.items, paths: Vec::new() };
    out
}

pub(crate) fn scan_folder(root: &Path, keep: &Keep, homes: &Homes, job: &Job) -> DriveJunk {
    let mut out = DriveJunk::default();
    let ago = |days: u64| SystemTime::now().checked_sub(Duration::from_secs(days * 86400));
    // A .tmp touched today may still be written
    let (day, week, month) = (ago(1), ago(7), ago(30));
    let older = |md: &Metadata, limit: Option<SystemTime>| limit.is_some_and(|l| md.modified().is_ok_and(|t| t < l));
    let mut folders = 0;
    // Judges one file or folder; `personal` is where it lies. Returns whether to go into it
    let mut judge = |path: &Path, md: &Metadata, personal: bool| {
        if job.cancelled() || md.is_symlink() || keep.covers(path) {
            return false;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if md.is_dir() {
            folders += 1;
            if folders % 500 == 0 {
                job.step("folders", folders, 0);
            }
            if path.parent() == Some(root) {
                if OLD_WINDOWS.contains(&name.as_str()) && !keep.has(path) {
                    out.old_windows.add(path, fsx::size(path));
                }
                if ROOT_SKIP.contains(&name.as_str()) {
                    return false;
                }
            }
            if name.strip_prefix("found.").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                if !keep.has(path) {
                    out.logs.add(path, fsx::size(path));
                }
                return false;
            }
            return !NEVER.contains(&name.as_str()) && !games::is_library(&name) && !homes.has(path);
        }
        if lives_in_the_cloud(md) {
            return false;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        let is = |list: &[&str]| list.contains(&ext);
        // Among the user's documents only what Office surely leaves there: other programs may call their files anything
        let office = name.starts_with("~$") && is(&OFFICE) || name.starts_with("~wrl") && is(&TMP);
        if THUMBS.contains(&name.as_str()) {
            out.thumbs.add(path, md.len());
        } else if (office || is(&TMP) && !personal) && older(md, day) || is(&UNFINISHED) && !personal && older(md, week)
        {
            out.tmp.add(path, md.len());
        } else if is_crash_dump(path, ext) || is_piece(&name) || (ext == "log" && !personal && older(md, month)) {
            out.logs.add(path, md.len());
        }
        false
    };
    fsx::walk_folders(root, &mut |folder, inside| {
        let below = folder.strip_prefix(root).unwrap_or(folder);
        // Whatever a project holds is somebody's work, down to its logs, and the folder of a program or a game is its own
        // business. A program that was downloaded makes no program of all the downloads
        let is_place = folder == root || work::is_place(below);
        let marks = |path: &Path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            work::marks_project(&name) || games::marks_program(&name)
        };
        if !is_place && inside.iter().any(|(path, _)| marks(path)) {
            return Vec::new();
        }
        let personal = work::is_personal(below);
        inside.into_iter().filter(|(path, md)| judge(path, md, personal)).map(|(path, _)| path).collect()
    });
    out
}

/// Databases are exported to `.dmp` files too, so the first letters inside decide.
fn is_crash_dump(path: &Path, ext: &str) -> bool {
    match ext {
        "mdmp" | "hdmp" => true,
        "dmp" => {
            let mut head = [0; 4];
            let read = std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
            read.is_ok() && matches!(&head, b"MDMP" | b"PAGE")
        }
        _ => false,
    }
}

/// `FILE0000.CHK`, what a disk check has put together. Other programs keep their work in files with this ending.
fn is_piece(name: &str) -> bool {
    let number = name.strip_prefix("file").and_then(|n| n.strip_suffix(".chk"));
    number.is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A OneDrive file that is not on this disk: moving it would download it first and delete it in the cloud.
fn lives_in_the_cloud(md: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = md;
        false
    }
}

/// Clean one pile of a drive that was scanned before.
pub fn clean(ctx: &Ctx, letter: char, row: &Row, pile: &Pile, session: &str, job: &Job) -> std::io::Result<Moved> {
    if row.kind == Kind::Bin {
        sys::empty_recycle_bin(Some(letter))?;
        return Ok(Moved { bytes: pile.bytes, items: pile.items as usize, ..Moved::default() });
    }
    quarantine::stash(ctx, session, &format!("{letter}_{}", row.id), &pile.paths, job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(path: PathBuf, days: u64) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "12345").unwrap();
        let time = SystemTime::now() - Duration::from_secs(days * 86400);
        fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        path
    }

    #[test]
    fn stale_leftovers_yes_todays_downloads_and_databases_no() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let tmp = put(r.join("Downloads/old.TMP"), 60);
        let office = put(r.join("Docs/~$report.docx"), 2);
        let log = put(r.join("Stuff/old.log"), 60);
        let dump = put(r.join("Stuff/crash.dmp"), 0);
        fs::write(&dump, "MDMP5").unwrap();
        let piece = put(r.join("FILE0003.CHK"), 0);
        let film = put(r.join("Downloads/old film.part"), 9);
        let thumbs = put(r.join("Photos/Thumbs.db"), 0);
        // The editor keeps its settings in the home folder, and a stray file makes no project of all the downloads
        put(r.join("Users/a/.vscode/argv.json"), 0);
        put(r.join("Users/a/Downloads/package.json"), 0);
        let home = put(r.join("Users/a/Downloads/x.tmp"), 60);
        put(r.join("found.000/FILE0000.CHK"), 0);
        put(r.join("Windows.old/Users/x.log"), 90);
        for keep in [
            "Downloads/film.mkv.part",
            "Stuff/new.log",
            "Docs/report.docx",
            "App/leveldb/000003.log",
            "Users/a/AppData/Local/x.tmp",
            "Windows/Temp/x.tmp",
            "Program Files/App/x.tmp",
            "Work/database export.dmp",
            "Work/calculation.chk",
            "Work/site/package.json",
            "Work/site/build/old.log",
            "Work/site/old.tmp",
            "Users/a/Downloads/engine/.git/x.tmp",
            "Users/a/Downloads/engine/x.tmp",
            "Users/a/Documents/Physics/experiment.log",
            "Users/a/Documents/Physics/raw data.tmp",
            "Users/a/Desktop/wing.part",
            "Kept/old.tmp",
            "Kept/deeper/old.log",
        ] {
            let days = if keep.ends_with(".part") {
                3
            } else if keep.ends_with("new.log") {
                0
            } else {
                60
            };
            put(r.join(keep), days);
        }
        let got =
            scan_folder(r, &Keep::of(&[r.join("Kept").to_string_lossy().into_owned()]), &Homes::none(), &Job::silent());
        let mut names = got.tmp.paths.clone();
        names.sort();
        assert_eq!(names, [office, film, tmp, home]);
        let mut names = got.logs.paths.clone();
        names.sort();
        assert_eq!(names, [piece, dump, log, r.join("found.000")]);
        assert_eq!(got.thumbs.paths, [thumbs]);
        assert_eq!(got.old_windows.paths, [r.join("Windows.old")]);
        assert_eq!(got.bytes(), 10 * 5);
    }

    /// A game goes on needing what looks like junk in its folder, and programs start to fail without it.
    #[test]
    fn games_and_programs_are_not_entered_wherever_they_are() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        for file in [
            // World of Warcraft the way Battle.net installs it, where the user wanted it
            "World of Warcraft/.build.info",
            "World of Warcraft/World of Warcraft Launcher.exe",
            "World of Warcraft/Data/data/data.000.tmp",
            "World of Warcraft/Data/indices/old.tmp",
            "World of Warcraft/_retail_/Wow.exe",
            "World of Warcraft/_retail_/Cache/ADB/enUS/DBCache.tmp",
            "World of Warcraft/_retail_/Logs/Client.log",
            "World of Warcraft/_retail_/Errors/crash.mdmp",
            "World of Warcraft/_retail_/WTF/Account/A/SavedVariables/addon.tmp",
            "World of Warcraft/_retail_/Interface/AddOns/Thumbs.db",
            // Its files moved one by one by the user, and an old client without a launcher
            "Blizzard/_classic_/Logs/old.log",
            "Old client/Wow.exe",
            "Old client/Cache/WDB/itemcache.tmp",
            // Other launchers and games without any
            "SteamLibrary/steamapps/downloading/730/x.part",
            "SteamLibrary/steamapps/shadercache/730/x.tmp",
            "Epic Games/Fortnite/.egstore/x.tmp",
            "XboxGames/Forza/Content/old.log",
            "Shooter/Binaries/Win64/Shooter.exe",
            "Shooter/Shooter/Saved/Logs/old.log",
            "Server/server.jar",
            "Server/logs/old.log",
            "Users/a/Games/Quake/old.log",
            "Игры/Ведьмак/save.tmp",
            // Only Windows knows that this is a program
            "Emulator/states/one.tmp",
            "Tools/App/app.exe",
            "Tools/App/work/queue.tmp",
        ] {
            put(r.join(file), 90);
        }
        let homes = Homes::of(&[r.join("Emulator")]);
        // A downloaded program does not make one of all the downloads
        put(r.join("Users/a/Downloads/setup.exe"), 90);
        let junk = [put(r.join("Users/a/Downloads/film.part"), 90), put(r.join("Tools/old.tmp"), 90)];
        let got = scan_folder(r, &Keep::default(), &homes, &Job::silent());
        let mut names = got.tmp.paths.clone();
        names.sort();
        assert_eq!(names, [junk[1].clone(), junk[0].clone()]);
        assert_eq!((got.logs.paths, got.thumbs.paths), (vec![], vec![]));
    }

    #[test]
    fn what_is_kept_leaves_the_piles() {
        let t = tempfile::tempdir().unwrap();
        let kept = put(t.path().join("Kept/old.tmp"), 5);
        let other = put(t.path().join("Other/old.tmp"), 5);
        let mut got = scan_folder(t.path(), &Keep::default(), &Homes::none(), &Job::silent());
        assert_eq!((got.tmp.items, got.tmp.bytes), (2, 10));
        got.leave_out(&Keep::of(&[kept.parent().unwrap().to_string_lossy().into_owned()]));
        assert_eq!((got.tmp.items, got.tmp.bytes, got.tmp.paths), (1, 5, vec![other]));
    }

    #[test]
    fn a_deeper_folder_named_windows_is_an_ordinary_one() {
        let t = tempfile::tempdir().unwrap();
        let f = put(t.path().join("Backup/Windows/x.tmp"), 5);
        assert_eq!(scan_folder(t.path(), &Keep::default(), &Homes::none(), &Job::silent()).tmp.paths, [f]);
    }

    #[test]
    fn a_cancelled_scan_stops() {
        let t = tempfile::tempdir().unwrap();
        put(t.path().join("a/b/x.tmp"), 5);
        let job = Job::silent();
        job.cancel();
        assert_eq!(scan_folder(t.path(), &Keep::default(), &Homes::none(), &job).bytes(), 0);
    }
}
