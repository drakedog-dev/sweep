//! What can be updated, and updating or installing one program.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::identity;
use super::parse::{self, Package, SOURCE, UpgradeRow};
use super::progress::{Phase, Progress, State};
use super::reason::{self, Reason};
use super::source::{self, Doubt, Proof};
use super::{End, MINUTE, Output, Winget};
use crate::Job;
use crate::programs::{Program, StoreApp};

/// A program with a newer version in the catalogue.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Update {
    pub id: String,
    /// "7-Zip" rather than the installed entry "7-Zip 26.04 (x64)".
    pub title: String,
    /// The version winget sees; it may be "< 3.14.7".
    pub version: String,
    /// The version to show: Windows knows the real number when winget does not.
    pub current: String,
    pub available: String,
    pub package: Package,
    /// Where it is downloaded from.
    pub host: String,
    /// Its entry in Windows' list of programs.
    pub program: Option<Program>,
    /// Its package from Microsoft Store.
    pub store: Option<StoreApp>,
    /// Why this is surely the right update from its maker, or why Sweep leaves it alone. One of the two is there.
    pub proof: Option<Proof>,
    pub doubt: Option<Doubt>,
    pub installed_name: String,
    pub installed_owner: String,
    pub catalogue_owner: String,
    /// Open right now: its installer may not be able to replace it.
    pub running: bool,
}

/// Why there is no list. An empty list means something else: everything is up to date.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScanError {
    pub reason: Reason,
    pub code: u32,
    pub said: String,
}

/// What `winget upgrade` gave no list for, or `None` when an empty list really means "nothing to update".
fn list_failed(out: &Output, lines: &[String], rows: &[UpgradeRow]) -> Option<ScanError> {
    if !rows.is_empty() {
        return None;
    }
    let table = parse::has_table(lines);
    let nothing = matches!(out.end, End::Exit(0 | reason::NOT_FOUND | reason::NOT_APPLICABLE));
    if nothing && !table {
        return None;
    }
    let is_bar = |l: &str| l.chars().all(|c| " -\\|/█▒▓░.%0123456789KMGBkmgb".contains(c));
    let mut said = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty() && !is_bar(l));
    let first = said.clone().next().unwrap_or("no answer");
    let words = ["error", "failed", "not recognized", "ошибк", "не удалось", "не распознан", "0x8a15"];
    let message = said.find(|l| words.iter().any(|w| l.to_lowercase().contains(w))).unwrap_or(first);
    let message = if table { "unreadable table" } else { message };
    let code = if let End::Exit(code) = out.end { code } else { 0 };
    Some(ScanError {
        reason: reason::of(out.end).filter(|r| !r.is_success() && *r != Reason::NotFound).unwrap_or(Reason::Code),
        code,
        said: message.chars().take(200).collect(),
    })
}

/// What the scan needs to know about this PC. The caller reads it, so tests can make it up.
#[derive(Default)]
pub struct Around {
    pub programs: Vec<Program>,
    pub store_apps: Vec<StoreApp>,
    /// Full paths of running programs, lower case.
    pub running: Vec<String>,
}

impl Around {
    pub fn this_pc(reg: &impl crate::registry::Registry) -> Self {
        Self {
            programs: crate::programs::installed(reg),
            store_apps: crate::programs::store_apps(crate::sys::store_packages()),
            running: crate::sys::process_paths(),
        }
    }
}

/// How an update or an install ended.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Done {
    pub ok: bool,
    /// `None` when everything is simply fine.
    pub reason: Option<Reason>,
    pub code: u32,
    /// The version after it; empty when unknown.
    pub after: String,
    /// The new version was installed over the old one, because winget could not pick the installed program.
    pub over: bool,
}

/// What to update and what is known about it.
pub struct Upgrade<'a> {
    pub id: &'a str,
    pub before: &'a str,
    pub target: &'a str,
    /// An MSIX package is not replaced while it is open: Windows switches to the new version when it is closed.
    pub msix: bool,
    /// The program that is replaced: the catalogue is asked once more whether it means this one.
    pub program: Option<&'a Program>,
    /// Is the program still on this PC? One removed meanwhile is never installed again.
    pub still_there: &'a dyn Fn() -> bool,
    /// A Sweep program that can act as the helper for installers that refuse administrator rights.
    pub helper: Option<&'a Path>,
}

type Sink<'a> = dyn FnMut(State) + Send + 'a;

impl Winget {
    /// Installed programs that have a newer version. Changes nothing.
    pub fn updates(&self, around: &Around, job: &Job) -> Result<Vec<Update>, ScanError> {
        let start = Instant::now();
        job.step("list", 0, 0);
        let out = self.ask(&["upgrade", "--source", SOURCE], 5 * MINUTE);
        let lines = out.lines();
        let rows = parse::upgrades(&lines);
        self.ctx.log(&format!("updates: {:?}, {} rows, {:.0} s", out.end, rows.len(), start.elapsed().as_secs_f32()));
        if let Some(e) = list_failed(&out, &lines, &rows) {
            self.ctx.log(&format!("updates: no list: {:?} {:#x} {}", e.reason, e.code, e.said));
            return Err(e);
        }
        let rows = self.with_full_ids(rows);
        let packages = self.details(&rows, job);
        job.step("match", rows.len() as u64, rows.len() as u64);
        let mut all: Vec<Update> =
            rows.into_iter().zip(packages).map(|(row, package)| describe(row, package, around)).collect();
        all.retain(|u| {
            // winget offers some programs for ever, because it cannot read which version is there
            let known = u.program.as_ref().filter(|_| is_unclear(&u.version));
            let newer = known.is_none_or(|p| source::is_newer(&u.available, &p.version));
            if !newer {
                self.ctx
                    .log(&format!("updates: {} {} is there already, {} is not newer", u.id, u.current, u.available));
            }
            newer
        });
        for u in &all {
            if let Some(doubt) = u.doubt {
                self.ctx.log(&format!("updates: {} from {} is left alone: {doubt:?}", u.id, u.host));
            }
        }
        all.sort_by_key(|u| u.doubt.is_some()); // what can be done stands first
        Ok(all)
    }

    /// A narrow console shortens long ids with "…"; the full ones are in the export.
    fn with_full_ids(&self, mut rows: Vec<UpgradeRow>) -> Vec<UpgradeRow> {
        if rows.iter().any(|r| parse::shortened(&r.id)) {
            let full = self.installed_ids().unwrap_or_default();
            for r in rows.iter_mut().filter(|r| parse::shortened(&r.id)) {
                let start = r.id.trim_end_matches(['…', '.']);
                let mut fits = full.iter().filter(|(id, _)| id.starts_with(start));
                r.id = match (fits.next(), fits.next()) {
                    (Some((id, _)), None) => id.clone(),
                    _ => {
                        self.ctx.log(&format!("updates: cannot tell which program {} is", r.id));
                        String::new()
                    }
                };
            }
            rows.retain(|r| !r.id.is_empty());
        }
        rows
    }

    /// The catalogue card of every row, four at a time.
    fn details(&self, rows: &[UpgradeRow], job: &Job) -> Vec<Package> {
        let total = rows.len() as u64;
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let cards = Mutex::new(vec![Package::default(); rows.len()]);
        job.step("details", 0, total);
        std::thread::scope(|threads| {
            for _ in 0..rows.len().min(4) {
                threads.spawn(|| {
                    while !job.cancelled() {
                        let n = next.fetch_add(1, Ordering::SeqCst);
                        let Some(row) = rows.get(n) else { break };
                        let card = self.show(&row.id);
                        cards.lock().unwrap_or_else(|e| e.into_inner())[n] = card;
                        job.step("details", done.fetch_add(1, Ordering::SeqCst) as u64 + 1, total);
                    }
                });
            }
        });
        let mut cards = cards.into_inner().unwrap_or_else(|e| e.into_inner());
        // Parallel calls sometimes trip over each other: one quiet retry
        for (card, row) in cards.iter_mut().zip(rows) {
            if card.installer.is_empty() && !job.cancelled() {
                *card = self.show(&row.id);
            }
        }
        cards
    }

    /// Download the new version from the vendor, check it and install it silently.
    ///
    /// The installed version is read again afterwards, so "updated" is never claimed for a version that did not change.
    pub fn upgrade(&self, what: &Upgrade, sink: &mut Sink) -> Done {
        let version = match self.proven(what.id, |card| source::may_update(what.id, &card.version, what.program, card))
        {
            Ok(version) => version,
            Err(done) => return done,
        };
        let mut out = self.package("upgrade", what.id, &version, what.helper, sink);
        let mut over = false;
        // winget listed the program a minute ago but cannot pick it now, or says there is nothing for it although the
        // catalogue has a newer version. Its installer does the same thing when it is simply run over the old version
        let lost = out.end == End::Exit(reason::NOT_FOUND);
        let refused = out.end == End::Exit(reason::NOT_APPLICABLE) && !what.target.is_empty() && {
            let now = self.installed_version(what.id);
            !now.is_empty() && now != what.target && !now.starts_with(['<', '>'])
        };
        if (lost || refused) && (what.still_there)() {
            self.ctx.log(&format!("updates: {}: installing over the old version", what.id));
            out = self.package("install", what.id, &version, what.helper, sink);
            over = true;
        }
        let mut reason = reason::of(out.end);
        let ok = reason.is_none_or(Reason::is_success);
        let after = if ok && reason != Some(Reason::Reboot) { self.installed_version(what.id) } else { String::new() };
        let known = !what.before.is_empty() && !what.before.starts_with(['<', '>']);
        if reason.is_none() && known && after == what.before {
            reason = Some(if what.msix { Reason::RestartApp } else { Reason::NoChange });
        }
        self.ctx.log(&format!("updates: {} {} -> {after}, {reason:?}, over: {over}", what.id, what.before));
        Done { ok, reason, code: code(out.end), after, over }
    }

    /// Install a program from the catalogue.
    pub fn install(&self, id: &str, helper: Option<&Path>, sink: &mut Sink) -> Done {
        let version = match self.proven(id, |card| source::may_install(id, card)) {
            Ok(version) => version,
            Err(done) => return done,
        };
        let out = self.package("install", id, &version, helper, sink);
        let reason = reason::of(out.end).map(|r| if r == Reason::UpToDate { Reason::Already } else { r });
        Done {
            ok: reason.is_none_or(Reason::is_success),
            reason,
            code: code(out.end),
            after: String::new(),
            over: false,
        }
    }

    /// The card of a package right before it is downloaded: an entry may have changed since the list was made. Returns the
    /// version that was looked at, and only that one is installed.
    fn proven(&self, id: &str, check: impl Fn(&Package) -> Result<Proof, Doubt>) -> Result<String, Done> {
        let mut card = self.show(id);
        if card.installer.is_empty() {
            card = self.show(id);
        }
        match check(&card) {
            Ok(proof) => {
                self.ctx.log(&format!("winget: {id} {} from {}: {proof:?}", card.version, card.installer));
                Ok(card.version)
            }
            Err(doubt) => {
                self.ctx.log(&format!("winget: {id} is not touched, {doubt:?}: {}", card.installer));
                let reason = Some(Reason::Unproven);
                Err(Done { ok: false, reason, code: 0, after: String::new(), over: false })
            }
        }
    }

    fn package(&self, verb: &str, id: &str, version: &str, helper: Option<&Path>, sink: &mut Sink) -> Output {
        let mut args = vec![verb, "--id", id, "--exact", "--source", SOURCE, "--silent", "--accept-package-agreements"];
        if !version.is_empty() {
            args.extend(["--version", version]);
        }
        let start = Instant::now();
        let mut progress = Progress::new(sink);
        let mut out = self.run(&args, 30 * MINUTE, &mut |t| progress.feed(t));
        progress.feed("\n");
        if out.end == End::Exit(reason::PROHIBITS_ELEVATION)
            && let Some(helper) = helper
        {
            self.ctx.log(&format!("winget: {id} refuses administrator rights, running it as the user"));
            progress.restart(Phase::Install);
            match self.run_as_user(helper, &args, 30 * MINUTE) {
                Ok(o) => out = o,
                Err(e) => self.ctx.log(&format!("winget: not possible as the user: {e}")),
            }
        }
        let secs = start.elapsed().as_secs_f32();
        self.ctx.log(&format!(
            "winget {verb} {id}: {:?} in {secs:.0} s, drawn: {}  {}",
            out.end,
            out.drawn,
            out.tail()
        ));
        out
    }
}

/// Run `action`, and once more after a pause when the connection or the vendor's server failed.
pub fn with_a_retry(pause: Duration, job: &Job, mut action: impl FnMut() -> Done) -> Done {
    let done = action();
    if !done.reason.is_some_and(Reason::worth_a_retry) || job.cancelled() {
        return done;
    }
    std::thread::sleep(pause);
    if job.cancelled() { done } else { action() }
}

fn code(end: End) -> u32 {
    if let End::Exit(code) = end { code } else { 0 }
}

/// winget could not read which version is installed, or only guesses.
fn is_unclear(version: &str) -> bool {
    version.starts_with(['<', '>']) || version.eq_ignore_ascii_case("unknown")
}

fn describe(row: UpgradeRow, package: Package, around: &Around) -> Update {
    let program = identity::find_program(&row.name, &row.version, &around.programs).cloned();
    let title = if package.name.is_empty() {
        row.name.trim_end_matches(['…', '.', ' ']).into()
    } else {
        package.name.clone()
    };
    let store =
        if program.is_none() { identity::find_store_app(&title, &row.id, &around.store_apps).cloned() } else { None };
    let installed = program.as_ref().map_or(row.name.as_str(), |p| p.name.as_str());
    let mine = program.as_ref().map(|p| identity::owners(&p.urls)).unwrap_or_default();
    let theirs = identity::owners(&package.urls);
    let first = |set: &BTreeSet<String>| set.first().cloned().unwrap_or_default();
    let unclear = is_unclear(&row.version);
    let current = program.as_ref().map(|p| p.version.clone()).filter(|v| unclear && !v.is_empty());
    let folder = match (&program, &store) {
        (Some(p), _) => p.location.to_lowercase(),
        (None, Some(s)) => s.folder.to_string_lossy().to_lowercase(),
        (None, None) => String::new(),
    };
    let folder = folder.trim_end_matches('\\');
    let inside = format!("{folder}\\");
    let verdict = match store {
        Some(_) => Err(Doubt::Store),
        None => source::may_update(&row.id, &row.available, program.as_ref(), &package),
    };
    Update {
        proof: verdict.ok(),
        doubt: verdict.err(),
        installed_name: identity::clean_title(installed),
        installed_owner: first(&mine),
        catalogue_owner: first(&theirs),
        running: folder.len() >= 4 && around.running.iter().any(|p| p.starts_with(&inside)),
        host: identity::host(&package.installer),
        current: current.unwrap_or_else(|| row.version.clone()),
        id: row.id,
        title,
        version: row.version,
        available: row.available,
        package,
        program,
        store,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::actor;
    use super::*;

    const HEAD: &str = "Name  Id  Version  Available\n--------------------------\n";

    fn at(version: &str) -> String {
        format!("Name  Id  Version\n----------------\nGit  Git.Git  {version}\n")
    }

    const SHA: &str = "  Installer SHA256: 00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn card(id: &str, name: &str, version: &str, publisher: &str, home: &str, installer: &str) -> String {
        format!(
            "Found {name} [{id}]\nVersion: {version}\nPublisher: {publisher}\nHomepage: {home}\n  \
             Installer Url: {installer}\n{SHA}"
        )
    }

    fn git_card(installer: &str) -> (End, String) {
        (
            End::Exit(0),
            card("Git.Git", "Git", "2.46", "The Git Development Community", "https://gitforwindows.org", installer),
        )
    }

    const GIT: &str = "https://github.com/git-for-windows/git/releases/Git-2.46-64-bit.exe";

    fn here() -> &'static Program {
        static GIT: std::sync::OnceLock<Program> = std::sync::OnceLock::new();
        GIT.get_or_init(|| Program { name: "Git".into(), version: "2.45".into(), ..Program::default() })
    }

    fn git<'a>(still_there: &'a dyn Fn() -> bool) -> Upgrade<'a> {
        Upgrade {
            id: "Git.Git",
            before: "2.45",
            target: "2.46",
            msix: false,
            program: Some(here()),
            still_there,
            helper: None,
        }
    }

    #[test]
    fn the_list_with_everything_known_about_a_program() {
        let (_t, w, _) = actor(|args| {
            let text = match args {
                ["upgrade", ..] => format!(
                    "{HEAD}FlClash X  chen08209.FlClash  0.3.2  0.9.2\nSpotify  Spotify.Spotify  1.2.40  1.2.48\n\
                     Python Launcher  Python.Launcher  < 3.14.7  3.14.8\nGit  Git.Git  < 2.46  2.46\n"
                ),
                ["show", "--id", id @ "chen08209.FlClash", ..] => {
                    let maker = "https://github.com/chen08209/FlClash";
                    card(id, "FlClash", "0.9.2", "chen08209", maker, "https://github.com/chen08209/x.exe")
                }
                ["show", "--id", id @ "Spotify.Spotify", ..] => {
                    let (home, from) = ("https://www.spotify.com", "https://download.scdn.co/SpotifyFullSetup.exe");
                    card(id, "Spotify", "1.2.48", "Spotify AB", home, from)
                }
                ["show", "--id", "Git.Git", ..] => git_card(GIT).1,
                _ => {
                    let from = "https://www.python.org/ftp/x.exe";
                    card("Python.Launcher", "Python Launcher", "3.14.8", "PSF", "https://python.org", from)
                }
            };
            (End::Exit(0), text)
        });
        let program = |name: &str, version: &str, location: &str| Program {
            name: name.into(),
            version: version.into(),
            location: location.into(),
            ..Program::default()
        };
        let around = Around {
            programs: vec![
                program("FlClash X", "0.3.2", r"C:\FlClash X"),
                program("Python Launcher", "3.12.10", ""),
                program("Git", "2.46", ""),
            ],
            store_apps: vec![StoreApp { name: "SpotifyAB.SpotifyMusic".into(), ..StoreApp::default() }],
            running: vec![r"c:\flclash x\app.exe".into()],
        };
        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = steps.clone();
        let job = Job::new(move |stage, done, total| heard.lock().unwrap().push((stage.to_string(), done, total)));
        let list = w.updates(&around, &job).unwrap();
        assert_eq!(list.len(), 3, "Git 2.46 is there already, whatever winget says");
        let (python, clash, spotify) = (&list[0], &list[1], &list[2]);
        assert_eq!((python.proof, python.doubt), (Some(Proof::Listed), None), "what can be done stands first");
        assert_eq!((clash.doubt, clash.running, clash.title.as_str()), (Some(Doubt::Edition), true, "FlClash"));
        assert_eq!((clash.host.as_str(), clash.installed_name.as_str()), ("github.com/chen08209", "FlClash X"));
        assert!(spotify.doubt == Some(Doubt::Store) && spotify.proof.is_none() && !spotify.running);
        assert_eq!(spotify.host, "download.scdn.co");
        assert_eq!((python.version.as_str(), python.current.as_str()), ("< 3.14.7", "3.12.10"));
        let steps = steps.lock().unwrap();
        assert_eq!((steps[0].0.as_str(), steps.last().unwrap()), ("list", &("match".to_string(), 4, 4)));
        assert!(steps.contains(&("details".to_string(), 4, 4)));
    }

    #[test]
    fn a_failed_list_is_not_up_to_date() {
        let fail = |end: End, text: &'static str| {
            let (_t, w, _) = actor(move |_| (end, text.into()));
            w.updates(&Around::default(), &Job::silent())
        };
        let none = "No installed package found matching input criteria.";
        assert!(fail(End::Exit(0), none).unwrap().is_empty());
        assert!(fail(End::Exit(reason::NOT_FOUND), none).unwrap().is_empty());
        let help =
            "Argument name was not recognized for the current command: '--disable-interactivity'\n\nusage: winget";
        let e = fail(End::Exit(0x8A15_0002), help).unwrap_err();
        assert!(e.said.contains("not recognized") && e.reason == Reason::Code && e.code == 0x8A15_0002);
        assert_eq!(fail(End::TimedOut, "").unwrap_err().reason, Reason::Timeout);
        assert_eq!(fail(End::Exit(0), "Name Id\n----------\ngarbage").unwrap_err().said, "unreadable table");
        assert_eq!(
            fail(End::Exit(0x8A15_000F), "  -\\|/ \nFailed when opening source(s)").unwrap_err().reason,
            Reason::Source
        );
        assert_eq!(fail(End::Exit(0x80072EFD), "").unwrap_err().reason, Reason::Net);
    }

    #[test]
    fn an_update_that_changed_nothing_is_not_called_done() {
        let (_t, w, _) = actor(|args| match args {
            ["show", ..] => git_card(GIT),
            ["list", ..] => (End::Exit(0), at("2.45")),
            _ => (End::Exit(0), "Successfully installed".into()),
        });
        let yes = || true;
        let done = w.upgrade(&git(&yes), &mut |_| {});
        assert_eq!((done.ok, done.reason, done.after.as_str()), (true, Some(Reason::NoChange), "2.45"));
        let done = w.upgrade(&Upgrade { msix: true, ..git(&yes) }, &mut |_| {});
        assert_eq!(done.reason, Some(Reason::RestartApp));
        let done = w.upgrade(&Upgrade { before: "< 2.45", ..git(&yes) }, &mut |_| {});
        assert_eq!(done.reason, None, "the old version was not known");
    }

    #[test]
    fn installing_over_the_old_version() {
        let run = |answer: u32, installed: &'static str, there: bool| {
            let (_t, w, calls) = actor(move |args| match args {
                ["show", ..] => git_card(GIT),
                ["upgrade", ..] => (End::Exit(answer), String::new()),
                ["list", ..] => (End::Exit(0), at(installed)),
                _ => (End::Exit(0), String::new()),
            });
            let there = move || there;
            let done = w.upgrade(&git(&there), &mut |_| {});
            let installs = calls.lock().unwrap().iter().filter(|c| c.starts_with("install")).count();
            (done, installs)
        };
        let (done, installs) = run(reason::NOT_FOUND, "2.46", true);
        assert_eq!((done.ok, done.over, done.reason, installs), (true, true, None, 1));
        let (done, installs) = run(reason::NOT_FOUND, "2.46", false);
        assert_eq!((done.ok, done.reason, installs), (false, Some(Reason::NotFound), 0), "removed meanwhile");
        let (_, installs) = run(reason::NOT_APPLICABLE, "2.45", true);
        assert_eq!(installs, 1, "the catalogue has a newer version, whatever winget says");
        let (done, installs) = run(reason::NOT_APPLICABLE, "2.46", true);
        assert_eq!((done.reason, installs), (Some(Reason::UpToDate), 0));
    }

    #[test]
    fn what_is_installed_is_what_was_looked_at() {
        let run = |installer: &'static str| {
            let (_t, w, calls) = actor(move |args| match args {
                ["show", ..] => git_card(installer),
                ["list", ..] => (End::Exit(0), at("2.46")),
                _ => (End::Exit(0), String::new()),
            });
            let yes = || true;
            let done = [w.upgrade(&git(&yes), &mut |_| {}), w.install("Git.Git", None, &mut |_| {})];
            let calls = calls.lock().unwrap().clone();
            let started: Vec<String> =
                calls.into_iter().filter(|c| c.starts_with("upgrade") || c.starts_with("install")).collect();
            (done, started)
        };
        let (done, started) = run(GIT);
        assert!(done.iter().all(|d| d.ok) && started.len() == 2);
        assert!(started.iter().all(|c| c.contains("--version 2.46")), "{started:?}");
        // Since the list was made somebody has changed the address
        let (done, started) = run("https://git.example.com/Git-2.46.exe");
        assert!(done.iter().all(|d| !d.ok && d.reason == Some(Reason::Unproven)));
        assert!(started.is_empty(), "nothing is downloaded");
    }

    #[test]
    fn a_dropped_connection_gets_a_second_try() {
        let tries = Mutex::new(0);
        let done = |reason| Done { ok: false, reason: Some(reason), code: 1, after: String::new(), over: false };
        let attempt = |reason: Reason| {
            *tries.lock().unwrap() = 0;
            with_a_retry(Duration::ZERO, &Job::silent(), || {
                *tries.lock().unwrap() += 1;
                done(reason)
            });
            *tries.lock().unwrap()
        };
        assert_eq!((attempt(Reason::Net), attempt(Reason::Gone), attempt(Reason::Hash)), (2, 1, 1));
    }

    #[test]
    fn shortened_ids_are_completed_or_left_out() {
        let (_t, w, _) = actor(|args| {
            if let ["export", "-o", file, ..] = args {
                let ids =
                    ["Microsoft.VCRedist.2015+.x64", "Microsoft.VCRedist.2013.x64", "Microsoft.VCRedist.2013.x86"];
                let list: Vec<String> = ids.iter().map(|i| format!(r#"{{"PackageIdentifier":"{i}"}}"#)).collect();
                std::fs::write(file, format!(r#"{{"Sources":[{{"Packages":[{}]}}]}}"#, list.join(","))).unwrap();
            }
            (End::Exit(0), String::new())
        });
        let row = |id: &str| UpgradeRow { name: "x".into(), id: id.into(), version: "1".into(), available: "2".into() };
        let rows =
            w.with_full_ids(vec![row("Microsoft.VCRedist.2015+.x6…"), row("Microsoft.VCRedist.2013…"), row("Git.Git")]);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["Microsoft.VCRedist.2015+.x64", "Git.Git"]);
    }
}
