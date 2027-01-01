//! Quarantine: everything Sweep removes from the disk is moved here first and can be put back.
//!
//! Each cleaning is a session, a folder named by its time (`20261227_140509`). `manifest.txt` inside it has a line
//! `where it lies now|where it was` for every item; the format is the one Sweep 1.x uses.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};

use crate::keep::Keep;
use crate::uninstall::names::is_inside;
use crate::{Ctx, Job, fsx, work};

const STAMP: &str = "%Y%m%d_%H%M%S";

/// How long copies are kept before Sweep empties them by itself.
pub const KEEP: Duration = Duration::from_secs(30 * 86400);

/// What one cleaning step did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Moved {
    pub bytes: u64,
    pub items: usize,
    /// Left where they were: open in a program or protected.
    pub skipped: usize,
    /// Left where they were: the drive with the quarantine has no room for files of another drive.
    pub no_room: usize,
}

impl std::ops::AddAssign for Moved {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.items += other.items;
        self.skipped += other.skipped;
        self.no_room += other.no_room;
    }
}

/// The name of a new session. Two cleanings within one second still get different names.
pub fn new_session(ctx: &Ctx) -> String {
    let mut time = Local::now();
    loop {
        let name = time.format(STAMP).to_string();
        if !ctx.dirs.quarantine.join(&name).exists() && backups(ctx, Some(&name)).is_empty() {
            return name;
        }
        time += chrono::Duration::seconds(1);
    }
}

pub fn session_time(name: &str) -> Option<DateTime<Local>> {
    let time = NaiveDateTime::parse_from_str(name, STAMP).ok()?;
    Local.from_local_datetime(&time).earliest()
}

/// The last look before something is moved or deleted, whoever has chosen it and why: the places where Windows, programs
/// and the user keep everything never go, no folder goes from among the user's own files, and no document goes at all.
pub(crate) fn must_stay(ctx: &Ctx, keep: &Keep, item: &Path) -> Option<&'static str> {
    if keep.has(item) {
        return Some("on the list of what is never touched");
    }
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let (env, path) = (&ctx.env, text(item));
    let holds = |place: &Path| !place.as_os_str().is_empty() && is_inside(&text(place), &path);
    let users = env.user.parent().unwrap_or(&env.user);
    let places = env.program_places().into_iter().chain([users.into(), env.windows.clone(), env.temp.clone()]);
    if item.file_name().is_none()
        || item.parent().is_none_or(|p| p == users)
        || places.chain([ctx.dirs.root.clone()]).any(|p| holds(&p))
    {
        return Some("a place where everything lies");
    }
    if env.personal.iter().any(|p| holds(p)) {
        return Some("a folder of the user");
    }
    // Some have made the home folder itself their desktop: then everything would lie on it
    let own = |p: &&PathBuf| !p.as_os_str().is_empty() && !is_inside(&text(&env.user), &text(p));
    if item.is_dir() && env.personal.iter().filter(own).any(|p| is_inside(&path, &text(p))) {
        return Some("a folder among the user's files");
    }
    (!item.is_dir() && work::inside(item) == work::Inside::Documents).then_some("a document")
}

/// Move the items into `session`, into its folder `bucket`.
pub fn stash(ctx: &Ctx, session: &str, bucket: &str, items: &[PathBuf], job: &Job) -> io::Result<Moved> {
    let mut done = Moved::default();
    if items.is_empty() {
        return Ok(done);
    }
    let home = ctx.dirs.quarantine.join(session);
    let folder = home.join(bucket);
    fs::create_dir_all(&folder)?;
    let first = fs::read_dir(&folder)?.count();
    let keep = Keep::load(ctx);
    for (n, item) in items.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        job.step(bucket, n as u64, items.len() as u64);
        if fs::symlink_metadata(item).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            continue; // somebody has cleaned it meanwhile
        }
        if let Some(why) = must_stay(ctx, &keep, item) {
            ctx.log(&format!("quarantine: {} stays, it is {why}", item.display()));
            done.skipped += 1;
            continue;
        }
        let bytes = fsx::size(item);
        let name = item.file_name().unwrap_or_default().to_string_lossy();
        let target = folder.join(format!("{:05}_{name}", first + n + 1));
        // The line goes first: if the PC loses power right after the move, the file is still known.
        // A line whose file never moved is harmless, restoring skips it.
        note(&home, &target, item)?;
        match fsx::move_item(item, &target) {
            Ok(()) => {
                done.bytes += bytes;
                done.items += 1;
            }
            Err(e) if e.kind() == io::ErrorKind::StorageFull => done.no_room += 1,
            Err(_) => done.skipped += 1,
        }
    }
    job.step(bucket, items.len() as u64, items.len() as u64);
    Ok(done)
}

/// Copy a folder or a file that cannot be moved now because it is open. Fails, and leaves nothing behind, when not
/// everything can be read.
pub fn stash_copy(ctx: &Ctx, session: &str, bucket: &str, item: &Path) -> io::Result<()> {
    if let Some(why) = must_stay(ctx, &Keep::load(ctx), item) {
        return Err(io::Error::other(why));
    }
    let home = ctx.dirs.quarantine.join(session);
    let folder = home.join(bucket);
    fs::create_dir_all(&folder)?;
    let name = item.file_name().unwrap_or_default().to_string_lossy();
    let target = folder.join(format!("{:05}_{name}", fs::read_dir(&folder)?.count() + 1));
    fsx::copy(item, &target)?;
    note(&home, &target, item)
}

/// Moves to another disk that were cut short in sessions begun before `limit`, seconds since 1970. Nobody works on those any
/// more. Returns how many things have their place back.
pub fn finish_moves(ctx: &Ctx, limit: i64) -> usize {
    let mut done = 0;
    let entries = fs::read_dir(&ctx.dirs.quarantine).into_iter().flatten().flatten();
    for home in entries.map(|e| e.path()) {
        let time = session_time(&home.file_name().unwrap_or_default().to_string_lossy());
        if time.is_none_or(|t| t.timestamp() >= limit) {
            continue;
        }
        let text = fs::read_to_string(home.join("manifest.txt")).unwrap_or_default();
        for (copy, original) in text.lines().filter_map(|l| l.split_once('|')) {
            let (copy, original) = (Path::new(copy), Path::new(original));
            if !copy.starts_with(&home) || !original.is_absolute() {
                continue;
            }
            match fsx::finish_move(original, copy, free_name) {
                Ok(false) => {}
                Ok(true) => {
                    done += 1;
                    ctx.log(&format!(
                        "quarantine: the move of {} was cut short, now it is settled",
                        original.display()
                    ));
                }
                Err(e) => ctx.log(&format!("quarantine: the move of {} was cut short: {e}", original.display())),
            }
        }
    }
    done
}

/// Remember in the session's manifest that `copy` came from `original`.
pub fn note(session_dir: &Path, copy: &Path, original: &Path) -> io::Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(session_dir.join("manifest.txt"))?;
    f.write_all(format!("{}|{}\n", copy.display(), original.display()).as_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Session {
    pub name: String,
    pub path: PathBuf,
    /// Seconds since 1970.
    pub time: i64,
    pub bytes: u64,
    pub items: usize,
    /// Where some of its files came from, `Desktop\\Foo.lnk`; what removed programs left goes first, it says the most.
    pub what: Vec<String>,
}

/// How many names a session tells.
const TELLS: usize = 6;

/// One thing in quarantine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub copy: PathBuf,
    pub original: PathBuf,
}

/// What lies in a session, traces of programs first. The manifest also knows what was open and never moved: that is
/// left out.
fn contents(home: &Path) -> Vec<Stored> {
    let entries = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    // One look into every folder instead of a question about each of ten thousand files
    let here: HashSet<PathBuf> = entries(home).flat_map(|bucket| entries(&bucket).collect::<Vec<_>>()).collect();
    let text = fs::read_to_string(home.join("manifest.txt")).unwrap_or_default();
    let mut seen = HashSet::new();
    let lines = text.lines().filter(|l| seen.insert(*l)).filter_map(|l| l.split_once('|'));
    let mut out: Vec<Stored> = lines
        .map(|(copy, original)| Stored { copy: copy.into(), original: original.into() })
        .filter(|s| here.contains(&s.copy) || s.copy.starts_with(home) && fs::symlink_metadata(&s.copy).is_ok())
        .collect();
    out.sort_by_key(|s| !s.copy.to_string_lossy().contains("uninstall_"));
    out
}

/// What lies in a session, for the page that shows it.
pub fn files(ctx: &Ctx, session: &str) -> Vec<Stored> {
    own_session(ctx, session).map(|home| contents(&home)).unwrap_or_default()
}

/// The last two parts of a path say what it is and where it was.
fn end(path: &Path) -> String {
    let path = path.to_string_lossy();
    let parts: Vec<&str> = path.split(['\\', '/']).collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

/// Newest first.
pub fn sessions(ctx: &Ctx) -> Vec<Session> {
    let Ok(entries) = fs::read_dir(&ctx.dirs.quarantine) else { return Vec::new() };
    let mut out: Vec<Session> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let changed = || e.metadata().and_then(|m| m.modified()).map(DateTime::<Local>::from).ok();
            let time = session_time(&name).or_else(changed).map_or(0, |t| t.timestamp());
            let stored = contents(&e.path());
            let what = stored.iter().take(TELLS).map(|s| end(&s.original)).collect();
            Session { bytes: fsx::size(&e.path()), path: e.path(), name, time, items: stored.len(), what }
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Restored {
    pub items: usize,
    /// Could not go back and stay in quarantine: nothing is lost.
    pub kept: Vec<PathBuf>,
}

/// Put everything from a session back where it was.
pub fn restore(ctx: &Ctx, session: &str) -> io::Result<Restored> {
    restore_those(ctx, session, &|_| true)
}

/// Put some things from a session back, by the place where they lie now. The rest stays in quarantine.
pub fn restore_some(ctx: &Ctx, session: &str, copies: &[PathBuf]) -> io::Result<Restored> {
    restore_those(ctx, session, &|copy| copies.iter().any(|c| c == copy))
}

fn restore_those(ctx: &Ctx, session: &str, wanted: &dyn Fn(&Path) -> bool) -> io::Result<Restored> {
    let home = own_session(ctx, session)?;
    let manifest = home.join("manifest.txt");
    let text = fs::read_to_string(&manifest)?;
    let mut out = Restored::default();
    let mut left = String::new();
    let mut seen = HashSet::new();
    for line in text.lines().filter(|l| seen.insert(*l)) {
        let Some((copy, original)) = line.split_once('|') else { continue };
        let (copy, original) = (Path::new(copy), Path::new(original));
        if fs::symlink_metadata(copy).is_err() {
            continue; // never moved, or already back
        }
        if !wanted(copy) {
            left.push_str(line);
            left.push('\n');
            continue;
        }
        if let Err(e) = put_back(&home, copy, original) {
            ctx.log(&format!("restore {}: {e}, kept in quarantine", original.display()));
            out.kept.push(original.to_path_buf());
            left.push_str(line);
            left.push('\n');
        } else {
            out.items += 1;
        }
    }
    if left.is_empty() {
        if let Err(e) = fsx::remove(&home) {
            ctx.log(&format!("restore {session}: the empty session stays: {e}"));
        }
    } else {
        fsx::write_whole(&manifest, &left)?;
    }
    ctx.log(&format!("restore {session}: {} put back, {} kept", out.items, out.kept.len()));
    Ok(out)
}

fn put_back(home: &Path, copy: &Path, original: &Path) -> io::Result<()> {
    let plain = |p: &Path| p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir));
    if !plain(copy) || !copy.starts_with(home) || !plain(original) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the manifest line is not Sweep's"));
    }
    if original.exists() && crate::sys::keep_after_restart(&crate::sys::registry(), original)? {
        // It was open and only waited for a restart to be deleted. Now it stays, and the copy is not needed
        return fsx::remove(copy);
    }
    if fs::symlink_metadata(copy)?.is_dir() && original.exists() {
        // moved onto an existing folder, the copy would land inside it
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "the folder exists again"));
    }
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent)?;
    }
    // Browsers and Windows make their own files anew at once, and coming back means replacing those. Any other file that
    // has appeared in the same place is newer: the old one goes next to it
    let bucket = copy.strip_prefix(home).ok().and_then(|p| p.iter().next()).unwrap_or_default().to_string_lossy();
    let replaces = ["history", "cookies", "cache", "thumbs", "wu"].contains(&&*bucket) || bucket.ends_with("_thumbs");
    if original.is_file() && !replaces {
        return fsx::move_item(copy, &free_name(original));
    }
    fsx::move_item(copy, original)?;
    if original.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) {
        // a journal written for the newer database would damage the one that just came back
        for suffix in ["-wal", "-shm"] {
            let mut name = original.as_os_str().to_os_string();
            name.push(suffix);
            fsx::remove(Path::new(&name))?;
        }
    }
    Ok(())
}

/// `Notes.txt` as `Notes (Sweep).txt`, or with a number when that is taken as well.
fn free_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let name = |n: usize| match n {
        1 => path.with_file_name(format!("{stem} (Sweep){end}")),
        _ => path.with_file_name(format!("{stem} (Sweep {n}){end}")),
    };
    (1..).map(name).find(|p| fs::symlink_metadata(p).is_err()).unwrap_or_else(|| name(1))
}

/// The folder of a session, only if it really is one of ours: a single name directly in the quarantine.
fn own_session(ctx: &Ctx, session: &str) -> io::Result<PathBuf> {
    let mut parts = Path::new(session).components();
    let single = matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None));
    let home = ctx.dirs.quarantine.join(session);
    if single && fs::symlink_metadata(&home).is_ok_and(|m| m.is_dir()) {
        Ok(home)
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, format!("no session {session} in quarantine")))
    }
}

/// Registry, scheduled task and service backups: all of them, or those made in one session.
pub fn backups(ctx: &Ctx, session: Option<&str>) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(&ctx.dirs.reg_backup) else { return Vec::new() };
    let start = session.map(|s| format!("{s}_"));
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            (name.ends_with(".reg") || (name.contains("_task_") && name.ends_with(".xml")))
                && start.as_ref().is_none_or(|s| name.starts_with(s))
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// Delete the files of one session for good, so their space becomes free now. The registry backups made with them stay:
/// they take no room, and registry changes can still be undone. Returns the bytes freed.
pub fn free_now(ctx: &Ctx, session: &str) -> io::Result<u64> {
    let home = own_session(ctx, session)?;
    let bytes = fsx::size(&home);
    fsx::remove(&home)?;
    ctx.log(&format!("quarantine {session}: {bytes} bytes deleted for good"));
    Ok(bytes)
}

/// Delete one session for good, together with the backups made in it. Returns how many things went.
pub fn delete(ctx: &Ctx, session: &str) -> usize {
    let mut n = 0;
    if let Ok(home) = own_session(ctx, session) {
        match fsx::remove(&home) {
            Ok(()) => n += 1,
            Err(e) => ctx.log(&format!("delete {}: {e}", home.display())),
        }
    }
    n += delete_backups(ctx, session);
    ctx.log(&format!("quarantine {session}: deleted for good with its backups, {n} in all"));
    n
}

/// Delete the registry, task and service backups made in one session.
pub fn delete_backups(ctx: &Ctx, session: &str) -> usize {
    if session_time(session).is_none() {
        return 0;
    }
    backups(ctx, Some(session)).iter().filter(|f| delete_file(ctx, f)).count()
}

fn delete_file(ctx: &Ctx, file: &Path) -> bool {
    match fsx::remove(file) {
        Ok(()) => true,
        Err(e) => {
            ctx.log(&format!("delete {}: {e}", file.display()));
            false
        }
    }
}

/// Delete quarantine and backups for good: everything, or only what is older than `max_age`.
/// Returns the bytes freed.
pub fn purge(ctx: &Ctx, max_age: Option<Duration>) -> u64 {
    let limit = max_age.and_then(|age| SystemTime::now().checked_sub(age));
    if max_age.is_some() && limit.is_none() {
        return 0;
    }
    let limit = limit.map(|t| DateTime::<Local>::from(t).timestamp());
    let mut freed = 0;
    for s in sessions(ctx) {
        if limit.is_none_or(|limit| s.time < limit) && delete_file(ctx, &s.path) {
            freed += s.bytes;
        }
    }
    for f in backups(ctx, None) {
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        let changed = || fs::metadata(&f).and_then(|m| m.modified()).map(DateTime::<Local>::from).ok();
        let time = name.get(..15).and_then(session_time).or_else(changed).map_or(i64::MAX, |t| t.timestamp());
        if limit.is_none_or(|limit| time < limit) {
            delete_file(ctx, &f);
        }
    }
    if freed > 0 {
        let what = if limit.is_some() { "what is older than its time" } else { "everything" };
        ctx.log(&format!("quarantine: {what} deleted for good, {freed} bytes"));
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;

    fn setup() -> (tempfile::TempDir, Ctx) {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        (t, c)
    }

    fn put(path: &Path, text: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn space_now() {
        let (t, c) = setup();
        let s = new_session(&c);
        let file = put(&t.path().join("x/a.tmp"), "12345");
        stash(&c, &s, "temp", &[file], &Job::silent()).unwrap();
        put(&c.dirs.reg_backup.join(format!("{s}_HKCU_x.reg")), "x");
        assert!(free_now(&c, &s).unwrap() >= 5);
        assert!(sessions(&c).is_empty() && free_now(&c, &s).is_err() && free_now(&c, "..").is_err());
        assert_eq!(backups(&c, Some(&s)).len(), 1, "registry changes can still be undone");
    }

    #[test]
    fn a_move_cut_short_is_settled() {
        let (t, c) = setup();
        let s = new_session(&c);
        let home = c.dirs.quarantine.join(&s);
        let at = |name: &str| t.path().join("x").join(name);
        // One was still being copied, the next one only waited to be deleted, and the last one was made anew meanwhile
        put(&at("half.sweep-moving/file"), "12345");
        put(&home.join("temp/1_half.part/file"), "12");
        put(&at("whole.sweep-moving"), "123");
        put(&home.join("temp/2_whole"), "123");
        put(&at("again.txt.sweep-moving"), "old");
        put(&at("again.txt"), "new");
        for (copy, original) in [("1_half", "half"), ("2_whole", "whole"), ("3_again.txt", "again.txt"), ("4_x", "x")] {
            note(&home, &home.join("temp").join(copy), &at(original)).unwrap();
        }
        let now = Local::now().timestamp();
        assert_eq!(finish_moves(&c, now - 60), 0, "somebody may be at work on a session of this minute");
        assert_eq!(finish_moves(&c, now + 60), 3);
        assert_eq!(fs::read_to_string(at("half").join("file")).unwrap(), "12345");
        assert!(!home.join("temp/1_half.part").exists() && !at("whole.sweep-moving").exists());
        assert!(!at("whole").exists() && home.join("temp/2_whole").exists());
        assert_eq!(fs::read_to_string(at("again.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(at("again (Sweep).txt")).unwrap(), "old");
        assert_eq!(finish_moves(&c, now + 60), 0);
    }

    #[test]
    fn there_and_back_again() {
        let (t, c) = setup();
        let a = put(&t.path().join("x/файл.tmp"), "12345");
        put(&t.path().join("x/dir/in"), "123");
        let dir = t.path().join("x/dir");
        let s = new_session(&c);
        let moved = stash(&c, &s, "temp", &[a.clone(), dir.clone()], &Job::silent()).unwrap();
        assert_eq!(moved, Moved { bytes: 8, items: 2, ..Moved::default() });
        let again = stash(&c, &s, "later", &[a.clone(), dir.clone()], &Job::silent()).unwrap();
        assert_eq!(again, Moved::default(), "what is gone already is neither moved nor in use");
        assert!(!a.exists() && !dir.exists());
        assert_eq!(sessions(&c)[0].name, s);
        assert_eq!(
            (sessions(&c)[0].items, sessions(&c)[0].what.as_slice()),
            (2, &[r"x\файл.tmp", r"x\dir"].map(String::from)[..])
        );
        let link = put(&t.path().join("Desktop/Foo.lnk"), "x");
        let other = new_session(&c);
        stash(&c, &other, "temp", &[put(&t.path().join("t/1.tmp"), "1")], &Job::silent()).unwrap();
        stash(&c, &other, "uninstall_Foo", &[link], &Job::silent()).unwrap();
        let told = sessions(&c).into_iter().find(|x| x.name == other).unwrap().what;
        assert_eq!(told, [r"Desktop\Foo.lnk", r"t\1.tmp"], "leftovers of programs say the most");
        delete(&c, &other);
        assert!(sessions(&c)[0].bytes >= 8);
        // the same folder of the same session is used again, nothing is overwritten
        let b = put(&t.path().join("x/файл.tmp"), "9");
        stash(&c, &s, "temp", std::slice::from_ref(&b), &Job::silent()).unwrap();
        assert_eq!(fs::read_dir(c.dirs.quarantine.join(&s).join("temp")).unwrap().count(), 3);
        let r = restore(&c, &s).unwrap();
        assert_eq!((r.items, r.kept.len()), (3, 0));
        assert_eq!(fs::read_to_string(&a).unwrap(), "12345");
        assert_eq!(fs::read_to_string(t.path().join("x/файл (Sweep).tmp")).unwrap(), "9", "nothing is overwritten");
        assert_eq!(fs::read_to_string(dir.join("in")).unwrap(), "123");
        assert!(sessions(&c).is_empty(), "an empty session disappears");
    }

    #[test]
    fn one_file_out_of_many() {
        let (t, c) = setup();
        let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| put(&t.path().join("x").join(n), n)).collect();
        let s = new_session(&c);
        stash(&c, &s, "temp", &files, &Job::silent()).unwrap();
        // The manifest also has a line for a file that was open and stayed
        let home = c.dirs.quarantine.join(&s);
        note(&home, &home.join("temp").join("00009_open"), &t.path().join("open")).unwrap();
        let stored = super::files(&c, &s);
        assert_eq!(stored.iter().map(|x| x.original.clone()).collect::<Vec<_>>(), files);
        assert_eq!(restore_some(&c, &s, &[stored[1].copy.clone()]).unwrap().items, 1);
        assert!(!files[0].exists() && files[1].exists() && !files[2].exists());
        assert_eq!((sessions(&c)[0].items, super::files(&c, &s).len()), (2, 2));
        assert_eq!(restore(&c, &s).unwrap().items, 2);
        assert!(files.iter().all(|f| f.exists()) && sessions(&c).is_empty());
    }

    #[test]
    fn what_the_user_keeps_stays() {
        let (t, c) = setup();
        let (kept, other) = (put(&t.path().join("x/kept/a.tmp"), "1"), put(&t.path().join("x/b.tmp"), "2"));
        let keep = vec![t.path().join("x").join("kept").to_string_lossy().into_owned()];
        crate::settings::save(&c, &crate::settings::Settings { keep, ..Default::default() });
        let s = new_session(&c);
        let moved = stash(&c, &s, "temp", &[kept.clone(), other.clone(), t.path().join("x")], &Job::silent()).unwrap();
        assert_eq!((moved.items, moved.skipped), (1, 2));
        assert!(kept.exists() && !other.exists());
    }

    #[test]
    fn a_folder_that_exists_again_is_kept_in_quarantine() {
        let (t, c) = setup();
        put(&t.path().join("x/dir/old"), "old");
        let dir = t.path().join("x/dir");
        let s = new_session(&c);
        stash(&c, &s, "temp", std::slice::from_ref(&dir), &Job::silent()).unwrap();
        put(&dir.join("new"), "new");
        let r = restore(&c, &s).unwrap();
        assert_eq!((r.items, r.kept.as_slice()), (0, std::slice::from_ref(&dir)));
        assert!(!dir.join("old").exists() && dir.join("new").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(restore(&c, &s).unwrap().items, 1, "and goes back once there is room");
        assert!(dir.join("old").exists());
    }

    #[test]
    fn a_foreign_manifest_cannot_move_anything() {
        let (t, c) = setup();
        let home = c.dirs.quarantine.join("20260101_000000");
        let outside = put(&t.path().join("secret"), "s");
        let inside = put(&home.join("a"), "evil");
        let lines = [
            format!("{}|{}", outside.display(), t.path().join("stolen").display()),
            format!("{}|{}", inside.display(), t.path().join("up/../../evil").display()),
            format!("{}|relative/evil", inside.display()),
        ];
        fs::write(home.join("manifest.txt"), lines.join("\n")).unwrap();
        let r = restore(&c, "20260101_000000").unwrap();
        assert_eq!((r.items, r.kept.len()), (0, 3));
        assert!(outside.exists() && inside.exists());
        for name in ["..", "../data", "", "20260101_000000/..", "/"] {
            assert!(restore(&c, name).is_err(), "{name:?} is not a session");
        }
    }

    #[test]
    fn a_stale_journal_does_not_meet_the_restored_database() {
        let (t, c) = setup();
        let db = put(&t.path().join("p/places.sqlite"), "old");
        let s = new_session(&c);
        stash(&c, &s, "history", std::slice::from_ref(&db), &Job::silent()).unwrap();
        put(&db, "new");
        let wal = put(&t.path().join("p/places.sqlite-wal"), "for the new one");
        assert_eq!(restore(&c, &s).unwrap().items, 1);
        assert_eq!(fs::read_to_string(&db).unwrap(), "old");
        assert!(!wal.exists());
    }

    #[test]
    fn old_sessions_go_and_fresh_ones_stay() {
        let (_t, c) = setup();
        let fresh = new_session(&c);
        for s in ["20200101_120000", fresh.as_str()] {
            put(&c.dirs.quarantine.join(s).join("temp/00001_a"), "12345");
            put(&c.dirs.reg_backup.join(format!("{s}_HKCU_Run.reg")), "x");
            put(&c.dirs.reg_backup.join(format!("{s}_task_Updater.xml")), "x");
        }
        assert_eq!(backups(&c, None).len(), 4);
        assert_eq!(purge(&c, Some(Duration::from_secs(30 * 86400))), 5);
        assert_eq!(sessions(&c).len(), 1);
        assert_eq!(backups(&c, None).len(), 2);
        assert_eq!(delete(&c, "nothing like that"), 0);
        assert_eq!(delete(&c, &fresh), 3);
        assert!(sessions(&c).is_empty() && backups(&c, None).is_empty());
        assert_ne!(new_session(&c), "");
    }

    #[test]
    fn stopping_keeps_what_is_done_and_leaves_the_rest() {
        let (t, c) = setup();
        let files: Vec<PathBuf> = (0..5).map(|n| put(&t.path().join(format!("x/{n}")), "1")).collect();
        let job = std::sync::Arc::new(Job::silent());
        job.cancel();
        let s = new_session(&c);
        assert_eq!(stash(&c, &s, "temp", &files, &job).unwrap().items, 0);
        assert!(files.iter().all(|f| f.exists()));
    }
}
