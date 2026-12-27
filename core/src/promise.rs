//! What Sweep promises above all: nothing of the user's goes. Everything Sweep can clean is cleaned here on a PC full of
//! things that must stay, in every place where rules look, and then each of them is still there, byte for byte.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::job::Job;
use crate::junk::{self, CATEGORIES};
use crate::keep::Keep;
use crate::uninstall::leftovers::tests::Pc;
use crate::uninstall::{leftovers, remove};
use crate::{Ctx, drives, quarantine};

const YOURS: &[&str] = &[
    // Projects, with junk of their own
    "Users/Test/Documents/Codex/Site/index.html",
    "Users/Test/Documents/Codex/Site/build.log",
    "Users/Test/Documents/Codex/Site/cache.tmp",
    "Users/Test/source/repos/Player/Player.sln",
    "Users/Test/source/repos/Player/obj/x.tmp",
    "Work/shop/package.json",
    "Work/shop/logs/old.log",
    "Work/shop/thumbs.db",
    "Users/Test/Downloads/engine/.git/HEAD",
    "Users/Test/Downloads/engine/engine.log",
    "Users/Test/AppData/Local/Temp/unpacked/.vscode/settings.json",
    "Users/Test/AppData/Local/Temp/unpacked/main.py",
    // Documents, also where nobody keeps them
    "Users/Test/Documents/Physics/measurements.log",
    "Users/Test/Documents/Physics/part one.tmp",
    "Users/Test/Desktop/School/Plan.docx",
    "Users/Test/Desktop/School/old.log",
    "Users/Test/Pictures/2019/IMG_1.jpg",
    "Users/Test/Pictures/2019/list.tmp",
    "Users/Test/AppData/Local/Temp/Report.docx",
    "Users/Test/AppData/Local/Temp/archive/lesson/Marks.xlsx",
    "Windows/Temp/Budget.xlsx",
    "Notes/diary.txt",
    // What programs keep for the user
    "Users/Test/AppData/Roaming/Foo Player/Saves/1.dat",
    "Users/Test/AppData/Local/Foo Player/User Data/Default/x",
    "Users/Test/AppData/Roaming/Mozilla/Firefox/Profiles/a/logins.json",
    "Users/Test/AppData/Local/Google/Chrome/User Data/Default/Bookmarks",
    "Users/Test/AppData/Local/Google/Chrome/User Data/Default/Login Data",
    "Program Files/Foo Player/recordings/party.mp4",
    "Program Files/Other/other.exe",
    "Menu/Foo Player/my notes.txt",
    "Desktop/Foo Player/letter.txt",
    "Projects/Foo Player/.git/HEAD",
];

const JUNK: &[&str] = &[
    "Users/Test/AppData/Local/Temp/setup.tmp",
    "Users/Test/AppData/Local/Temp/installer/data.cab",
    "Users/Test/AppData/Local/CrashDumps/foo.dmp",
    "Users/Test/AppData/Local/Google/Chrome/User Data/Default/Cache/f_1",
    "Windows/Temp/x.tmp",
    "Games/old.tmp",
    "Games/old.log",
    "Users/Test/Downloads/film.mkv.crdownload",
    "Users/Test/Documents/~$Plan.docx",
];

fn put(root: &Path, file: &str) -> PathBuf {
    let path = file.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, file).unwrap();
    path
}

/// A year old, folders too where the system lets us.
fn age(root: &Path) {
    let old = SystemTime::now() - Duration::from_secs(365 * 86400);
    crate::fsx::walk(root, &mut |path, md| {
        let file = if md.is_dir() { fs::File::open(path) } else { fs::File::options().write(true).open(path) };
        let _ = file.and_then(|f| f.set_modified(old));
        true
    });
}

#[test]
fn nothing_of_the_user_goes() {
    let mut pc = Pc::new();
    let root = pc.temp.path().to_path_buf();
    let yours: Vec<PathBuf> = YOURS.iter().map(|f| put(&root, f)).collect();
    let junk: Vec<PathBuf> = JUNK.iter().map(|f| put(&root, f)).collect();
    age(&root);
    // Windows does not let us make folders older, so there the age of a folder is not asked about
    let days = if cfg!(windows) { 0 } else { 1 };
    pc.ctx = Ctx::at(pc.ctx.env.clone(), root.join("ProgramData").join("Sweep")).unwrap();
    let (c, job) = (&pc.ctx, Job::silent());
    let session = quarantine::new_session(c);

    for category in CATEGORIES.iter().filter(|x| !x.for_good && x.id != "cookies") {
        let category = junk::Category { min_age_days: category.min_age_days.min(days), ..*category };
        junk::clean(c, &category, &session, &pc.reg, &job).unwrap();
    }
    let found = drives::scan_folder(&root, &Keep::default(), &job);
    for row in drives::ROWS.iter().filter(|r| r.kind != drives::Kind::Bin) {
        drives::clean(c, 'C', row, found.pile(row.kind), &session, &job).unwrap();
    }
    // The worst case: a program that names a folder of the user as its own, and everything that is offered is ticked
    for home in ["Program Files/Foo Player", "Users/Test/Documents/Codex", "Projects/Foo Player", "Users/Test", "Work"]
    {
        let home = home.split('/').fold(root.clone(), |p, part| p.join(part));
        let foo = pc.installed("Foo Player 2.0", "Foo", &home.to_string_lossy());
        let mut left = leftovers::of(c, &pc.reg, &pc.traces(), &foo, &[]);
        left.retain(leftovers::Leftover::is_exact);
        remove::remove(c, &pc.reg, &pc.host, &left, "Foo Player", &session, &job);
    }
    // And somebody asks for the places themselves
    for place in
        ["", "Users", "Users/Test", "Users/Test/Documents", "Users/Test/Documents/Physics", "Program Files", "Windows"]
    {
        let place = place.split('/').fold(root.clone(), |p, part| p.join(part));
        assert!(quarantine::must_stay(c, &Keep::default(), &place).is_some(), "{}", place.display());
        assert_eq!(quarantine::stash(c, &session, "x", &[place], &job).unwrap().items, 0);
    }

    for (path, text) in yours.iter().zip(YOURS) {
        assert_eq!(fs::read_to_string(path).ok().as_deref(), Some(*text), "{text} must stay");
    }
    for (path, text) in junk.iter().zip(JUNK) {
        assert!(!path.exists(), "{text} is junk");
    }
    let back = quarantine::restore(c, &session).unwrap();
    let lost: Vec<&PathBuf> = junk.iter().filter(|f| !f.exists()).collect();
    assert!(back.kept.is_empty() && lost.is_empty(), "all of it can come back: {back:?}, {lost:?}");
}
