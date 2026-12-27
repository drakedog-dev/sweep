//! Junk scattered over a whole drive: leftovers of downloads, old logs, thumbnails, old Windows installations.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::quarantine::{self, Moved};
use crate::{Ctx, Job, Text, fsx, sys};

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
            "*.tmp, *.temp, *.crdownload, *.part, ~$-файлы Office старше суток",
            "*.tmp, *.temp, *.crdownload, *.part, Office ~$ files older than a day",
        ),
    },
    Row {
        kind: Kind::Logs,
        id: "logs",
        name: Text::new("Старые журналы и дампы", "Old logs and dumps"),
        hint: Text::new(
            "*.log старше 30 дней, *.dmp, *.chk, папки found.000 после проверки диска",
            "*.log older than 30 days, *.dmp, *.chk, found.000 folders left by disk check",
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
            "Windows.old и $WINDOWS.~BT после обновления системы",
            "Windows.old and $WINDOWS.~BT left after a system upgrade",
        ),
    },
];

const TMP: [&str; 7] = ["tmp", "temp", "crdownload", "part", "partial", "download", "bak~"];
const DUMPS: [&str; 4] = ["dmp", "chk", "mdmp", "hdmp"];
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
const NEVER: [&str; 11] = [
    "appdata",
    "leveldb",
    "indexeddb",
    "local storage",
    "session storage",
    "databases",
    ".git",
    "node_modules",
    "steamapps",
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

    pub fn bytes(&self) -> u64 {
        ROWS.iter().map(|r| self.pile(r.kind).bytes).sum()
    }
}

/// Look through a drive. Changes nothing. A cancelled scan returns what it has found so far.
pub fn scan(letter: char, job: &Job) -> DriveJunk {
    let mut out = scan_folder(Path::new(&format!("{letter}:\\")), job);
    let bin = sys::recycle_bin(Some(letter));
    out.bin = Pile { bytes: bin.bytes, items: bin.items, paths: Vec::new() };
    out
}

fn scan_folder(root: &Path, job: &Job) -> DriveJunk {
    let mut out = DriveJunk::default();
    let ago = |days: u64| SystemTime::now().checked_sub(Duration::from_secs(days * 86400));
    // A .tmp or .part touched today may still be written or resumed
    let (day, month) = (ago(1), ago(30));
    let older = |md: &Metadata, limit: Option<SystemTime>| limit.is_some_and(|l| md.modified().is_ok_and(|t| t < l));
    let mut folders = 0;
    fsx::walk(root, &mut |path, md| {
        if job.cancelled() || md.is_symlink() {
            return false;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if md.is_dir() {
            folders += 1;
            if folders % 500 == 0 {
                job.step("folders", folders, 0);
            }
            if path.parent() == Some(root) {
                if OLD_WINDOWS.contains(&name.as_str()) {
                    out.old_windows.add(path, fsx::size(path));
                }
                if ROOT_SKIP.contains(&name.as_str()) {
                    return false;
                }
            }
            if name.strip_prefix("found.").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                out.logs.add(path, fsx::size(path));
                return false;
            }
            return !NEVER.contains(&name.as_str());
        }
        if lives_in_the_cloud(md) {
            return false;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        let is = |list: &[&str]| list.contains(&ext);
        if THUMBS.contains(&name.as_str()) {
            out.thumbs.add(path, md.len());
        } else if (is(&TMP) || (name.starts_with("~$") && is(&OFFICE))) && older(md, day) {
            out.tmp.add(path, md.len());
        } else if is(&DUMPS) || (ext == "log" && older(md, month)) {
            out.logs.add(path, md.len());
        }
        false
    });
    out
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
        return Ok(Moved { bytes: pile.bytes, items: pile.items as usize, skipped: 0 });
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
        let log = put(r.join("Games/old.log"), 60);
        let dump = put(r.join("Games/crash.dmp"), 0);
        let thumbs = put(r.join("Photos/Thumbs.db"), 0);
        put(r.join("found.000/FILE0000.CHK"), 0);
        put(r.join("Windows.old/Users/x.log"), 90);
        for keep in [
            "Downloads/film.mkv.part",
            "Games/new.log",
            "Docs/report.docx",
            "App/leveldb/000003.log",
            "Users/a/AppData/Local/x.tmp",
            "Windows/Temp/x.tmp",
            "Program Files/App/x.tmp",
        ] {
            let fresh = keep.ends_with(".part") || keep.ends_with("new.log");
            put(r.join(keep), if fresh { 0 } else { 60 });
        }
        let got = scan_folder(r, &Job::silent());
        let mut names = got.tmp.paths.clone();
        names.sort();
        assert_eq!(names, [office, tmp]);
        let mut names = got.logs.paths.clone();
        names.sort();
        assert_eq!(names, [dump, log, r.join("found.000")]);
        assert_eq!(got.thumbs.paths, [thumbs]);
        assert_eq!(got.old_windows.paths, [r.join("Windows.old")]);
        assert_eq!(got.bytes(), 7 * 5);
    }

    #[test]
    fn a_deeper_folder_named_windows_is_an_ordinary_one() {
        let t = tempfile::tempdir().unwrap();
        let f = put(t.path().join("Backup/Windows/x.tmp"), 5);
        assert_eq!(scan_folder(t.path(), &Job::silent()).tmp.paths, [f]);
    }

    #[test]
    fn a_cancelled_scan_stops() {
        let t = tempfile::tempdir().unwrap();
        put(t.path().join("a/b/x.tmp"), 5);
        let job = Job::silent();
        job.cancel();
        assert_eq!(scan_folder(t.path(), &job).bytes(), 0);
    }
}
