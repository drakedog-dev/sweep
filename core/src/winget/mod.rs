//! Program updates and installs through winget, the package manager that ships with Windows 10 and 11.
//!
//! Every package in its catalogue points to the vendor's own download address and carries the SHA-256 of the
//! installer; winget refuses to run a file whose hash differs. Sweep lists what is out of date, checks that the
//! catalogue entry really is the installed program, and updates or installs only what the user picked.

pub mod identity;
pub mod parse;
pub mod progress;
pub mod reason;
pub mod screen;
pub mod source;
pub mod updates;
pub mod user;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parse::SOURCE;

use crate::sys::{self, Drawn};
use crate::{Ctx, fsx};

const MINUTE: Duration = Duration::from_secs(60);
const COMMON: [&str; 2] = ["--accept-source-agreements", "--disable-interactivity"];
/// Flags younger than the winget an old Windows 10 may still have. An unknown flag makes winget print its help and
/// stop, which would look like "no updates".
const YOUNG_FLAGS: [(&str, [u32; 2]); 1] = [("--disable-interactivity", [1, 4])];
/// Below this, the interface suggests updating App Installer from Microsoft Store.
const OLD: [u32; 2] = [1, 6];

/// How a winget command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The exit code; for winget it is an HRESULT.
    Exit(u32),
    TimedOut,
    NotStarted,
}

impl End {
    /// Its catalogue cannot be opened: the data is missing or damaged. Common after an interrupted update; every
    /// check, search and install fails until it is repaired.
    fn source_broken(self) -> bool {
        matches!(self, End::Exit(0x8A15_000A | 0x8A15_000B | 0x8A15_000F))
    }
}

#[derive(Clone, Debug)]
pub struct Output {
    pub end: End,
    pub text: String,
    /// Drawn in a pseudo console, not printed to a pipe.
    pub drawn: bool,
}

impl Output {
    pub fn lines(&self) -> Vec<String> {
        if self.drawn { screen::draw(&self.text, screen::COLS, screen::ROWS) } else { screen::lines(&self.text) }
    }

    /// The end of what it said, for the log.
    fn tail(&self) -> String {
        let lines = self.lines();
        let text = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" | ");
        let skip = text.chars().count().saturating_sub(300);
        text.chars().skip(skip).collect()
    }
}

type OnText<'a> = &'a mut (dyn FnMut(&str) + Send);

/// Runs winget. Tests put an actor in its place.
pub trait Runner: Send + Sync {
    fn run(&self, args: &[&str], timeout: Duration, on_text: OnText) -> Output;
    /// Register again the catalogue package Windows already has.
    fn register_source(&self) -> String;
}

struct RealRunner {
    exe: PathBuf,
}

impl Runner for RealRunner {
    fn run(&self, args: &[&str], timeout: Duration, on_text: OnText) -> Output {
        let exe = self.exe.to_string_lossy();
        let line = sys::command_line(&[&[exe.as_ref()], args].concat());
        let mut text = String::new();
        let size = (screen::COLS as i16, screen::ROWS as i16);
        let mut take = |t: &str| {
            text.push_str(t);
            on_text(t);
        };
        match sys::console(&line, size, timeout, &mut take) {
            Ok(Drawn::Exit(code)) => return Output { end: End::Exit(code), text, drawn: true },
            Ok(Drawn::TimedOut) => return Output { end: End::TimedOut, text, drawn: true },
            Err(_) => {} // no pseudo console on this Windows: a plain pipe, without live progress
        }
        let mut command = sys::hidden(&exe);
        command.args(args);
        let end = match sys::capture(command, timeout, &mut take) {
            Ok(Some(code)) => End::Exit(code as u32),
            Ok(None) => End::TimedOut,
            Err(_) => End::NotStarted,
        };
        Output { end, text, drawn: false }
    }

    fn register_source(&self) -> String {
        const SCRIPT: &str = r#"
$p = Get-AppxPackage -AllUsers -Name Microsoft.Winget.Source -ErrorAction SilentlyContinue | Sort-Object { [version]$_.Version } | Select-Object -Last 1
$m = if ($p) { Join-Path $p.InstallLocation 'AppxManifest.xml' } else {
  Get-ChildItem "$env:ProgramFiles\WindowsApps\Microsoft.Winget.Source_*_neutral__8wekyb3d8bbwe\AppxManifest.xml" -ErrorAction SilentlyContinue |
    Select-Object -Last 1 -ExpandProperty FullName }
if (-not $m -or -not (Test-Path $m)) { 'no package on this PC'; return }
try { Add-AppxPackage -DisableDevelopmentMode -Register $m -ErrorAction Stop; "registered $m" } catch { "failed: $($_.Exception.Message)" }"#;
        sys::powershell(SCRIPT, 3 * MINUTE).unwrap_or_else(|e| e.to_string())
    }
}

/// winget on this PC.
pub struct Winget {
    ctx: Ctx,
    runner: Box<dyn Runner>,
    /// `[1, 9, 25200]`; empty when unknown.
    pub version: Vec<u32>,
    /// When the catalogue was last repaired and whether that helped.
    repaired: Mutex<Option<(Instant, bool)>>,
}

impl Winget {
    /// `None` when App Installer, which brings winget, is not on this PC.
    pub fn find(ctx: &Ctx) -> Option<Self> {
        let exe = find_exe(ctx)?;
        let mut said = String::new();
        let mut command = sys::hidden(&exe.to_string_lossy());
        command.arg("--version");
        let _ = sys::capture(command, MINUTE / 2, &mut |t| said.push_str(t));
        let version = version_in(&said);
        ctx.log(&format!("winget {version:?} at {}", exe.display()));
        Some(Self::with_runner(ctx, Box::new(RealRunner { exe }), version))
    }

    pub fn with_runner(ctx: &Ctx, runner: Box<dyn Runner>, version: Vec<u32>) -> Self {
        Self { ctx: ctx.clone(), runner, version, repaired: Mutex::new(None) }
    }

    pub fn is_old(&self) -> bool {
        !self.version.is_empty() && self.version.as_slice() < OLD.as_slice()
    }

    /// The command with the usual flags, without those this winget does not know.
    fn args<'a>(&self, args: &[&'a str]) -> Vec<&'a str> {
        let known = |a: &&str| {
            let since = YOUNG_FLAGS.iter().find(|(flag, _)| flag == a).map(|(_, since)| since.as_slice());
            self.version.is_empty() || since.is_none_or(|since| self.version.as_slice() >= since)
        };
        args.iter().copied().chain(COMMON).filter(known).collect()
    }

    /// Run a command; when the catalogue turns out to be broken, repair it and run the command once more.
    pub fn run(&self, args: &[&str], timeout: Duration, on_text: OnText) -> Output {
        let args = self.args(args);
        let out = self.runner.run(&args, timeout, on_text);
        if out.end.source_broken() && self.repair_source() {
            return self.runner.run(&args, timeout, on_text);
        }
        out
    }

    fn ask(&self, args: &[&str], timeout: Duration) -> Output {
        self.run(args, timeout, &mut |_| {})
    }

    /// Repair the catalogue, the gentlest step first, and say whether it works now. Catalogues the user added are
    /// never touched. Tried at most once in 10 minutes.
    fn repair_source(&self) -> bool {
        let mut last = self.repaired.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((when, ok)) = *last
            && when.elapsed() < 10 * MINUTE
        {
            return ok;
        }
        self.ctx.log("winget: the catalogue cannot be opened, repairing it");
        let run = |args: &[&str]| {
            let out = self.runner.run(args, 5 * MINUTE, &mut |_| {});
            format!("{:?}", out.end)
        };
        let steps: [(&str, &dyn Fn() -> String); 3] = [
            ("source update", &|| run(&["source", "update", "--name", SOURCE])),
            ("register the source package", &|| self.runner.register_source()),
            ("source reset", &|| run(&["source", "reset", "--name", SOURCE, "--force"])),
        ];
        let mut ok = false;
        for (name, step) in steps {
            let said = step();
            let probe = self.args(&["search", "--id", "7zip.7zip", "--exact", "--source", SOURCE]);
            let end = self.runner.run(&probe, 3 * MINUTE, &mut |_| {}).end;
            ok = matches!(end, End::Exit(_)) && !end.source_broken();
            self.ctx
                .log(&format!("winget: {name}: {said}; the catalogue {}", if ok { "works" } else { "still fails" }));
            if ok {
                break;
            }
        }
        *last = Some((Instant::now(), ok));
        ok
    }

    /// Ids and versions of everything winget recognises as installed.
    pub fn installed_ids(&self) -> io::Result<Vec<(String, String)>> {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let file = std::env::temp_dir().join(format!("sweep-winget-{}-{number}.json", std::process::id()));
        self.ask(&["export", "-o", &file.to_string_lossy(), "--source", SOURCE, "--include-versions"], 5 * MINUTE);
        let text = fs::read_to_string(&file);
        fsx::remove(&file)?;
        let data: serde_json::Value = serde_json::from_str(&text?)?;
        let list = |v: &serde_json::Value, name: &str| v[name].as_array().cloned().unwrap_or_default();
        let text = |v: &serde_json::Value, name: &str| v[name].as_str().unwrap_or_default().to_string();
        Ok(list(&data, "Sources")
            .iter()
            .flat_map(|s| list(s, "Packages"))
            .map(|p| (text(&p, "PackageIdentifier"), text(&p, "Version")))
            .filter(|(id, _)| !id.is_empty())
            .collect())
    }

    /// The installed version winget sees; empty when it does not see the program.
    pub fn installed_version(&self, id: &str) -> String {
        parse::listed_version(&self.ask(&["list", "--id", id, "--exact"], 2 * MINUTE).lines(), id)
    }

    /// What the catalogue says about a package; empty when it is not there.
    pub fn show(&self, id: &str) -> parse::Package {
        let out = self.ask(&["show", "--id", id, "--exact", "--source", SOURCE], 2 * MINUTE);
        if out.end == End::Exit(0) { parse::show(&out.lines()) } else { parse::Package::default() }
    }

    /// Any program in the catalogue.
    pub fn search(&self, query: &str) -> Vec<parse::SearchRow> {
        let query: String = query.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        // A query that begins with a dash would be taken for a flag
        let query = query.trim_start_matches('-').trim();
        if query.is_empty() {
            return Vec::new();
        }
        let out = self.ask(&["search", query, "--source", SOURCE, "--count", "40"], 2 * MINUTE);
        let found = parse::search(&out.lines());
        self.ctx.log(&format!("winget search: {:?}, {} found", out.end, found.len()));
        found
    }
}

fn version_in(text: &str) -> Vec<u32> {
    let start = text.find(|c: char| c.is_ascii_digit()).unwrap_or(text.len());
    let number: String = text[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let parts: Vec<u32> = number.split('.').filter_map(|n| n.parse().ok()).collect();
    if parts.len() >= 2 { parts } else { Vec::new() }
}

/// The alias in WindowsApps exists for every user; the package folder is the fallback when Sweep was started with
/// the password of another account that never used winget.
fn find_exe(ctx: &Ctx) -> Option<PathBuf> {
    // the alias is not an ordinary file, so it is only asked whether something is there
    let there = |p: &PathBuf| fs::symlink_metadata(p).is_ok();
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path).map(|d| d.join("winget.exe")).filter(|p| p.is_absolute()).find(there)
    });
    let alias = || {
        Some(ctx.env.local_app_data.join(r"Microsoft\WindowsApps\winget.exe")).filter(|p| p.is_absolute() && there(p))
    };
    let package = || {
        let programs = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
        let version = |p: &Path| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let numbers = name.strip_prefix("Microsoft.DesktopAppInstaller_")?.split('_').next()?.to_string();
            Some(numbers.split('.').filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>())
        };
        fs::read_dir(Path::new(&programs).join("WindowsApps"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains("_x64__") && p.join("winget.exe").is_file())
            .filter_map(|p| Some((version(&p)?, p)))
            .max()
            .map(|(_, p)| p.join("winget.exe"))
    };
    on_path.or_else(alias).or_else(package)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Env;
    use std::sync::Arc;

    type Answer = dyn Fn(&[&str]) -> (End, String) + Send + Sync;

    /// Answers instead of winget and remembers what it was asked.
    pub struct Actor {
        pub calls: Arc<Mutex<Vec<String>>>,
        pub answer: Box<Answer>,
    }

    impl Runner for Actor {
        fn run(&self, args: &[&str], _: Duration, on_text: OnText) -> Output {
            self.calls.lock().unwrap().push(args.join(" "));
            let (end, text) = (self.answer)(args);
            on_text(&text);
            Output { end, text, drawn: false }
        }

        fn register_source(&self) -> String {
            self.calls.lock().unwrap().push("register".into());
            "no package on this PC".into()
        }
    }

    /// A winget that answers with `answer`, and the list of what it was asked.
    pub fn actor(
        answer: impl Fn(&[&str]) -> (End, String) + Send + Sync + 'static,
    ) -> (tempfile::TempDir, Winget, Arc<Mutex<Vec<String>>>) {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let actor = Actor { calls: calls.clone(), answer: Box::new(answer) };
        (t, Winget::with_runner(&ctx, Box::new(actor), vec![1, 9, 25200]), calls)
    }

    #[test]
    fn versions() {
        assert_eq!(version_in("v1.9.25200\r\n"), [1, 9, 25200]);
        assert_eq!(version_in("winget v1.12-preview"), [1, 12]);
        assert!(version_in("").is_empty() && version_in("v5").is_empty());
    }

    #[test]
    fn an_old_winget_does_not_get_young_flags() {
        let (_t, mut w, _) = actor(|_| (End::Exit(0), String::new()));
        assert_eq!(w.args(&["upgrade"]), ["upgrade", COMMON[0], COMMON[1]]);
        w.version = vec![1, 2, 10271];
        assert_eq!(w.args(&["upgrade"]), ["upgrade", COMMON[0]]);
        assert!(w.is_old());
        w.version = vec![];
        assert_eq!(w.args(&["upgrade"]).len(), 3, "unknown version: the flags stay");
        assert!(!w.is_old());
    }

    #[test]
    fn a_broken_catalogue_is_repaired_once() {
        let fixed = Arc::new(Mutex::new(false));
        let state = fixed.clone();
        let broken = End::Exit(0x8A15_000F);
        let (_t, w, calls) = actor(move |args| {
            let mut fixed = state.lock().unwrap();
            match args {
                ["source", "reset", ..] => {
                    *fixed = true;
                    (End::Exit(0), String::new())
                }
                ["source", ..] => (End::Exit(0), String::new()),
                _ => (if *fixed { End::Exit(0) } else { broken }, "ok".into()),
            }
        });
        let short = || -> Vec<String> {
            calls.lock().unwrap().drain(..).map(|c| c.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect()
        };
        assert_eq!(w.ask(&["upgrade"], MINUTE).end, End::Exit(0));
        let up = "upgrade --accept-source-agreements";
        assert_eq!(
            short(),
            [up, "source update", "search --id", "register", "search --id", "source reset", "search --id", up]
        );
        // broken again within 10 minutes: no second repair
        *fixed.lock().unwrap() = false;
        assert_eq!(w.ask(&["upgrade"], MINUTE).end, broken);
        assert_eq!(short(), [up, up]);
    }

    #[test]
    fn a_search_is_never_a_flag() {
        let (_t, w, calls) = actor(|_| (End::Exit(0), String::new()));
        assert!(w.search("   ").is_empty() && w.search(" -- ").is_empty());
        assert!(calls.lock().unwrap().is_empty());
        w.search("--source  evil\tword");
        assert!(calls.lock().unwrap()[0].starts_with("search source evil word --source winget"));
    }
}
