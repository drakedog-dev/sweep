//! What Sweep changes in Windows itself, on a real PC: privacy, services, startup, tasks, Guard, the uninstaller.
//! Those that change the system (and put it back) run only when `SWEEP_SYSTEM_TESTS=1` is set, which CI does.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sweep_core::host::{Host, OwnTask, StartType, ThisPc};
use sweep_core::registry::{Registry, Value};
use sweep_core::uninstall::watch::Control;
use sweep_core::uninstall::{self, leftovers, remove};
use sweep_core::{
    Ctx, Env, Job, apps, boot, guard, pc, privacy, programs, quarantine, regclean, services, shortcut, startup, sys,
    tuning,
};

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn may_change_the_system(test: &str) -> bool {
    let yes = std::env::var("SWEEP_SYSTEM_TESTS").is_ok_and(|v| v == "1");
    if !yes {
        println!("{test}: skipped, set SWEEP_SYSTEM_TESTS=1 to run it");
    }
    yes
}

fn powershell(script: &str) -> String {
    let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {script}");
    let args = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script];
    let out = Command::new("powershell.exe").env_remove("PSModulePath").args(args).output().unwrap();
    String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).trim().to_string()
}

fn lines(script: &str) -> Vec<String> {
    powershell(script).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// The user's real folders, but Sweep's data in a folder of the test.
fn real() -> (tempfile::TempDir, Ctx) {
    let t = tempfile::tempdir().unwrap();
    let c = Ctx::at(Env::from_system(), t.path().join("data")).unwrap();
    (t, c)
}

fn run(program: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(program).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

#[test]
fn privacy_goes_off_and_back() {
    if !may_change_the_system("privacy") {
        return;
    }
    let ((_t, c), r) = (real(), sys::registry());
    let h = ThisPc::new(&c);
    let before: Vec<bool> = privacy::ITEMS.iter().map(|i| privacy::is_protected(i, &r)).collect();
    println!("off already: {}", before.iter().filter(|b| **b).count());
    let values = |i: &privacy::Item| i.switches.iter().map(|s| r.value(s.key, s.name)).collect::<Vec<_>>();
    let was: Vec<_> = privacy::ITEMS.iter().map(values).collect();
    for item in &privacy::ITEMS {
        assert_eq!(privacy::set(&c, &r, &h, item, true), Vec::<String>::new(), "{} off", item.id);
        assert!(privacy::is_protected(item, &r), "{}", item.id);
    }
    let telemetry = privacy::item("telemetry").unwrap();
    for task in telemetry.tasks.iter().filter(|t| h.task(t).is_some()) {
        let state = powershell(&format!("(Get-ScheduledTask | ? {{ $_.TaskPath + $_.TaskName -eq '{task}' }}).State"));
        assert_eq!(state, "Disabled", "{task}");
    }
    for ((item, before), was) in privacy::ITEMS.iter().zip(before).zip(was) {
        if !before {
            assert_eq!(privacy::set(&c, &r, &h, item, false), Vec::<String>::new(), "{} on", item.id);
            assert_eq!(values(item), was, "{}: exactly the way it was", item.id);
        }
    }
    println!("{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
}

#[test]
fn services_as_windows_sees_them() {
    let ((_t, c), r) = (real(), sys::registry());
    let h = ThisPc::new(&c);
    let said = lines("Get-CimInstance Win32_Service | % { $_.Name + '|' + $_.StartMode + '|' + $_.DelayedAutoStart }");
    let mut n = 0;
    for line in &said {
        let [name, mode, delayed] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let expected = match (mode, delayed) {
            ("Auto", "True") => StartType::Delayed,
            ("Auto", _) => StartType::Automatic,
            ("Manual", _) => StartType::Manual,
            _ => StartType::Disabled,
        };
        // a few services do not tell even an administrator how they start
        if let Some(got) = h.start_type(name) {
            assert_eq!(got, expected, "{line}");
            n += 1;
        }
    }
    println!("{n} of {} services", said.len());
    assert!(n > 50 && h.start_type("NoSuchService").is_none());
    println!(
        "on the list: {:?}",
        services::SERVICES.iter().filter(|s| services::is_enabled(&h, s.name).is_some()).count()
    );

    if !may_change_the_system("services") {
        return;
    }
    let sc = |args: &[&str]| Command::new("sc.exe").args(args).output().unwrap().status.success();
    let _ = sc(&["delete", "SweepRustTest"]);
    assert!(sc(&["create", "SweepRustTest", "binPath=", r"C:\Windows\notepad.exe", "start=", "delayed-auto"]));
    assert_eq!(h.start_type("SweepRustTest"), Some(StartType::Delayed));
    services::set(&c, &h, "SweepRustTest", false).unwrap();
    assert_eq!(h.start_type("SweepRustTest"), Some(StartType::Disabled));
    services::set(&c, &h, "SweepRustTest", true).unwrap();
    assert_eq!(h.start_type("SweepRustTest"), Some(StartType::Delayed), "back the way it was");
    h.delete_service("SweepRustTest").unwrap();
    assert!(h.start_type("SweepRustTest").is_none());
    assert!(!r.key_exists(r"HKLM\SYSTEM\CurrentControlSet\Services\SweepRustTest"));
}

#[test]
fn startup_entries_like_in_task_manager() {
    if !may_change_the_system("startup") {
        return;
    }
    let ((_t, c), r) = (real(), sys::registry());
    let titles = sys::store_titles();
    println!("Store apps: {}, for example {:?}", titles.len(), titles.iter().take(4).collect::<Vec<_>>());
    let name = "SweepRustTest Тест";
    for (key, source) in [(RUN, startup::Source::User), (&RUN.replace("HKCU", "HKLM"), startup::Source::System)] {
        r.set(key, name, &text(r"C:\Windows\notepad.exe /Проверка")).unwrap();
        let find = || {
            let all = startup::entries(&c, &r, &titles);
            all.into_iter().find(|e| e.name == name && e.source == source).unwrap()
        };
        let entry = find();
        assert!(entry.enabled && entry.command.ends_with("/Проверка"));
        startup::set(&r, &entry, false).unwrap();
        assert!(!find().enabled);
        startup::set(&r, &entry, true).unwrap();
        assert!(find().enabled);
        r.delete_value(key, name).unwrap();
        let state = key.replace(r"\Run", r"\Explorer\StartupApproved\Run");
        r.delete_value(&state, name).unwrap();
    }
    // a shortcut in the Startup folder of all users
    let folder = PathBuf::from(powershell("[Environment]::GetFolderPath('CommonStartup')"));
    let file = folder.join("SweepRustTest Ярлык.lnk");
    make_shortcut(&file, r"C:\Windows\notepad.exe", "/startup /x");
    let entries = startup::entries(&c, &r, &titles);
    let entry = entries.iter().find(|e| e.title == "SweepRustTest Ярлык").expect("the shortcut is listed");
    fs::remove_file(&file).unwrap();
    assert_eq!(entry.source, startup::Source::FolderAll);
    assert_eq!(entry.command.to_lowercase(), r"c:\windows\notepad.exe /startup /x");
    for e in &entries {
        println!("  {:?} {} | {} | {}", e.source, e.title, if e.enabled { "on" } else { "off" }, e.command);
    }
}

fn make_shortcut(file: &Path, target: &str, arguments: &str) {
    // The script host cannot save under a name outside the old encoding of this Windows, so it gets its name later
    let plain = std::env::temp_dir().join("sweep-rust-test.lnk");
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath='{target}'; $s.Arguments='{arguments}'; $s.Save()",
        plain.display()
    );
    let said = powershell(&script);
    fs::copy(&plain, file).unwrap_or_else(|e| panic!("{e}: {said}"));
    fs::remove_file(plain).unwrap();
}

#[test]
fn shortcuts_are_read_like_windows_reads_them() {
    let script = r"$sh=New-Object -ComObject WScript.Shell
        foreach($d in 'Programs','CommonPrograms','Desktop','CommonDesktopDirectory'){
          foreach($f in Get-ChildItem ([Environment]::GetFolderPath($d)) -Recurse -Filter *.lnk -EA SilentlyContinue){
            $l=$sh.CreateShortcut($f.FullName); $f.FullName + '|' + $l.TargetPath + '|' + $l.Arguments } }";
    let (mut same, mut other) = (0, 0);
    for line in lines(script) {
        let [file, target, arguments] = line.splitn(3, '|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        match shortcut::read(Path::new(file)) {
            Some(got) if !target.is_empty() => {
                let ok = got.program.eq_ignore_ascii_case(target) && got.arguments == arguments.trim();
                if !ok {
                    println!("{file}: Windows says {target} {arguments}, read {got:?}");
                }
                if ok { same += 1 } else { other += 1 }
            }
            got if !target.is_empty() => println!("{file}: Windows says {target}, read {got:?}"), // Installer shortcuts
            _ => {}
        }
    }
    println!("{same} shortcuts the same, {other} different");
    assert!(same > 5 && other == 0);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetACP() -> u32;
}

/// Sweep 2.0.0 took a shortcut to a project for a trace of a program that is gone: the path in it was read in the encoding
/// of the manifest instead of the one of Windows, and such a folder did not exist.
#[test]
fn shortcuts_to_folders_of_the_user_are_no_traces() {
    // SAFETY: takes nothing, returns a number
    assert_eq!(unsafe { GetACP() }, 65001, "the tests run in the encoding of the finished program");
    let page = r"HKLM\SYSTEM\CurrentControlSet\Control\Nls\CodePage";
    let page = sys::registry().value(page, "ACP").and_then(|v| v.text().map(str::to_string));
    println!("the encoding of this Windows: {page:?}, the user's folders: {:?}", sys::personal_folders());
    match page.as_deref() {
        Some("1252") => assert_eq!(sys::ansi_text(b"Caf\xE9"), "Café"),
        Some("1251") => assert_eq!(sys::ansi_text(b"\xCF\xF0\xEE\xE5\xEA\xF2"), "Проект"),
        _ => {}
    }
    if !may_change_the_system("shortcuts_to_folders") {
        return;
    }
    let (t, c) = real();
    assert!(c.env.personal.len() >= 6, "{:?}", c.env.personal);
    let folder = |name: &str| PathBuf::from(powershell(&format!("[Environment]::GetFolderPath('{name}')")));
    let (desktop, documents) = (folder("Desktop"), folder("MyDocuments").join("SweepRustCodex"));
    let mut links = Vec::new();
    // One name that the old encoding of this Windows knows and one that it does not
    for name in ["Café", "Умноград"] {
        let (project, link) = (documents.join(name), desktop.join(format!("{name}.lnk")));
        fs::create_dir_all(project.join(".git")).unwrap();
        make_shortcut(&link, r"C:\Windows", "");
        let script = format!(
            "$l=(New-Object -ComObject Shell.Application).Namespace('{}').ParseName('{name}.lnk').GetLink; $l.Path='{}'; $l.Save(); $l.Path",
            desktop.display(),
            project.display()
        );
        let said = powershell(&script);
        let (got, bytes) = (shortcut::read(&link), fs::read(&link).unwrap());
        let header = u16::from_le_bytes([bytes[0x4C], bytes[0x4D]]);
        println!("{name}: Windows says {said}, read {got:?}, {} bytes, a list of {header}", bytes.len());
        let got = got.unwrap();
        assert_eq!((got.program, got.folder), (project.display().to_string(), true));
        links.push(link);
    }
    let dead = desktop.join("SweepRustTool.lnk");
    make_shortcut(&dead, r"C:\SweepRustGone\Tool\tool.exe", "");
    let mine = desktop.join("SweepRust Lessons");
    fs::create_dir_all(&mine).unwrap();
    fs::copy(&dead, mine.join("Old.lnk")).unwrap();

    let (r, h) = (sys::registry(), ThisPc::new(&c));
    let gone = leftovers::of_gone(&c, &r, &leftovers::Traces::read(&r, &h), &programs::installed(&r));
    let found: Vec<&str> = gone.iter().flat_map(|g| &g.items).map(|l| l.path.as_str()).collect();
    println!("{found:#?}");
    let has = |path: &Path| found.iter().any(|f| f.eq_ignore_ascii_case(&path.display().to_string()));
    assert!(has(&dead) && !links.iter().any(|l| has(l)) && !has(&mine.join("Old.lnk")));

    // The same with a program that says it lived in the folder of the project
    let program = programs::Program {
        name: "SweepRustCodex".into(),
        location: documents.display().to_string(),
        ..programs::Program::default()
    };
    let left = leftovers::of(&c, &r, &leftovers::Traces::read(&r, &h), &program, &[]);
    println!("{left:?}\n{}", fs::read_to_string(t.path().join("data").join("log.txt")).unwrap_or_default());
    assert!(!left.iter().any(|l| l.kind == leftovers::Kind::Folder));
    fs::remove_dir_all(&documents).unwrap();
    fs::remove_dir_all(&mine).unwrap();
    links.iter().chain([&dead]).for_each(|f| fs::remove_file(f).unwrap());
}

/// Not a test: the program below starts this one from its own folder, and it does nothing for ever.
#[test]
#[ignore = "started by another test"]
fn hangs() {
    std::thread::sleep(Duration::from_secs(900));
}

#[test]
fn a_program_that_hangs_together_with_its_uninstaller() {
    if !may_change_the_system("a_program_that_hangs") {
        return;
    }
    let (_t, c) = real();
    let (r, h) = (sys::registry(), ThisPc::new(&c));
    let home = PathBuf::from(r"C:\Program Files\SweepRustHang");
    fs::create_dir_all(home.join("bin")).unwrap();
    for name in ["app.exe", r"bin\remove.exe"] {
        fs::copy(std::env::current_exe().unwrap(), home.join(name)).unwrap();
    }
    let entry = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SweepRustHang";
    let command = r#""C:\Program Files\SweepRustHang\bin\remove.exe" --exact hangs --ignored"#;
    for (name, value) in [("DisplayName", "SweepRustHang 3.1"), ("UninstallString", command)] {
        r.set(entry, name, &text(value)).unwrap();
    }
    let program = programs::installed(&r).into_iter().find(|p| p.name.starts_with("SweepRustHang")).expect("listed");
    assert_eq!(PathBuf::from(&program.location), home, "its folder is known, though it does not name it");
    let mut app = Command::new(home.join("app.exe")).args(["--exact", "hangs", "--ignored"]).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let is_there = |name: &str| uninstall::running(&c.env, &program).iter().any(|p| p.name == name);
    assert!(is_there("app.exe"));

    // The user does not want to wait for the uninstaller
    let control = Control::default();
    let began = std::time::Instant::now();
    let ended = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_secs(3));
            assert!(is_there("remove.exe") && !control.is_stuck());
            control.end();
        });
        uninstall::run(&c, &r, &program, false, &Job::silent(), &control, &|| ()).unwrap()
    });
    println!("{ended:?} after {:?}", began.elapsed());
    assert!(ended.by_force && ended.still_listed && began.elapsed() < Duration::from_secs(20));
    assert!(!is_there("remove.exe") && is_there("app.exe"), "only the uninstaller is ended");

    // Without a window Sweep notices by itself that nothing goes on
    let news = std::sync::atomic::AtomicUsize::new(0);
    let count = || {
        news.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    let ended = uninstall::run(&c, &r, &program, true, &Job::silent(), &control, &count).unwrap();
    println!("{ended:?} after {:?}", began.elapsed());
    assert!(ended.by_force && news.load(std::sync::atomic::Ordering::Relaxed) == 1 && !is_there("remove.exe"));

    // And the program goes without its uninstaller, with everything it has
    assert_eq!(uninstall::close_by_force(&c, &r, &h, &program), Vec::<String>::new());
    assert!(app.wait().is_ok() && !is_there("app.exe"));
    let found = leftovers::of(&c, &r, &leftovers::Traces::read(&r, &h), &program, &programs::installed(&r));
    println!("{found:?}\n{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
    assert!(found.len() == 2 && found.iter().all(leftovers::Leftover::is_exact));
    let s = quarantine::new_session(&c);
    let done = remove::remove(&c, &r, &h, &found, &program.name, &s, &Job::silent());
    assert_eq!((done.items, done.failed.len()), (2, 0), "{done:?}");
    assert!(!home.exists() && !r.key_exists(entry));
    assert_eq!(quarantine::restore(&c, &s).unwrap().items, 1, "even a program removed by force comes back");
    assert!(home.join("app.exe").exists() && regclean::restore(&c, &s, &r) == 1 && r.key_exists(entry));
    fs::remove_dir_all(&home).unwrap();
    r.delete_key(entry).unwrap();
}

/// Some programs unpack themselves into Temp and work there for days. Windows lets go of the folder of a running program.
#[test]
fn a_program_that_runs_from_temp_keeps_its_folder() {
    let (t, c) = real();
    let start = |name: &str| {
        let folder = t.path().join(name);
        fs::create_dir_all(folder.join("inner")).unwrap();
        fs::write(folder.join("settings.ini"), "x").unwrap();
        let program = folder.join("inner").join("app.exe");
        fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let child = Command::new(&program).args(["--exact", "hangs", "--ignored"]).current_dir(r"C:\").spawn().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        (folder, child)
    };
    let (folder, mut child) = start("first");
    println!("Windows renames the folder of a running program: {:?}", fs::rename(&folder, t.path().join("renamed")));
    child.kill().unwrap();
    child.wait().unwrap();
    let (folder, mut child) = start("second");
    let began = std::time::Instant::now();
    let found = sweep_core::fsx::running_from(&folder);
    println!("{found:?} in {:?}", began.elapsed());
    assert_eq!(found, Some(folder.join("inner").join("app.exe")));
    assert!(
        sys::is_in_use(Path::new(r"C:\Windows\System32\ntdll.dll")) && !sys::is_in_use(&folder.join("settings.ini"))
    );
    child.kill().unwrap();
    child.wait().unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while sweep_core::fsx::running_from(&folder).is_some() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(sweep_core::fsx::running_from(&folder), None, "it is over, an antivirus has looked at it too");
    let began = std::time::Instant::now();
    let temp = fs::read_dir(std::env::temp_dir()).unwrap().flatten();
    let busy: Vec<PathBuf> = temp.filter_map(|e| sweep_core::fsx::running_from(&e.path())).collect();
    println!("at work in Temp: {busy:?}, all of it looked through in {:?}", began.elapsed());
    println!("something takes the whole screen: {}", sys::is_screen_taken());
    drop(c);
}

/// Steam gets the order, its process ends at once, and the game goes a few seconds later.
#[test]
fn a_game_that_its_launcher_removes() {
    if !may_change_the_system("a_game_that_its_launcher_removes") {
        return;
    }
    let (t, c) = real();
    let r = sys::registry();
    let entry = r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 999990";
    let home = t.path().join("steamapps").join("common").join("Sweep Game");
    fs::create_dir_all(&home).unwrap();
    let (launcher, who) = (t.path().join("steam launcher.cmd"), t.path().join("who.txt"));
    let script = format!(
        "@echo off\r\necho %1 > \"{0}\"\r\nwhoami /groups >> \"{0}\"\r\n\
         start \"\" /min cmd /c \"ping -n 6 127.0.0.1 > nul & reg delete \"{entry}\" /f\"\r\n",
        who.display()
    );
    fs::write(&launcher, script).unwrap();
    let command = format!("\"{}\" steam://uninstall/999990", launcher.display());
    for (name, value) in
        [("DisplayName", "Sweep Game"), ("UninstallString", &command), ("InstallLocation", &home.to_string_lossy())]
    {
        r.set(entry, name, &text(value)).unwrap();
    }
    let game = programs::installed(&r).into_iter().find(|p| p.name == "Sweep Game").expect("listed");
    let began = std::time::Instant::now();
    let ended = uninstall::run(&c, &r, &game, false, &Job::silent(), &Control::default(), &|| ()).unwrap();
    let took = began.elapsed();
    println!("{ended:?} after {took:?}\n{}", fs::read_to_string(&who).unwrap_or_default());
    println!("{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
    assert!(!ended.still_listed && !ended.by_force && !r.key_exists(entry));
    assert!(took > Duration::from_secs(4) && took < Duration::from_secs(60), "{took:?}");
    assert!(fs::read_to_string(&who).unwrap().contains("steam://uninstall/999990"));
    let tasks = ThisPc::new(&c).tasks();
    assert!(!tasks.iter().any(|t| t.starts_with(r"\Sweep\start-")), "the task that started it is gone: {tasks:?}");
}

#[test]
fn scheduled_tasks() {
    let (t, c) = real();
    let h = ThisPc::new(&c);
    let mut theirs = lines("Get-ScheduledTask | % { $_.TaskPath + $_.TaskName }");
    theirs.sort_by_key(|t| t.to_lowercase());
    let mine = h.tasks();
    let known: Vec<String> = mine.iter().map(|t| t.to_lowercase()).collect(); // Windows is not strict about case
    let missing: Vec<&String> = theirs.iter().filter(|t| !known.contains(&t.to_lowercase())).collect();
    println!("{} tasks, Windows lists {}; missing: {missing:?}", mine.len(), theirs.len());
    assert!(missing.is_empty());
    if !may_change_the_system("tasks") {
        return;
    }
    let user = sweep_core::host::current_user();
    let own = OwnTask {
        program: r"C:\Program Files\x & y.exe",
        arguments: "--x",
        user: &user,
        admin: true,
        triggers: "",
        minutes: 5,
    };
    let name = r"\SweepRustTest Задача";
    h.save_task(name, &own.xml()).unwrap();
    assert!(h.task(name).unwrap().contains("x &amp; y.exe"));
    h.enable_task(name, false).unwrap();
    assert_eq!(powershell("(Get-ScheduledTask -TaskName 'SweepRustTest Задача').State"), "Disabled");
    h.enable_task(name, true).unwrap();
    h.delete_task(name).unwrap();
    assert!(h.task(name).is_none() && h.delete_task(name).is_err());

    // the two tasks of Sweep itself, with the triggers Windows understood
    let program = t.path().join("sweep.exe").to_string_lossy().into_owned();
    guard::schedule(&h, &program, true).unwrap();
    tuning::set_weekly(&h, &program, true).unwrap();
    assert!(guard::is_scheduled(&h));
    let next =
        powershell("(Get-ScheduledTaskInfo -TaskName 'Sweep Auto Clean').NextRunTime.ToString('yyyy-MM-dd HH:mm')");
    assert_eq!(tuning::weekly(&h).unwrap().format("%Y-%m-%d %H:%M").to_string(), next);
    let triggers = powershell(
        "(Get-ScheduledTask -TaskName 'Sweep Guard').Triggers | % { $_.CimClass.CimClassName + ' ' + $_.Delay }",
    );
    assert!(
        triggers.contains("MSFT_TaskLogonTrigger PT3M") && triggers.contains("MSFT_TaskDailyTrigger"),
        "{triggers}"
    );
    guard::schedule(&h, "", false).unwrap();
    tuning::set_weekly(&h, "", false).unwrap();
    assert!(!guard::is_scheduled(&h) && tuning::weekly(&h).is_none());
}

#[test]
fn guard_notices_and_repairs() {
    if !may_change_the_system("guard") {
        return;
    }
    let ((_t, c), r) = (real(), sys::registry());
    let h = ThisPc::new(&c);
    let adid = privacy::item("adid").unwrap();
    let mut state = guard::State::default();
    guard::first_look(&mut state, &r);
    privacy::set(&c, &r, &h, adid, true);
    guard::remember(&mut state, "adid", true);
    privacy::set(&c, &r, &h, adid, false); // the way an update of Windows does it
    let found = guard::look(&c, &mut state, &r, &h);
    println!("{found:?}");
    assert!(found.drift.privacy.contains(&"adid".to_string()) && found.drift.build.contains('.'));
    assert!(guard::fix(&c, &found.drift, &r, &h).is_empty() && privacy::is_protected(adid, &r));
    privacy::set(&c, &r, &h, adid, false);
}

#[test]
fn what_the_pc_is_made_of() {
    let r = sys::registry();
    let info = pc::info(&r);
    println!("{info:#?}\n{:?}", pc::profile(&info));
    let ask = |what: &str| powershell(what);
    assert_eq!(
        info.processor,
        ask("(Get-CimInstance Win32_Processor | select -First 1).Name")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
    assert_eq!(
        info.threads.to_string(),
        ask("(Get-CimInstance Win32_Processor | measure NumberOfLogicalProcessors -Sum).Sum")
    );
    assert_eq!(info.cores.to_string(), ask("(Get-CimInstance Win32_Processor | measure NumberOfCores -Sum).Sum"));
    assert_eq!(
        (info.memory.total >> 10).to_string(),
        ask("(Get-CimInstance Win32_OperatingSystem).TotalVisibleMemorySize")
    );
    assert!(info.build.starts_with(&ask("(Get-CimInstance Win32_OperatingSystem).BuildNumber")));
    let sticks = ask("(Get-CimInstance Win32_PhysicalMemory | measure Capacity -Sum).Sum");
    assert_eq!(
        info.modules.iter().map(|m| m.bytes).sum::<u64>().to_string(),
        if sticks.is_empty() { "0".into() } else { sticks }
    );
    let disks = lines("Get-CimInstance Win32_DiskDrive | % { [string]$_.Index }");
    assert_eq!(info.disks.len(), disks.len(), "{disks:?}");
    let cards = lines("Get-CimInstance Win32_VideoController | % { $_.Name }");
    println!("graphics by Windows: {cards:?}");
    assert!(info.graphics.iter().all(|g| cards.contains(&g.name)));
    println!("temperatures: {:?}", pc::temperatures());

    let mut monitor = pc::Monitor::default();
    let file = std::env::temp_dir().join("sweep-load");
    fs::write(&file, vec![1u8; 32 << 20]).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let load = monitor.sample();
    fs::remove_file(file).unwrap();
    println!("{load:?}");
    assert!((0.0..=100.0).contains(&load.processor) && load.memory.used_percent() > 0);
    println!("start-up: {:?}", boot::report());
    println!("effects {:?}, power {:?}", tuning::effects(&r), tuning::power(&r));
}

#[test]
fn built_in_apps() {
    let ((_t, c), r) = (real(), sys::registry());
    let h = ThisPc::new(&c);
    let present = apps::present(&r, &h);
    println!("{present:?}");
    println!("opened with Store apps: {:?}", apps::opened_by(&r));
    let theirs = lines("Get-AppxPackage -AllUsers | % { $_.Name }");
    let expected: Vec<&str> = apps::APPS.iter().map(|a| a.id).filter(|id| theirs.iter().any(|t| t == id)).collect();
    assert_eq!(present.iter().map(|a| a.id).collect::<Vec<_>>(), expected);
    for bad in ["", "x'; whoami", "*"] {
        assert!(h.remove_package(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn tuning_goes_there_and_back() {
    if !may_change_the_system("tuning") {
        return;
    }
    let ((_t, c), r) = (real(), sys::registry());
    let explorer = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer";
    let looks = || {
        [
            r.value(r"HKCU\Control Panel\Desktop", "UserPreferencesMask"),
            r.value(r"HKCU\Control Panel\Desktop\WindowMetrics", "MinAnimate"),
            r.value(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency"),
            r.value(&format!(r"{explorer}\VisualEffects"), "VisualFXSetting"),
        ]
    };
    let was = looks();
    tuning::set_effects(&c, &r, true).unwrap();
    assert_eq!(tuning::effects(&r), tuning::Effects::Fast);
    tuning::set_effects(&c, &r, false).unwrap();
    assert_eq!(looks(), was, "the way it was");

    // A plan of the user's own, which is neither of the two that Windows has names for
    let plan = || run("powercfg.exe", &["/getactivescheme"]);
    let first = plan();
    let made = run("powercfg.exe", &["/duplicatescheme", "381b4222-f694-41f0-9685-ff5bb260df2e"]);
    let guid = |text: &str| text.split_whitespace().find(|w| w.len() == 36 && w.contains('-')).unwrap().to_string();
    run("powercfg.exe", &["/setactive", &guid(&made)]);
    assert_eq!(tuning::power(&r), tuning::Power::Other);
    match tuning::set_power(&c, &r, true) {
        Ok(()) => {
            assert_eq!(tuning::power(&r), tuning::Power::High);
            tuning::set_power(&c, &r, false).unwrap();
            assert_eq!(guid(&plan()), guid(&made), "the plan from before");
        }
        Err(e) => println!("no plan for full power here: {e}"),
    }
    run("powercfg.exe", &["/setactive", &guid(&first)]);
    run("powercfg.exe", &["/delete", &guid(&made)]);
}

/// A program that leaves something everywhere, with an uninstaller that removes nothing.
#[test]
fn a_stubborn_program_is_removed_whole() {
    if !may_change_the_system("uninstall") {
        return;
    }
    let ((_t, c), r) = (real(), sys::registry());
    let h = ThisPc::new(&c);
    let app = PathBuf::from(r"C:\SweepRustApp");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("app.exe"), "MZ").unwrap();
    fs::write(app.join("remove it.cmd"), "@exit /b 0\r\n").unwrap();
    let folders = [&c.env.app_data, &c.env.local_app_data, &c.env.program_data].map(|f| f.join("SweepRustApp"));
    for f in &folders {
        fs::create_dir_all(f).unwrap();
        fs::write(f.join("settings.ini"), "x=1").unwrap();
    }
    let entry = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SweepRustApp";
    for (name, value) in [
        ("DisplayName", "SweepRustApp 1.2.3 (x64)"),
        ("Publisher", "Sweep Test"),
        ("DisplayVersion", "1.2.3"),
        ("InstallLocation", r"C:\SweepRustApp\"),
        ("UninstallString", r"C:\SweepRustApp\remove it.cmd"),
    ] {
        r.set(entry, name, &text(value)).unwrap();
    }
    r.set(r"HKLM\SOFTWARE\WOW6432Node\SweepRustApp", "Path", &text(r"C:\SweepRustApp")).unwrap();
    r.set(r"HKCU\Software\SweepRustApp\Settings", "Theme", &text("dark")).unwrap();
    r.set(RUN, "SweepRustApp", &text(r"C:\SweepRustApp\app.exe --tray")).unwrap();
    let desktop = PathBuf::from(powershell("[Environment]::GetFolderPath('Desktop')"));
    let link = desktop.join("SweepRustApp.lnk");
    make_shortcut(&link, r"C:\SweepRustApp\app.exe", "");
    let own = OwnTask {
        program: r"C:\SweepRustApp\app.exe",
        arguments: "",
        user: &sweep_core::host::current_user(),
        admin: false,
        triggers: "",
        minutes: 5,
    };
    h.save_task(r"\SweepRustApp Обновление", &own.xml()).unwrap();
    let made = Command::new("sc.exe")
        .args(["create", "SweepRustAppSvc", "binPath=", r"C:\SweepRustApp\app.exe", "start=", "demand"])
        .output()
        .unwrap();
    assert!(made.status.success());
    // a key only its program may touch, the way some installers leave them
    r.set(r"HKLM\SOFTWARE\Sweep Test\SweepRustApp\Licence", "a", &text("b")).unwrap();
    let locked = powershell(
        r"$k=[Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Registry64').OpenSubKey('SOFTWARE\Sweep Test\SweepRustApp','ReadWriteSubTree','ChangePermissions,ReadPermissions')
          $a=$k.GetAccessControl('Access'); $a.SetSecurityDescriptorSddlForm('D:P(D;CI;KA;;;BA)(A;CI;KR;;;WD)','Access'); $k.SetAccessControl($a); 'locked'",
    );
    assert!(locked.contains("locked"), "{locked}");

    let find = || programs::installed(&r).into_iter().find(|p| p.name.starts_with("SweepRustApp"));
    let program = find().expect("listed");
    let ended = uninstall::run(&c, &r, &program, false, &Job::silent(), &Control::default(), &|| ()).unwrap();
    assert_eq!((ended.code, ended.still_listed), (Some(0), true), "it did nothing");
    let found = leftovers::of(&c, &r, &leftovers::Traces::read(&r, &h), &program, &programs::installed(&r));
    for l in &found {
        println!("  {:?} {} {} {}", l.kind, l.is_exact(), l.path, l.bytes);
    }
    let count = |kind| found.iter().filter(|l| l.kind == kind && l.is_exact()).count();
    use leftovers::Kind;
    assert_eq!((count(Kind::Folder), count(Kind::Shortcut), count(Kind::Key)), (4, 1, 4));
    assert_eq!((count(Kind::Startup), count(Kind::Task), count(Kind::Service)), (1, 1, 1));

    // one file is open, so its folder can only go at the next restart
    use std::os::windows::fs::OpenOptionsExt;
    let holding = fs::File::options().read(true).share_mode(1).open(app.join("app.exe")).unwrap();
    let s = quarantine::new_session(&c);
    let done = remove::remove(&c, &r, &h, &found, &program.name, &s, &Job::silent());
    println!("{done:?}\n{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
    assert_eq!((done.items, done.after_restart, done.failed.len()), (found.len(), 1, 0));
    assert!(sys::pending_renames(&r).contains(r"c:\sweeprustapp\app.exe"));
    assert!(find().is_none() && !folders.iter().any(|f| f.exists()) && !link.exists());
    assert!(!r.key_exists(r"HKLM\SOFTWARE\Sweep Test\SweepRustApp") && !r.key_exists(r"HKCU\Software\SweepRustApp"));
    assert!(h.task(r"\SweepRustApp Обновление").is_none() && h.start_type("SweepRustAppSvc").is_none());

    // and everything back
    drop(holding);
    let back = quarantine::restore(&c, &s).unwrap();
    println!("{}", fs::read_to_string(c.dirs.root.join("log.txt")).unwrap_or_default());
    assert_eq!((back.items, back.kept.len()), (5, 0), "{back:?}");
    assert!(app.join("app.exe").exists() && folders.iter().all(|f| f.join("settings.ini").exists()) && link.exists());
    assert!(!sys::pending_renames(&r).iter().any(|p| p.contains("sweeprustapp")), "nothing goes at the restart now");
    assert_eq!(regclean::restore(&c, &s, &r), 7);
    assert!(find().is_some() && r.key_exists(r"HKLM\SOFTWARE\Sweep Test\SweepRustApp\Licence"));
    assert!(h.task(r"\SweepRustApp Обновление").is_some());

    // the program's files vanish without its uninstaller: its traces are found all the same
    fs::remove_dir_all(&app).unwrap();
    let gone = leftovers::of_gone(&c, &r, &leftovers::Traces::read(&r, &h), &programs::installed(&r));
    for g in &gone {
        println!("gone: {} {:?}", g.name, g.items.iter().map(|l| (l.kind, l.is_exact(), &l.path)).collect::<Vec<_>>());
    }
    let ours = gone.iter().find(|g| g.name.starts_with("SweepRustApp")).expect("found");
    assert!(ours.items.iter().any(|l| l.kind == Kind::Folder) && ours.items.iter().any(|l| l.kind == Kind::Shortcut));
    let ticked: Vec<_> = ours.items.iter().filter(|l| l.is_exact()).cloned().collect();
    let s = quarantine::new_session(&c);
    let done = remove::remove(&c, &r, &h, &ticked, "", &s, &Job::silent());
    println!("{done:?}");
    let _ = r.delete_key(r"HKLM\SOFTWARE\Sweep Test");
    let _ = Command::new("sc.exe").args(["delete", "SweepRustAppSvc"]).output();
    assert!(done.failed.is_empty() && find().is_none() && !link.exists() && r.value(RUN, "SweepRustApp").is_none());
}
