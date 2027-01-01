//! Tests on a real Windows PC. Those that change the system (and put it back) run only when
//! `SWEEP_SYSTEM_TESTS=1` is set, which CI does; `cargo test` on your own PC skips them.
#![cfg(windows)]

use std::fs;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use sweep_core::registry::{Registry, Value};
use sweep_core::{Ctx, Env, Job, drives, fsx, junk, programs, quarantine, regclean, space, sys};

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const APP_PATHS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths";
const STORE: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store";
const SHARED: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs";
const MUI: &str = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
const GONE: &str = r"C:\SweepGone\gone.exe";

fn may_change_the_system(test: &str) -> bool {
    let yes = std::env::var("SWEEP_SYSTEM_TESTS").is_ok_and(|v| v == "1");
    if !yes {
        println!("{test}: skipped, set SWEEP_SYSTEM_TESTS=1 to run it");
    }
    yes
}

fn run(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().unwrap();
    String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
}

fn powershell(script: &str) -> String {
    run("powershell.exe", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
}

fn sandbox() -> (tempfile::TempDir, Ctx) {
    let t = tempfile::tempdir().unwrap();
    let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
    (t, c)
}

/// The user's real folders, but Sweep's data in a folder of the test.
fn real(data: &Path) -> Ctx {
    Ctx::at(Env::from_system(), data.join("data")).unwrap()
}

fn put(path: PathBuf, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn age(path: &Path, days: u64) {
    let time = SystemTime::now() - Duration::from_secs(days * 86400);
    fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

#[test]
fn registry_reads_and_writes_every_kind_of_value() {
    let r = sys::registry();
    let key = r"HKCU\Software\SweepRustTest";
    let _ = r.delete_key(key);
    let long = "Ж".repeat(3000);
    let values = [
        ("", text("default")),
        ("Имя", text(&long)),
        ("expand", Value::Expand(r"%WINDIR%\x".into())),
        ("multi", Value::Multi(vec!["a".into(), String::new(), "b".into()])),
        ("number", Value::Number(0xDEAD_BEEF)),
        ("big", Value::Big(u64::MAX)),
        ("bytes", Value::Bytes(3, vec![1, 2, 3])),
        ("empty", text("")),
    ];
    for (name, value) in &values {
        r.set(&format!(r"{key}\Подключ"), name, value).unwrap();
    }
    let sub = format!(r"{key}\Подключ");
    assert_eq!(r.subkeys(key), ["Подключ"]);
    assert_eq!(r.values(&sub).len(), values.len());
    for (name, value) in &values {
        assert_eq!(r.value(&sub, name).as_ref(), Some(value), "{name}");
    }
    assert_eq!(r.value(&sub, "never there"), None);

    // a backup brings the key back whole
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("копия.reg");
    r.export(key, &file).unwrap();
    r.delete_value(&sub, "number").unwrap();
    assert!(r.delete_value(&sub, "number").is_err());
    r.delete_key(key).unwrap();
    assert!(!r.key_exists(key) && !r.key_exists(&sub));
    r.import(&file).unwrap();
    assert_eq!(r.value(&sub, "Имя"), Some(text(&long)));
    assert_eq!(r.value(&sub, "number"), Some(Value::Number(0xDEAD_BEEF)));
    r.delete_key(key).unwrap();

    assert!(r.export(key, &file).is_err(), "a key that is not there gives no backup");
    for root in ["HKCU", r"HKCU\", r"HKCU\Software", r"HKLM\SOFTWARE", r"HKXX\a\b"] {
        assert!(r.delete_key(root).is_err(), "{root} must never be deleted");
    }
}

#[test]
fn the_system_answers() {
    println!("admin: {}", sys::is_admin());
    assert!(sys::process_names().len() > 5);
    let me = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
    assert!(sys::process_paths().contains(&me), "{me}");
    let volumes = sys::volumes();
    println!("volumes: {volumes:?}");
    assert!(volumes.iter().any(|v| v.letter == 'C' && v.total > v.free && v.used_percent() <= 100));
    let portable: Vec<(char, bool)> = volumes.iter().map(|v| (v.letter, sys::ask_portable(v.letter))).collect();
    println!("portable: {portable:?}");
    assert!(!sys::is_portable('c') && !portable.contains(&('C', true)) && sys::is_portable('Q'));
    assert!(sys::free_space(Path::new(r"C:\Windows")).unwrap() > 0);
    assert_eq!(
        sys::expand_vars(r"%WINDIR%\x %NoSuchVariable%"),
        format!(r"{}\x %NoSuchVariable%", std::env::var("WINDIR").unwrap())
    );
    assert!(regclean::is_gone(GONE) && !regclean::is_gone(r"C:\Windows\notepad.exe"));
}

#[test]
fn a_folder_with_an_open_file_stays_whole() {
    let (t, c) = sandbox();
    let folder = t.path().join("program");
    put(folder.join("a.dll"), "12345");
    let open = put(folder.join("b.dll"), "1");
    // open the way a running program holds its files: others may read, nobody may move or delete
    let holding = fs::File::options().read(true).share_mode(1).open(&open).unwrap();
    let s = quarantine::new_session(&c);
    let done = quarantine::stash(&c, &s, "temp", std::slice::from_ref(&folder), &Job::silent()).unwrap();
    assert_eq!((done.items, done.skipped), (0, 1));
    assert!(folder.join("a.dll").exists() && open.exists());
    drop(holding);
    let done = quarantine::stash(&c, &s, "temp", std::slice::from_ref(&folder), &Job::silent()).unwrap();
    assert_eq!((done.items, done.bytes), (1, 6));
    assert_eq!(quarantine::restore(&c, &s).unwrap().items, 1);
    assert!(open.exists());
}

#[test]
fn junctions_are_never_entered() {
    let (t, _) = sandbox();
    let outside = put(t.path().join("documents").join("letter.txt"), "12345");
    let folder = t.path().join("cache");
    fs::create_dir(&folder).unwrap();
    let link = folder.join("link");
    println!(
        "{}",
        run("cmd", &["/c", "mklink", "/J", link.to_str().unwrap(), outside.parent().unwrap().to_str().unwrap()])
    );
    assert!(link.join("letter.txt").exists(), "the junction works");
    assert_eq!(fsx::size(&folder), 0);
    fsx::remove(&folder).unwrap();
    assert!(!folder.exists() && outside.exists(), "only the junction itself is deleted");
}

#[test]
fn read_only_and_deeply_nested_files_are_deleted() {
    let (t, _) = sandbox();
    let mut deep = t.path().join("deep");
    for _ in 0..12 {
        deep = deep.join("очень длинное имя папки, чтобы путь стал больше 260 знаков");
    }
    let file = put(deep.join("файл.txt"), "x");
    let mut p = fs::metadata(&file).unwrap().permissions();
    p.set_readonly(true);
    fs::set_permissions(&file, p).unwrap();
    assert_eq!(fsx::size(&t.path().join("deep")), 1);
    fsx::remove(&t.path().join("deep")).unwrap();
    assert!(!t.path().join("deep").exists());
}

#[test]
fn a_move_between_drives() {
    let (t, c) = sandbox();
    let home =
        sys::volumes().into_iter().find(|v| !t.path().to_string_lossy().starts_with(v.letter) && v.free > 4 << 30);
    let Some(other) = home else {
        println!("only one drive here, skipped");
        return;
    };
    let folder = PathBuf::from(format!(r"{}:\SweepRustTest", other.letter));
    put(folder.join("sub").join("a.tmp"), "12345");
    let s = quarantine::new_session(&c);
    let done = quarantine::stash(&c, &s, "D_tmp", std::slice::from_ref(&folder), &Job::silent()).unwrap();
    assert_eq!((done.items, done.bytes), (1, 5));
    assert!(!folder.exists());
    assert_eq!(quarantine::restore(&c, &s).unwrap().items, 1);
    assert_eq!(fs::read_to_string(folder.join("sub").join("a.tmp")).unwrap(), "12345");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn only_administrators_can_add_to_the_quarantine() {
    let (_t, c) = sandbox();
    let rights = run("icacls.exe", &[c.dirs.quarantine.to_str().unwrap()]);
    println!("{rights}");
    if sys::is_admin() {
        assert!(rights.contains(r"BUILTIN\Users:(OI)(CI)(RX)") && !rights.contains("(I)"), "own rights, not inherited");
        assert_eq!(rights.matches("(F)").count(), 2, "full control for Administrators and SYSTEM only");
    }
}

#[test]
fn temporary_files_for_real() {
    if !may_change_the_system("temporary_files_for_real") {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let c = real(t.path());
    let r = sys::registry();
    let temp = &c.env.temp;
    let old = put(temp.join("SweepRustOld.tmp"), "12345");
    let fresh = put(temp.join("SweepRustFresh.tmp"), "1");
    let waits = put(temp.join("SweepRustWaits.tmp"), "1");
    age(&old, 3);
    age(&waits, 3);
    let (key, name) = (r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager", "PendingFileRenameOperations");
    let before = r.value(key, name);
    let mut list = match &before {
        Some(Value::Multi(l)) => l.clone(),
        _ => Vec::new(),
    };
    if list.len() % 2 == 1 {
        list.push(String::new()); // the last pair ends with "delete", which reading leaves out
    }
    list.extend([format!(r"\??\{}", waits.display()), String::new()]);
    r.set(key, name, &Value::Multi(list)).unwrap();

    let category = junk::CATEGORIES.iter().find(|x| x.kind == junk::Kind::Temp).unwrap();
    let items = junk::items(&c, category, &r);
    match &before {
        Some(v) => r.set(key, name, v).unwrap(),
        None => r.delete_value(key, name).unwrap(),
    }
    assert!(items.contains(&old), "older than a day");
    assert!(!items.contains(&fresh), "from today");
    assert!(!items.contains(&waits), "Windows will replace it at the restart");

    let s = quarantine::new_session(&c);
    let mut all = quarantine::Moved::default();
    for category in junk::CATEGORIES.iter().filter(|x| x.ticked) {
        let size = junk::scan(&c, category, &r);
        let done = junk::clean(&c, category, &s, &r, &Job::silent()).unwrap();
        println!("{}: {size} bytes found, {done:?}", category.id);
        all += done;
    }
    assert!(!old.exists() && all.items >= 1);
    let back = quarantine::restore(&c, &s).unwrap();
    println!("restored {} of {}, kept {:?}", back.items, all.items, back.kept);
    assert_eq!(back.items + back.kept.len(), all.items);
    assert!(old.exists());
    for f in [&old, &fresh, &waits] {
        fs::remove_file(f).unwrap();
    }
}

#[test]
fn registry_cleaning_for_real() {
    if !may_change_the_system("registry_cleaning_for_real") {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let c = real(t.path());
    let r = sys::registry();
    let me = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let alias = fs::read_dir(c.env.local_app_data.join(r"Microsoft\WindowsApps"))
        .ok()
        .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "exe")));
    r.set(MUI, &format!("{me}.FriendlyAppName"), &text("Sweep test")).unwrap();
    r.set(MUI, &format!("{GONE}.FriendlyAppName"), &text("Gone")).unwrap();
    r.set(&format!(r"{APP_PATHS}\sweeprust-here.exe"), "", &text(&me)).unwrap();
    r.set(&format!(r"{APP_PATHS}\sweeprust-gone.exe"), "", &text(GONE)).unwrap();
    if let Some(alias) = &alias {
        r.set(&format!(r"{APP_PATHS}\sweeprust-alias.exe"), "", &text(alias.to_str().unwrap())).unwrap();
    }
    r.set(RUN, "SweepRust bare", &text("rundll32.exe shell32.dll,Control_RunDLL")).unwrap();
    r.set(RUN, "SweepRust gone", &text(&format!("\"{GONE}\" /quiet"))).unwrap();
    // Paths that are easy to misread: spaces without quotes, no .exe, ".com" inside the name of a folder
    let tool = put(t.path().join("ivan.company").join("my tool.exe"), "12345").to_string_lossy().into_owned();
    let gone_x86 = r"C:\Program Files (x86)\Sweep Gone\old one.exe -tray";
    r.set(RUN, "SweepRust no quotes", &text(&format!("{tool} -tray"))).unwrap();
    r.set(RUN, "SweepRust no exe", &text(&format!("{} -tray", tool.trim_end_matches(".exe")))).unwrap();
    r.set(RUN, "SweepRust gone x86", &text(gone_x86)).unwrap();
    r.set(STORE, GONE, &Value::Bytes(3, vec![1, 2, 3])).unwrap();
    r.set(STORE, &tool, &Value::Bytes(3, vec![1, 2, 3])).unwrap();
    r.set(SHARED, GONE, &Value::Number(1)).unwrap();
    r.set(SHARED, &tool, &Value::Number(2)).unwrap();

    let s = quarantine::new_session(&c);
    for category in regclean::CATEGORIES.iter().filter(|x| x.problem) {
        let found = regclean::scan(category, &r);
        println!("{}: {} found", category.id, found.len());
        assert!(!found.is_empty(), "{}", category.id);
        assert_eq!(regclean::clean(&c, &found, &s, &r), found.len(), "{}", category.id);
        assert!(regclean::scan(category, &r).is_empty());
    }
    let kept = |ok: bool| {
        assert!(r.value(MUI, &format!("{me}.FriendlyAppName")).is_some(), "the name of an installed program");
        assert!(r.key_exists(&format!(r"{APP_PATHS}\sweeprust-here.exe")));
        assert!(alias.is_none() || r.key_exists(&format!(r"{APP_PATHS}\sweeprust-alias.exe")), "a Store alias");
        assert!(r.value(RUN, "SweepRust bare").is_some(), "a command without a path");
        assert!(r.value(RUN, "SweepRust no quotes").is_some() && r.value(RUN, "SweepRust no exe").is_some());
        assert!(r.value(STORE, &tool).is_some() && r.value(SHARED, &tool).is_some(), "files that are there");
        assert_eq!(r.value(RUN, "SweepRust gone").is_some(), ok);
        assert_eq!(r.value(RUN, "SweepRust gone x86").is_some(), ok);
        assert_eq!(r.value(STORE, GONE), ok.then(|| Value::Bytes(3, vec![1, 2, 3])));
        assert_eq!(r.value(SHARED, GONE), ok.then_some(Value::Number(1)));
        assert_eq!(r.key_exists(&format!(r"{APP_PATHS}\sweeprust-gone.exe")), ok);
        assert_eq!(r.value(MUI, &format!("{GONE}.FriendlyAppName")).is_some(), ok);
    };
    kept(false);
    let files = regclean::backups(&c)[0].files;
    assert_eq!(regclean::restore(&c, &s, &r), files, "every backup goes back");
    kept(true);
    for name in ["here", "gone", "alias"] {
        let _ = r.delete_key(&format!(r"{APP_PATHS}\sweeprust-{name}.exe"));
    }
    for (key, name) in [
        (MUI, format!("{me}.FriendlyAppName")),
        (MUI, format!("{GONE}.FriendlyAppName")),
        (RUN, "SweepRust bare".into()),
        (RUN, "SweepRust gone".into()),
        (RUN, "SweepRust gone x86".into()),
        (RUN, "SweepRust no quotes".into()),
        (RUN, "SweepRust no exe".into()),
        (STORE, GONE.into()),
        (STORE, tool.clone()),
        (SHARED, GONE.into()),
        (SHARED, tool.clone()),
    ] {
        r.delete_value(key, &name).unwrap();
    }
}

#[test]
fn the_recycle_bin_for_real() {
    if !may_change_the_system("the_recycle_bin_for_real") {
        return;
    }
    let file = put(PathBuf::from(r"C:\SweepRustBin\удалить.txt"), "12345");
    powershell(&format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{}','OnlyErrorDialogs','SendToRecycleBin')",
        file.display()
    ));
    assert!(!file.exists());
    let bin = sys::recycle_bin(Some('C'));
    println!("{bin:?}, everywhere {:?}", sys::recycle_bin(None));
    assert!(bin.items >= 1 && bin.bytes >= 5);
    sys::empty_recycle_bin(Some('C')).unwrap();
    assert_eq!(sys::recycle_bin(Some('C')).items, 0);
    sys::empty_recycle_bin(None).unwrap();
    fs::remove_dir_all(r"C:\SweepRustBin").unwrap();
}

#[test]
fn a_service_stops_and_starts() {
    if !may_change_the_system("a_service_stops_and_starts") || !sys::is_admin() {
        return;
    }
    // The print spooler exists everywhere and nothing on a test PC depends on it
    let was_running = sys::stop_service("Spooler").unwrap();
    println!("the spooler was running: {was_running}");
    assert!(!sys::stop_service("Spooler").unwrap(), "already stopped");
    sys::start_service("Spooler").unwrap();
    assert!(sys::stop_service("Spooler").unwrap());
    if was_running {
        sys::start_service("Spooler").unwrap();
    }
    assert!(sys::stop_service("SweepNoSuchService").is_err());
}

#[test]
fn a_scheduled_task_comes_back_from_its_backup() {
    if !may_change_the_system("a_scheduled_task_comes_back_from_its_backup") {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let c = real(t.path());
    let name = r"\SweepRustTest\Задача";
    let made =
        run("schtasks.exe", &["/Create", "/TN", name, "/TR", "notepad.exe", "/SC", "DAILY", "/ST", "03:00", "/F"]);
    println!("{made}");
    let s = quarantine::new_session(&c);
    let file = c.dirs.reg_backup.join(format!("{s}_task_test.xml"));
    // the way Sweep 1.x saves tasks
    powershell(&format!(
        "Export-ScheduledTask -TaskPath '\\SweepRustTest\\' -TaskName 'Задача' | Out-File -Encoding Unicode '{}'",
        file.display()
    ));
    let there = || Command::new("schtasks.exe").args(["/Query", "/TN", name]).output().unwrap().status.success();
    assert!(there() && fs::metadata(&file).unwrap().len() > 100);
    run("schtasks.exe", &["/Delete", "/TN", name, "/F"]);
    assert!(!there());
    let done = regclean::restore(&c, &s, &sys::registry());
    println!("{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
    assert_eq!(done, 1);
    assert!(there());
    run("schtasks.exe", &["/Delete", "/TN", name, "/F"]);
}

#[test]
fn what_takes_the_room() {
    let (t, _) = sandbox();
    let root = t.path().join("room");
    let deep = (0..30).fold(root.clone(), |path, n| path.join(format!("a folder with a long name {n}")));
    let file = |path: PathBuf, mb: u64| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(&path).unwrap().set_len(mb << 20).unwrap();
        path
    };
    file(deep.join("deep.bin"), 3); // its path is longer than 260 letters
    let film = file(root.join("film.mkv"), 5);
    let outside = file(t.path().join("outside").join("other.bin"), 7);
    let link = root.join("link");
    run("cmd", &["/c", "mklink", "/J", link.to_str().unwrap(), outside.parent().unwrap().to_str().unwrap()]);
    assert!(link.join("other.bin").exists(), "the junction works");
    let found = space::look(&root, &Job::silent(), || ()).unwrap();
    assert_eq!((found.root.bytes, found.root.files), (8 << 20, 2), "what a junction leads to lies somewhere else");
    assert_eq!(found.largest[0], (film, 5 << 20));
    assert!(found.largest[1].0.ends_with("deep.bin"));

    // The whole drive out of its file table. What both ways say about one folder must fit together
    let used = sys::volumes().iter().find(|v| v.letter == 'C').map(|v| v.total - v.free).unwrap();
    let start = std::time::Instant::now();
    let (c, way) = space::look_at_drive('C', used, &Job::silent(), || ());
    let c = c.unwrap();
    println!(
        "C: {} files, {} GB of {} GB used, {:?}, {way}",
        c.root.files,
        c.root.bytes >> 30,
        used >> 30,
        start.elapsed()
    );
    for (n, node) in c.root.inside.iter().enumerate().take(14) {
        let about = space::about(&c.path(&[n])).map(|a| a.whose);
        println!("  {:>7} MB  {}  {about:?}", node.bytes >> 20, node.name);
    }
    c.largest.iter().take(8).for_each(|(path, bytes)| println!("  {:>7} MB  {}", bytes >> 20, path.display()));
    let find = |path: &str| {
        path.split('\\').try_fold(&c.root, |node, name| node.inside.iter().find(|n| n.name.eq_ignore_ascii_case(name)))
    };
    let windows = find("Windows").unwrap();
    println!(
        "  WinSxS {} MB, System32 {} MB",
        find(r"Windows\WinSxS").unwrap().bytes >> 20,
        find(r"Windows\System32").unwrap().bytes >> 20
    );
    assert!(windows.bytes > 5 << 30 && c.root.bytes > used / 2);
    if sys::is_admin() {
        assert_eq!(way, "file table");
        assert!(c.root.bytes.abs_diff(used) < used / 20, "the sum is what Windows calls used");
        assert!(start.elapsed() < Duration::from_secs(90), "and it does not take long");
        for (folder, links) in [(r"Program Files\Git", true), (r"Program Files\PowerShell", false)] {
            let other = space::look(&Path::new(r"C:\").join(folder), &Job::silent(), || ()).unwrap().root;
            let here = find(folder).unwrap();
            println!("  {folder}: {} and {} bytes, {} and {} files", here.bytes, other.bytes, here.files, other.files);
            // Git has one program under many names: in the table it is one file
            assert!(if links { here.files <= other.files } else { here.files == other.files });
        }
    }
}

#[test]
fn junk_on_the_drive_for_real() {
    if !may_change_the_system("junk_on_the_drive_for_real") {
        return;
    }
    let root = PathBuf::from(r"C:\SweepRustJunk");
    let old = put(root.join("old.tmp"), "12345");
    let log = put(root.join("old.log"), "1");
    let part = put(root.join("film.mkv.part"), "1");
    let database = put(root.join("leveldb").join("000003.log"), "1");
    let user = put(Env::from_system().local_app_data.join(r"SweepRustJunk\000004.log"), "1");
    for f in [&old, &log, &database, &user] {
        age(f, 60);
    }
    let start = std::time::Instant::now();
    let junk = drives::scan(&real(&std::env::temp_dir().join("sweep-scan")), 'C', &Job::silent());
    println!("C: {} bytes in {:?}: {} tmp, {} logs", junk.bytes(), start.elapsed(), junk.tmp.items, junk.logs.items);
    assert!(junk.tmp.paths.contains(&old) && junk.logs.paths.contains(&log));
    assert!(!junk.tmp.paths.contains(&part), "a download from today");
    assert!(!junk.logs.paths.contains(&database) && !junk.logs.paths.contains(&user), "journals of databases");
    fs::remove_dir_all(&root).unwrap();
    fs::remove_dir_all(user.parent().unwrap()).unwrap();
}

#[test]
fn the_log_is_readable() {
    let (_t, c) = sandbox();
    c.log("первая\nстрока");
    let mut f = fs::File::options().append(true).open(c.dirs.root.join("log.txt")).unwrap();
    f.write_all(b"x").unwrap();
    assert!(fs::read_to_string(c.dirs.root.join("log.txt")).unwrap().contains("первая | строка"));
}

#[test]
fn store_apps_are_those_windows_lists() {
    let list = |text: String| -> Vec<String> {
        let mut names: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        names.sort();
        names.dedup();
        names
    };
    let theirs =
        list(powershell("Get-AppxPackage | ? { -not $_.IsFramework -and $_.InstallLocation } | % { $_.Name }"));
    let apps = programs::store_apps(sys::store_packages());
    let mut mine: Vec<String> = apps.iter().map(|a| a.name.clone()).collect();
    mine.sort();
    println!("{} apps, {} with a logo", apps.len(), apps.iter().filter(|a| a.icon.is_some()).count());
    assert_eq!(mine, theirs);
}
