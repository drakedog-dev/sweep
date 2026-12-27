//! Removing programs whole.
//!
//! 1. The program's own uninstaller does its work, and Sweep waits for it and for the helpers it starts ([`run`]).
//! 2. What it left behind is looked for by the program's folder and name ([`leftovers::of`]).
//! 3. What the user ticked goes away and can come back: files to quarantine, everything else is saved first ([`remove`]).
//!
//! Traces of programs that are long gone are found without a program to start from ([`leftovers::of_gone`]).

pub mod leftovers;
mod names;
pub mod remove;

use std::io;
use std::path::Path;
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use regex_lite::Regex;
use serde::Serialize;

use crate::programs::Program;
use crate::regclean::program_of;
use crate::registry::Registry;
use crate::sys::{self, Process};
use crate::{Ctx, Job};

/// An uninstaller with a window waits for the user, but not for ever.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

/// Windows still lists the program.
pub fn is_listed(reg: &impl Registry, program: &Program) -> bool {
    reg.key_exists(&program.key)
}

/// Its programs that are running now.
pub fn running(program: &Program) -> Vec<Process> {
    let mut out = sys::processes();
    out.retain(|p| names::is_inside(&p.path, &program.location));
    out
}

/// Ask its windows to close; what is still there a few seconds later is ended.
pub fn close(program: &Program) {
    let found = running(program);
    if found.is_empty() {
        return;
    }
    sys::close_windows(&found.iter().map(|p| p.id).collect::<Vec<_>>());
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end && !running(program).is_empty() {
        sleep(Duration::from_millis(250));
    }
    for p in running(program) {
        let _ = sys::end_process(p.id);
    }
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
}

/// Start the program's own uninstaller and wait for it and its helpers.
pub fn run(ctx: &Ctx, reg: &impl Registry, program: &Program, quiet: bool, job: &Job) -> io::Result<Ended> {
    let command = command(program, quiet).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no uninstaller"))?;
    let before = sys::now();
    let started =
        sys::start(&command).inspect_err(|e| ctx.log(&format!("uninstall {}: {command}: {e}", program.name)))?;
    let temp = ctx.env.temp.to_string_lossy();
    let end = Instant::now() + PATIENCE;
    let mut code = None;
    while Instant::now() < end && !job.cancelled() {
        code = code.or_else(|| started.exit_code());
        if code.is_some() && !sys::processes().iter().any(|p| is_helper(p, before, &temp, &program.location)) {
            break;
        }
        sleep(Duration::from_millis(500));
    }
    // The entry sometimes goes a moment after the uninstaller
    let grace = Instant::now() + Duration::from_secs(3);
    while is_listed(reg, program) && Instant::now() < grace && !job.cancelled() {
        sleep(Duration::from_millis(250));
    }
    let ended = Ended { code, still_listed: is_listed(reg, program) };
    ctx.log(&format!("uninstall {}: {command}: {ended:?}", program.name));
    Ok(ended)
}

/// Uninstallers copy themselves to the Temp folder and go on from there, so the first program ends long before the work.
fn is_helper(p: &Process, since: u64, temp: &str, location: &str) -> bool {
    static NAMES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(au_|un_?a?\.|_iu|unins|uninst|setup|msiexec)").expect("a valid pattern"));
    let one_second = 10_000_000;
    p.started + one_second >= since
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
/// Stopping the job lets the current program finish. What they left behind is searched afterwards, for all together.
pub fn run_all(ctx: &Ctx, reg: &impl Registry, programs: &[Program], job: &Job) -> Vec<Outcome> {
    let mut out = Vec::new();
    for (n, program) in programs.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        job.step(&program.name, n as u64, programs.len() as u64);
        close(program);
        // its own job: "stop" means "after this one", never in the middle of an uninstaller
        let ended = run(ctx, reg, program, true, &Job::silent());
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
        let p = |name: &str, path: &str, started| Process { id: 1, name: name.into(), path: path.into(), started };
        let since = 100_000_000;
        let is = |p: &Process| is_helper(p, since, r"C:\Temp", r"C:\App");
        assert!(is(&p("Au_.exe", r"C:\x\Au_.exe", since)) && is(&p("_iu14D2N.tmp", r"C:\Temp\_iu14D2N.tmp", since)));
        assert!(is(&p("helper.exe", r"C:\App\helper.exe", since)) && is(&p("un.exe", r"C:\x\un.exe", since)));
        assert!(!is(&p("Au_.exe", r"C:\Temp\Au_.exe", since - 50_000_000)), "it ran before");
        assert!(!is(&p("chrome.exe", r"C:\Chrome\chrome.exe", since)), "a page asking why you leave is not work");
        assert!(!is(&p("unity.exe", r"C:\Unity\unity.exe", since)));
    }
}
