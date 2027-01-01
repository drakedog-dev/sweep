//! Removing programs whole.
//!
//! 1. The program's own uninstaller does its work, and Sweep waits for it and for the helpers it starts ([`run`]). One
//!    that has stopped is noticed ([`watch`]) and can be ended; the program is then closed ([`close_by_force`]) and goes
//!    without it. A game that only its launcher can remove is waited for until it is gone.
//! 2. What it left behind is looked for by the program's folder and name ([`leftovers::of`]).
//! 3. What the user ticked goes away and can come back: files to quarantine, everything else is saved first ([`remove`]).
//!
//! Traces of programs that are long gone are found without a program to start from ([`leftovers::of_gone`]).

pub mod leftovers;
pub(crate) mod names;
pub mod remove;
pub mod watch;

use std::io;
use std::path::Path;
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use regex_lite::Regex;
use serde::Serialize;

use self::watch::{Control, Family, Patience};
use crate::host::{self, Host};
use crate::programs::Program;
use crate::regclean::program_of;
use crate::registry::Registry;
use crate::sys::{self, Process};
use crate::{Ctx, Env, Job, games};

/// An uninstaller with a window waits for the user, but not for ever.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

/// Windows still lists the program.
pub fn is_listed(reg: &impl Registry, program: &Program) -> bool {
    reg.key_exists(&program.key)
}

/// Its programs that are running now.
pub fn running(env: &Env, program: &Program) -> Vec<Process> {
    let home = names::own_home(env, program);
    if home.is_empty() {
        return Vec::new();
    }
    let mut out = sys::processes();
    out.retain(|p| names::is_inside(&p.path, home));
    out
}

/// Programs out of `all` that live in the folder of this one: games in the folder of Steam. Its uninstaller may take them along.
pub fn living_inside<'a>(env: &Env, program: &Program, all: &'a [Program]) -> Vec<&'a Program> {
    let home = names::own_home(env, program);
    let inside = |p: &&Program| {
        p.key != program.key && names::is_inside(&p.location, home) && !names::is_inside(home, &p.location)
    };
    all.iter().filter(inside).collect()
}

/// Ask its windows to close; what is still there a few seconds later is ended.
pub fn close(env: &Env, program: &Program) {
    let found = running(env, program);
    if found.is_empty() {
        return;
    }
    sys::close_windows(&found.iter().map(|p| p.id).collect::<Vec<_>>());
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end && !running(env, program).is_empty() {
        sleep(Duration::from_millis(250));
    }
    for p in running(env, program) {
        let _ = sys::end_process(p.id);
    }
}

/// Close a program that may hang, or whose service starts it again and again: its services are stopped first, then every
/// process from its folder is ended. Returns the names of those that are still there.
pub fn close_by_force(ctx: &Ctx, reg: &impl Registry, host: &impl Host, program: &Program) -> Vec<String> {
    for service in leftovers::services_of(&ctx.env, reg, program) {
        if let Err(e) = host.stop_service(&service) {
            ctx.log(&format!("uninstall {}: service {service}: {e}", program.name));
        }
    }
    close(&ctx.env, program);
    for _ in 0..4 {
        let left = running(&ctx.env, program);
        if left.is_empty() {
            return Vec::new();
        }
        for p in left {
            if let Err(e) = sys::end_process(p.id) {
                ctx.log(&format!("uninstall {}: {} is not ended: {e}", program.name, p.name));
            }
        }
        sleep(Duration::from_millis(400));
    }
    running(&ctx.env, program).into_iter().map(|p| p.name).collect()
}

static GUID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[0-9A-Fa-f\-]{36}\}").expect("a valid pattern"));
static INNO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)unins\d{3}\.exe").expect("a valid pattern"));

/// The command that removes the program, `quiet` without its windows where it knows how. `None`: it has no uninstaller.
fn command(program: &Program, quiet: bool) -> Option<String> {
    if program.msi {
        let found = GUID.find(&program.uninstall).or_else(|| GUID.find(&program.key));
        if let Some(guid) = found {
            return Some(format!("msiexec.exe /x {}{}", guid.as_str(), if quiet { " /qn /norestart" } else { "" }));
        }
    }
    let own = quoted(&sys::expand_vars(&program.uninstall));
    let silent = quoted(&sys::expand_vars(&program.quiet_uninstall));
    let command = match (quiet, own.is_empty(), silent.is_empty()) {
        (true, _, false) | (false, true, false) => silent,
        (true, false, true) if INNO.is_match(&own) => own + " /VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
        _ => own,
    };
    (!command.is_empty()).then_some(command)
}

/// Many programs write their path with spaces and without quotes. Windows would then try `C:\Program.exe` first.
fn quoted(command: &str) -> String {
    let command = command.trim();
    let program = program_of(command);
    match command.get(program.len()..) {
        Some(rest) if !command.starts_with('"') && program.contains(' ') && Path::new(&program).is_file() => {
            format!("\"{program}\"{rest}")
        }
        _ => command.to_string(),
    }
}

/// How the program's own uninstaller ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Ended {
    pub code: Option<u32>,
    /// Windows still lists the program: the uninstaller was cancelled or did not work.
    pub still_listed: bool,
    /// Sweep has ended it, because the user wanted it or because it had stopped without a window.
    pub by_force: bool,
}

/// Start the program's own uninstaller and wait for it and its helpers. Cancelling `job` ends only the waiting; `watch`
/// can end the uninstaller. `news` is called when the uninstaller stops answering and when it answers again.
pub fn run(
    ctx: &Ctx,
    reg: &impl Registry,
    program: &Program,
    quiet: bool,
    job: &Job,
    watch: &Control,
    news: &dyn Fn(),
) -> io::Result<Ended> {
    let command = command(program, quiet).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no uninstaller"))?;
    if games::removed_by_launcher(program) {
        return ask_launcher(ctx, reg, program, &command, job, watch);
    }
    let before = sys::now();
    let started =
        sys::start(&command).inspect_err(|e| ctx.log(&format!("uninstall {}: {command}: {e}", program.name)))?;
    let (temp, home) = (ctx.env.temp.to_string_lossy(), names::own_home(&ctx.env, program));
    let end = Instant::now() + PATIENCE;
    let (mut code, mut by_force) = (None, false);
    let mut family = Family::of(started.id(), before.saturating_sub(ONE_SECOND));
    let mut patience = Patience::new(Instant::now());
    watch.set_stuck(false);
    while Instant::now() < end && !job.cancelled() {
        code = code.or_else(|| started.exit_code());
        let all = sys::processes();
        family.grow(&all);
        let is_ours = |p: &Process| is_helper(p, before, &temp, home);
        if code.is_some() && !all.iter().any(is_ours) {
            break;
        }
        // Windows Installer works in a service of its own, which may have been there before
        let works =
            |p: &&Process| family.has(p.id) || is_ours(p) || program.msi && p.name.eq_ignore_ascii_case("msiexec.exe");
        let ids: Vec<u32> = all.iter().filter(works).map(|p| p.id).collect();
        let stuck = patience.is_over(Instant::now(), sys::pulse(&ids));
        if watch.set_stuck(stuck) {
            ctx.log(&format!("uninstall {}: {}", program.name, if stuck { "no answer" } else { "it goes on" }));
            news();
        }
        if watch.is_ending() || quiet && stuck {
            by_force = true;
            end_family(ctx, program, &family, &all);
            break;
        }
        sleep(Duration::from_millis(500));
    }
    watch.set_stuck(false);
    // The entry sometimes goes a moment after the uninstaller
    let grace = Instant::now() + Duration::from_secs(3);
    while is_listed(reg, program) && Instant::now() < grace && !job.cancelled() {
        sleep(Duration::from_millis(250));
    }
    let ended = Ended { code, still_listed: is_listed(reg, program), by_force };
    ctx.log(&format!("uninstall {}: {command}: {ended:?}", program.name));
    Ok(ended)
}

/// The command only tells Steam or another launcher what to remove. Its process says nothing about the work: it ends at once
/// when the launcher was running already, and otherwise it goes on for the whole day. So the game itself is watched.
fn ask_launcher(
    ctx: &Ctx,
    reg: &impl Registry,
    program: &Program,
    command: &str,
    job: &Job,
    watch: &Control,
) -> io::Result<Ended> {
    let starts = program_of(command);
    let arguments = command.trim_start_matches('"').get(starts.len()..).unwrap_or_default().trim_start_matches('"');
    if let Err(e) = host::start_for_user(&starts, arguments.trim()) {
        ctx.log(&format!("uninstall {}: {command}: not as the user: {e}", program.name));
        sys::start(command).inspect_err(|e| ctx.log(&format!("uninstall {}: {command}: {e}", program.name)))?;
    }
    let home = Path::new(&program.location);
    let had_home = !program.location.is_empty() && home.is_dir();
    let is_gone = || !is_listed(reg, program) || had_home && !home.exists();
    let (end, mut by_force) = (Instant::now() + PATIENCE, false);
    while !is_gone() && Instant::now() < end && !job.cancelled() && !by_force {
        by_force = watch.is_ending();
        sleep(Duration::from_millis(500));
    }
    let ended = Ended { code: None, still_listed: !is_gone(), by_force };
    ctx.log(&format!("uninstall {}: {command}: {ended:?}", program.name));
    Ok(ended)
}

const ONE_SECOND: u64 = 10_000_000;

fn end_family(ctx: &Ctx, program: &Program, family: &Family, all: &[Process]) {
    let own = program_of(&program.uninstall);
    let own = Path::new(&own).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let ending = family.to_end(all, &ctx.env, &[names::own_home(&ctx.env, program), &own]);
    let names: Vec<&str> = ending.iter().map(|p| p.name.as_str()).collect();
    ctx.log(&format!("uninstall {}: ended by Sweep: {}", program.name, names.join(", ")));
    for p in &ending {
        let _ = sys::end_process(p.id);
    }
    if program.msi {
        // Otherwise it goes on by itself, or takes its half of the work back
        if let Err(e) = sys::stop_service("msiserver") {
            ctx.log(&format!("uninstall {}: Windows Installer: {e}", program.name));
        }
    }
}

/// Uninstallers copy themselves to the Temp folder and go on from there, so the first program ends long before the work.
fn is_helper(p: &Process, since: u64, temp: &str, location: &str) -> bool {
    static NAMES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(au_|un_?a?\.|_iu|unins|uninst|setup|msiexec)").expect("a valid pattern"));
    p.started + ONE_SECOND >= since
        && (NAMES.is_match(&p.name) || names::is_inside(&p.path, temp) || names::is_inside(&p.path, location))
}

/// One program out of several removed together.
#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub program: Program,
    pub ended: Option<Ended>,
    /// Why the uninstaller did not even start.
    pub error: String,
}

impl Outcome {
    pub fn is_gone(&self) -> bool {
        self.ended.is_some_and(|e| !e.still_listed)
    }
}

/// Remove several programs one after another, without windows where they know how. Running copies are closed first.
/// Stopping the job lets the current program finish, `watch` ends its uninstaller, and the next one has its turn. What
/// they left behind is searched afterwards, for all together.
pub fn run_all(ctx: &Ctx, reg: &impl Registry, programs: &[Program], job: &Job, watch: &Control) -> Vec<Outcome> {
    let mut out = Vec::new();
    for (n, program) in programs.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        job.step(&program.name, n as u64, programs.len() as u64);
        close(&ctx.env, program);
        watch.is_ending(); // a press that came a moment too late was meant for the one before
        // its own job: "stop" means "after this one", never in the middle of an uninstaller
        let again = || job.step(&program.name, n as u64, programs.len() as u64);
        let ended = run(ctx, reg, program, true, &Job::silent(), watch, &again);
        let error = ended.as_ref().err().map(io::Error::to_string).unwrap_or_default();
        out.push(Outcome { program: program.clone(), ended: ended.ok(), error });
    }
    job.step("", out.len() as u64, programs.len() as u64);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        let p = |uninstall: &str, quiet: &str, msi| Program {
            uninstall: uninstall.into(),
            quiet_uninstall: quiet.into(),
            msi,
            ..Program::default()
        };
        let guid = "{12345678-1234-1234-1234-123456789ABC}";
        let msi = p(&format!("MsiExec.exe /I{guid}"), "", true);
        assert_eq!(command(&msi, false).unwrap(), format!("msiexec.exe /x {guid}"));
        assert_eq!(command(&msi, true).unwrap(), format!("msiexec.exe /x {guid} /qn /norestart"));
        let inno = p(r#""C:\App\unins000.exe""#, "", false);
        assert_eq!(command(&inno, false).unwrap(), r#""C:\App\unins000.exe""#);
        assert!(command(&inno, true).unwrap().ends_with("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"));
        let both = p(r"C:\u.exe", r"C:\u.exe /S", false);
        assert_eq!(command(&both, false).unwrap(), r"C:\u.exe");
        assert_eq!(command(&both, true).unwrap(), r"C:\u.exe /S");
        assert_eq!(command(&p("", "x /S", false), false).unwrap(), "x /S");
        assert_eq!(
            command(&p("own.exe", "", false), true).unwrap(),
            "own.exe",
            "with its window: it knows no other way"
        );
        assert_eq!(command(&p("", "", false), true), None);
    }

    #[test]
    fn games_in_the_folder_of_their_launcher() {
        let p = |name: &str, location: &str| Program {
            key: name.into(),
            name: name.into(),
            location: location.into(),
            ..Program::default()
        };
        let all = [
            p("Steam", r"C:\Program Files (x86)\Steam"),
            p("Portal 2", r"C:\Program Files (x86)\Steam\steamapps\common\Portal 2"),
            p("Another", r"D:\SteamLibrary\steamapps\common\Another"),
            p("Steam tools", r"C:\Program Files (x86)\Steam\"),
            p("Nowhere", ""),
            p("Bad", r"C:\Program Files (x86)"),
        ];
        let names = |of: &Program| -> Vec<String> {
            living_inside(&Env::default(), of, &all).iter().map(|p| p.name.clone()).collect()
        };
        assert_eq!(names(&all[0]), ["Portal 2"]);
        assert!(names(&all[1]).is_empty() && names(&all[4]).is_empty());
        assert!(names(&all[5]).is_empty(), "a folder that is not its own says nothing");
    }

    #[test]
    fn a_path_with_spaces_gets_its_quotes() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("My App");
        std::fs::create_dir(&file).unwrap();
        let file = file.join("remove.exe");
        std::fs::write(&file, "").unwrap();
        let path = file.to_string_lossy();
        assert_eq!(quoted(&format!("{path} /x a")), format!("\"{path}\" /x a"));
        assert_eq!(quoted(&format!("\"{path}\" /x")), format!("\"{path}\" /x"));
        assert_eq!(quoted(r"C:\no such\app.exe /x"), r"C:\no such\app.exe /x");
    }

    #[test]
    fn helpers_of_an_uninstaller() {
        let p = |name: &str, path: &str, started| Process {
            id: 1,
            name: name.into(),
            path: path.into(),
            started,
            parent: 0,
        };
        let since = 100_000_000;
        let is = |p: &Process| is_helper(p, since, r"C:\Temp", r"C:\App");
        assert!(is(&p("Au_.exe", r"C:\x\Au_.exe", since)) && is(&p("_iu14D2N.tmp", r"C:\Temp\_iu14D2N.tmp", since)));
        assert!(is(&p("helper.exe", r"C:\App\helper.exe", since)) && is(&p("un.exe", r"C:\x\un.exe", since)));
        assert!(!is(&p("Au_.exe", r"C:\Temp\Au_.exe", since - 50_000_000)), "it ran before");
        assert!(!is(&p("chrome.exe", r"C:\Chrome\chrome.exe", since)), "a page asking why you leave is not work");
        assert!(!is(&p("unity.exe", r"C:\Unity\unity.exe", since)));
    }
}
