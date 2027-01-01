//! Programs: what is installed, removing it whole, updates and installs through winget, and Guard.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use sweep_core::apps;
use sweep_core::games;
use sweep_core::guard::{self, Drift};
use sweep_core::history::{self, Entry};
use sweep_core::host::ThisPc;
use sweep_core::programs::{self, Program, StoreApp};
use sweep_core::release::{self, Release};
use sweep_core::settings::{self, ProgramUpdates};
use sweep_core::uninstall::leftovers::{self, Kind, Leftover, Traces};
use sweep_core::uninstall::watch::Control;
use sweep_core::uninstall::{self, remove};
use sweep_core::winget::parse::{Package, SearchRow};
use sweep_core::winget::progress::{Phase, State};
use sweep_core::winget::source::{Doubt, Proof};
use sweep_core::winget::updates::{Around, Done, ScanError, Update, Upgrade, with_a_retry};
use sweep_core::winget::{Winget, identity};
use sweep_core::{Job, quarantine, restore_point, sys, tuning};

use super::{DEMO, Pc, TraceItem};

/// Something a removed program left behind.
#[derive(Clone)]
pub struct Left {
    /// The program it belonged to.
    pub program: String,
    pub what: TraceItem,
    source: Option<Leftover>,
}

/// What came of removing programs.
#[derive(Default)]
pub struct Removal {
    pub gone: Vec<Program>,
    pub stayed: Vec<Program>,
}

/// What came of removing leftovers.
#[derive(Clone, Debug, Default)]
pub struct Cleared {
    pub session: String,
    pub items: usize,
    pub bytes: u64,
    pub after_restart: usize,
    pub failed: usize,
}

/// Why there is no list of updates.
#[derive(Clone, Debug)]
pub enum Trouble {
    NoWinget,
    Failed(ScanError),
}

/// What is on this PC already, for the page that installs programs.
#[derive(Clone, Default)]
pub struct Here {
    /// Ids and versions winget recognises; `None` without winget.
    pub ids: Option<Vec<(String, String)>>,
    pub store: Vec<StoreApp>,
}

/// One program to update or install.
#[derive(Clone)]
pub struct Order {
    pub id: String,
    pub title: String,
    /// `None` for a new program.
    pub update: Option<Update>,
}

/// Guard: its settings and what Windows has brought back.
#[derive(Clone, Default)]
pub struct Watch {
    pub state: guard::State,
    pub back: Drift,
}

/// winget is looked for once; without it every visit looks again, it may have been installed meanwhile.
static WINGET: Mutex<Option<Arc<Winget>>> = Mutex::new(None);

impl Pc {
    // ---- installed programs ----

    /// Names of the other programs that live in the folders of these.
    pub fn living_inside(&self, wanted: &[Program], all: &[Program]) -> Vec<String> {
        let none = sweep_core::Env::default();
        let env = if let Self::This(ctx) = self { &ctx.env } else { &none };
        let mut out: Vec<String> = Vec::new();
        for p in wanted.iter().flat_map(|w| uninstall::living_inside(env, w, all)) {
            if !wanted.contains(p) && !out.contains(&p.name) {
                out.push(p.name.clone());
            }
        }
        out
    }

    pub fn is_running(&self, program: &Program) -> bool {
        match self {
            Self::This(ctx) => !uninstall::running(&ctx.env, program).is_empty(),
            Self::Demo { .. } => program.name == "Discord",
        }
    }

    /// Remove programs with their own uninstallers: one with its windows, several without them where they know how.
    /// Cancelling `job` means "do not wait any longer" for one program and "stop after this one" for several; `watch`
    /// ends an uninstaller that has stopped, and tells which has.
    pub fn uninstall(&self, list: &[Program], job: &Job, watch: &Control) -> Removal {
        let mut out = Removal::default();
        let Self::This(ctx) = self else {
            self.wait(1200);
            for (n, p) in list.iter().enumerate() {
                if job.cancelled() {
                    break;
                }
                job.step(&p.name, n as u64, list.len() as u64);
                self.wait(1800);
                // One that shows what happens when an uninstaller does not answer
                if p.name == "NVIDIA App" {
                    watch.set_stuck(true);
                    job.step(&p.name, n as u64, list.len() as u64);
                    while !job.cancelled() && !watch.is_ending() {
                        self.wait(200);
                    }
                    watch.set_stuck(false);
                }
                if p.name == "NVIDIA App" { &mut out.stayed } else { &mut out.gone }.push(p.clone());
            }
            if let Ok(mut d) = DEMO.lock() {
                d.programs.retain(|p| !out.gone.contains(p));
            }
            return out;
        };
        let (reg, mut settings) = (sys::registry(), settings::load(ctx));
        restore_point::before(ctx, &mut settings, &reg, "uninstall");
        if job.cancelled() {
            out.stayed = list.to_vec();
            return out;
        }
        if let [one] = list {
            job.step(&one.name, 0, 1);
            uninstall::close(&ctx.env, one);
            let ended = uninstall::run(ctx, &reg, one, false, job, watch, &|| job.step(&one.name, 0, 1));
            let gone = ended.is_ok_and(|e| !e.still_listed);
            if gone { &mut out.gone } else { &mut out.stayed }.push(one.clone());
        } else {
            for o in uninstall::run_all(ctx, &reg, list, job, watch) {
                if o.is_gone() { &mut out.gone } else { &mut out.stayed }.push(o.program);
            }
        }
        for p in &out.gone {
            history::add(ctx, Entry { what: p.name.clone(), ..Entry::new("uninstall") });
        }
        out
    }

    /// What these programs left behind, or would leave when they are removed without their uninstaller.
    pub fn left_by(&self, list: &[Program]) -> Vec<Left> {
        let Self::This(ctx) = self else {
            self.wait(900);
            let item = |p: &Program, kind, path: String, mb: u64, exact: bool| Left {
                program: p.name.clone(),
                what: TraceItem { kind, path, bytes: mb << 20, exact, personal: !exact },
                source: None,
            };
            return list
                .iter()
                .filter(|p| p.name != "7-Zip")
                .flat_map(|p| {
                    // What a game has among the files of the user may be saves
                    let (name, sure) = (&p.name, !games::is_game(p));
                    [
                        item(p, Kind::Folder, format!(r"C:\Users\User\AppData\Roaming\{name}"), 214, sure),
                        item(p, Kind::Folder, format!(r"C:\ProgramData\{name}"), 12, true),
                        item(p, Kind::Folder, format!(r"C:\Users\User\AppData\Local\{name}"), 640, false),
                        item(p, Kind::Shortcut, format!(r"C:\Users\User\Desktop\{name}.lnk"), 0, true),
                        item(p, Kind::Key, format!(r"HKCU\Software\{name}"), 0, sure),
                        item(p, Kind::Task, format!(r"\{name} Updater"), 0, true),
                    ]
                })
                .collect();
        };
        let reg = sys::registry();
        let traces = Traces::read(&reg, &ThisPc::new(ctx));
        let mut others = programs::installed(&reg);
        others.retain(|o| !list.iter().any(|p| p.key == o.key));
        let mut out: Vec<Left> = Vec::new();
        for p in list {
            for l in leftovers::of(ctx, &reg, &traces, p, &others) {
                if !out.iter().any(|known| known.source.as_ref() == Some(&l)) {
                    let what = TraceItem {
                        kind: l.kind,
                        path: l.path.clone(),
                        bytes: l.bytes,
                        exact: l.is_exact(),
                        personal: l.personal,
                    };
                    out.push(Left { program: p.name.clone(), what, source: Some(l) });
                }
            }
        }
        out
    }

    /// Close a program whose uninstaller does not work, together with its services, before its files are taken away.
    pub fn close_program(&self, program: &Program) {
        if let Self::This(ctx) = self {
            let left = uninstall::close_by_force(ctx, &sys::registry(), &ThisPc::new(ctx), program);
            if !left.is_empty() {
                ctx.log(&format!("uninstall {}: still running: {}", program.name, left.join(", ")));
            }
        }
    }

    /// Everything goes to one session, so it also comes back together.
    pub fn remove_left(&self, items: &[Left]) -> Cleared {
        let Self::This(ctx) = self else {
            self.wait(700);
            if let Ok(mut d) = DEMO.lock() {
                d.programs.retain(|p| !items.iter().any(|l| l.program == p.name));
            }
            let bytes = items.iter().map(|l| l.what.bytes).sum();
            return Cleared { session: "demo".into(), items: items.len(), bytes, ..Cleared::default() };
        };
        let (reg, host) = (sys::registry(), ThisPc::new(ctx));
        let mut out = Cleared { session: quarantine::new_session(ctx), ..Cleared::default() };
        let mut names: Vec<&str> = items.iter().map(|l| l.program.as_str()).collect();
        names.dedup();
        for name in names {
            let own: Vec<Leftover> =
                items.iter().filter(|l| l.program == name).filter_map(|l| l.source.clone()).collect();
            let done = remove::remove(ctx, &reg, &host, &own, name, &out.session, &Job::silent());
            out.items += done.items;
            out.bytes += done.bytes;
            out.after_restart += done.after_restart;
            out.failed += done.failed.len();
            if done.items > 0 {
                let (freed, n) = (Some(done.bytes as f64), Some(done.items as i64));
                let session = out.session.clone();
                history::add(ctx, Entry { what: name.into(), freed, n, session, ..Entry::new("uninstall") });
            }
        }
        out
    }

    /// The picture of a program as 32 x 32 points: from its file, or the logo of a Store app.
    pub fn picture(&self, file: &str) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
        const SIDE: u16 = 32;
        let points = match self {
            _ if file.is_empty() => return None,
            Self::This(_) if file.to_lowercase().ends_with(".png") => {
                let logo = image::open(file).ok()?;
                let side = u32::from(SIDE);
                logo.resize_exact(side, side, image::imageops::FilterType::Lanczos3).into_rgba8().into_raw()
            }
            Self::This(_) => sys::icon(file, SIDE)?,
            // Pictures for the README come from a folder; without it every program is a coloured square
            Self::Demo { .. } => std::env::var_os("SWEEP_DEMO_ICONS")
                .and_then(|folder| image::open(std::path::Path::new(&folder).join(format!("{file}.png"))).ok())
                .map_or_else(|| demo_picture(file, usize::from(SIDE)), |i| i.into_rgba8().into_raw()),
        };
        let mut out = slint::SharedPixelBuffer::new(SIDE.into(), SIDE.into());
        out.make_mut_bytes().copy_from_slice(&points);
        Some(out)
    }

    pub fn open(&self, what: &str) {
        match self {
            Self::This(ctx) => {
                if let Err(e) = sys::open(what) {
                    ctx.log(&format!("open {what}: {e}"));
                }
            }
            Self::Demo { .. } => eprintln!("open {what}"),
        }
    }

    /// The log, the quarantine and the settings lie here.
    pub fn open_data_folder(&self) {
        if let Self::This(ctx) = self {
            self.open(&ctx.dirs.root.to_string_lossy());
        }
    }

    // ---- winget ----

    fn winget(&self) -> Option<Arc<Winget>> {
        let Self::This(ctx) = self else { return None };
        let mut known = WINGET.lock().unwrap_or_else(|e| e.into_inner());
        if known.is_none() {
            *known = Winget::find(ctx).map(Arc::new);
        }
        known.clone()
    }

    /// This winget is too old to be trusted with everything.
    pub fn winget_is_old(&self) -> bool {
        self.winget().is_some_and(|w| w.is_old())
    }

    /// Ask the catalogue for newer versions. `job` hears "list", "details" and "match".
    pub fn updates(&self, job: &Job) -> Result<Vec<Update>, Trouble> {
        let Self::This(ctx) = self else {
            job.step("list", 0, 0);
            self.wait(700);
            for n in 0..=6 {
                job.step("details", n, 6);
                self.wait(160);
            }
            return Ok(demo_updates());
        };
        let winget = self.winget().ok_or(Trouble::NoWinget)?;
        let found = winget.updates(&Around::this_pc(&sys::registry()), job).map_err(Trouble::Failed)?;
        let mut settings = settings::load(ctx);
        settings.prog_updates.last_check = settings::now();
        settings::save(ctx, &settings);
        Ok(found)
    }

    /// What is installed already.
    pub fn here(&self) -> Here {
        let Self::This(_) = self else {
            self.wait(400);
            let have = ["Google.Chrome", "Telegram.TelegramDesktop", "Discord.Discord", "7zip.7zip", "Valve.Steam"];
            let ids = have.map(|id| (id.to_string(), String::new()));
            let spotify = StoreApp { name: "SpotifyAB.SpotifyMusic".into(), ..StoreApp::default() };
            return Here { ids: Some(ids.into()), store: vec![spotify] };
        };
        let ids = self.winget().map(|w| w.installed_ids().unwrap_or_default());
        Here { ids, store: programs::store_apps(sys::store_packages()) }
    }

    pub fn search(&self, query: &str) -> Vec<SearchRow> {
        let Self::This(_) = self else {
            self.wait(700);
            let row = |name: &str, id: &str, version: &str| SearchRow {
                name: name.into(),
                id: id.into(),
                version: version.into(),
            };
            return vec![
                row("Blender", "BlenderFoundation.Blender", "4.6.1"),
                row("Blender LTS 4.2", "BlenderFoundation.Blender.LTS.4.2", "4.2.17"),
                row("BlenderKit", "BlenderKit.BlenderKitClient", "1.8.0"),
            ];
        };
        self.winget().map(|w| w.search(query)).unwrap_or_default()
    }

    /// Update or install one program. `sink` hears how far it is.
    pub fn package(&self, order: &Order, job: &Job, sink: &mut (dyn FnMut(State) + Send)) -> Done {
        let Self::This(_) = self else { return self.demo_package(order, sink) };
        let Some(winget) = self.winget() else {
            let reason = Some(sweep_core::winget::reason::Reason::NoWinget);
            return Done { ok: false, reason, code: 0, after: String::new(), over: false };
        };
        let helper = std::env::current_exe().ok();
        with_a_retry(Duration::from_secs(5), job, || {
            let Some(u) = &order.update else { return winget.install(&order.id, helper.as_deref(), sink) };
            let reg = sys::registry();
            // One that was removed in the meantime must not come back
            let still_there = || match (&u.program, &u.store) {
                (Some(p), _) => uninstall::is_listed(&reg, p),
                (None, Some(s)) => s.folder.exists(),
                (None, None) => false,
            };
            let what = Upgrade {
                id: &u.id,
                before: &u.version,
                target: &u.available,
                msix: identity::is_msix(&u.package.installer),
                program: u.program.as_ref(),
                still_there: &still_there,
                helper: helper.as_deref(),
            };
            let mut done = winget.upgrade(&what, sink);
            use sweep_core::winget::reason::Reason;
            if matches!(done.reason, Some(Reason::NoChange | Reason::InUse)) && is_open(u) {
                done.reason = Some(Reason::Running);
            }
            done
        })
    }

    fn demo_package(&self, order: &Order, sink: &mut (dyn FnMut(State) + Send)) -> Done {
        let total = 120.0 * 1_048_576.0;
        let say = |phase, share: f64| State { phase, got: total * share, total };
        sink(say(Phase::Prepare, 0.0));
        self.wait(400);
        for n in 0..=50 {
            sink(say(Phase::Download, f64::from(n) / 50.0));
            self.wait(50);
        }
        sink(say(Phase::Install, 1.0));
        self.wait(1200);
        let open = order.id == "VideoLAN.VLC" && order.update.is_some();
        let reason = open.then_some(sweep_core::winget::reason::Reason::Running);
        let after = order.update.as_ref().map(|u| u.available.clone()).unwrap_or_default();
        Done { ok: !open, reason, code: 0, after, over: false }
    }

    pub fn remember_packages(&self, updates: bool, names: Vec<String>) {
        if let (Self::This(ctx), false) = (self, names.is_empty()) {
            let kind = if updates { "updates" } else { "install" };
            history::add(ctx, Entry { n: Some(names.len() as i64), names, ..Entry::new(kind) });
        }
    }

    // ---- Sweep itself ----

    pub fn latest_release(&self) -> Result<Release, release::Trouble> {
        let Self::This(ctx) = self else {
            self.wait(900);
            return Ok(Self::demo_release());
        };
        release::latest(ctx, &release::Internet).inspect_err(|e| ctx.log(&format!("self update: {e}")))
    }

    /// One after this version.
    pub fn demo_release() -> Release {
        let mut parts = sweep_core::VERSION.split(['.', '-']);
        let major = parts.next().unwrap_or("2");
        let minor: u32 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Release {
            version: format!("{major}.{}.0", minor + 1),
            notes: "### New\n- Finds traces of programs faster\n- **Guard** knows the new settings of Windows 11"
                .into(),
            ..Release::default()
        }
    }

    /// A game or a film on the whole screen.
    pub fn is_screen_taken(&self) -> bool {
        matches!(self, Self::This(_)) && sys::is_screen_taken()
    }

    /// The icon next to the clock. There is none where Windows does not draw one.
    pub fn tray(&self, tell: impl Fn(sys::Press) + Send + 'static) -> Option<sys::Tray> {
        sys::Tray::new(tell).inspect_err(|e| self.log(&format!("no icon next to the clock: {e}"))).ok()
    }

    /// Download the installer, check it and start it.
    pub fn install_release(&self, release: &Release, job: &Job) -> Result<(), release::Trouble> {
        let Self::This(ctx) = self else { return Ok(()) };
        let file = release::download(ctx, &release::Internet, release, job)?;
        ctx.log(&format!("self update: starting {}", file.display()));
        release::install(&file).map_err(release::Trouble::Download)
    }

    pub fn program_updates(&self) -> ProgramUpdates {
        self.settings().prog_updates
    }

    // ---- Guard and the weekly cleaning ----

    /// What Guard protects and what has come back. With `note` the look is written down.
    pub fn guard(&self, note: bool) -> Watch {
        let Self::This(ctx) = self else {
            self.wait(250);
            return DEMO.lock().map(|d| d.watch.clone()).unwrap_or_default();
        };
        let (reg, mut settings) = (sys::registry(), settings::load(ctx));
        // Before Guard is switched on for the first time the page shows what it would protect
        guard::first_look(&mut settings.guard, &reg);
        let found = guard::look(ctx, &mut settings.guard, &reg, &ThisPc::new(ctx));
        if note {
            guard::record(&mut settings.guard, &found, false);
            settings::save(ctx, &settings);
        }
        Watch { state: settings.guard, back: found.drift }
    }

    pub fn set_guard(&self, on: bool) -> std::io::Result<()> {
        let Self::This(ctx) = self else {
            return DEMO.lock().map(|mut d| d.watch.state.enabled = on).map_err(|_| std::io::ErrorKind::Other.into());
        };
        let program = std::env::current_exe()?;
        guard::schedule(&ThisPc::new(ctx), &program.to_string_lossy(), on)?;
        let mut settings = settings::load(ctx);
        guard::first_look(&mut settings.guard, &sys::registry());
        settings.guard.enabled = on;
        settings::save(ctx, &settings);
        ctx.log(&format!("guard: {}", if on { "on" } else { "off" }));
        Ok(())
    }

    pub fn set_guard_auto(&self, on: bool) {
        let Self::This(ctx) = self else {
            if let Ok(mut d) = DEMO.lock() {
                d.watch.state.auto = on;
            }
            return;
        };
        let mut settings = settings::load(ctx);
        settings.guard.auto = on;
        settings::save(ctx, &settings);
    }

    /// Put back what Windows changed. Returns how many things did not work.
    pub fn guard_fix(&self) -> usize {
        let Self::This(ctx) = self else {
            self.wait(700);
            if let Ok(mut d) = DEMO.lock() {
                d.watch.back = Drift::default();
                d.watch.state.events.iter_mut().for_each(|e| e.fixed = true);
            }
            return 0;
        };
        let (reg, host, mut settings) = (sys::registry(), ThisPc::new(ctx), settings::load(ctx));
        let found = guard::look(ctx, &mut settings.guard, &reg, &host);
        let failed = guard::fix(ctx, &found.drift, &reg, &host);
        guard::record(&mut settings.guard, &found, failed.is_empty());
        settings::save(ctx, &settings);
        ctx.log(&format!("guard: put back {:?}, failed: {failed:?}", found.drift));
        failed.len()
    }

    /// What came back may stay.
    pub fn guard_leave(&self) {
        let Self::This(ctx) = self else {
            self.wait(200);
            if let Ok(mut d) = DEMO.lock() {
                let back = std::mem::take(&mut d.watch.back);
                guard::leave(&mut d.watch.state, &back);
            }
            return;
        };
        let (reg, mut settings) = (sys::registry(), settings::load(ctx));
        let found = guard::look(ctx, &mut settings.guard, &reg, &ThisPc::new(ctx));
        guard::leave(&mut settings.guard, &found.drift);
        settings::save(ctx, &settings);
        ctx.log(&format!("guard: left as it is {:?}", found.drift));
    }

    /// The scheduled tasks lead to this program, also after it was moved to another folder.
    pub fn keep_tasks(&self) {
        let (Self::This(ctx), Ok(program)) = (self, std::env::current_exe()) else { return };
        let (host, program) = (ThisPc::new(ctx), program.to_string_lossy().into_owned());
        let guard = settings::load(ctx).guard.enabled && !guard::starts(&host, &program);
        let weekly = tuning::weekly(&host).is_some() && !tuning::weekly_starts(&host, &program);
        let renew = [
            guard.then(|| guard::schedule(&host, &program, true)),
            weekly.then(|| tuning::set_weekly(&host, &program, true)),
        ];
        for result in renew.into_iter().flatten() {
            ctx.log(&format!("a scheduled task leads to {program} now: {result:?}"));
        }
        apps::give_capture_back(ctx, &sys::registry(), &host);
    }

    /// Whether the weekly cleaning is on.
    pub fn weekly(&self) -> bool {
        match self {
            Self::This(ctx) => tuning::weekly(&ThisPc::new(ctx)).is_some(),
            Self::Demo { .. } => DEMO.lock().is_ok_and(|d| d.weekly),
        }
    }

    pub fn set_weekly(&self, on: bool) -> std::io::Result<()> {
        let Self::This(ctx) = self else {
            return DEMO.lock().map(|mut d| d.weekly = on).map_err(|_| std::io::ErrorKind::Other.into());
        };
        let program = std::env::current_exe()?;
        tuning::set_weekly(&ThisPc::new(ctx), &program.to_string_lossy(), on)
    }
}

/// The program is open right now.
fn is_open(u: &Update) -> bool {
    let folder = match (&u.program, &u.store) {
        (Some(p), _) => p.location.to_lowercase(),
        (None, Some(s)) => s.folder.to_string_lossy().to_lowercase(),
        (None, None) => String::new(),
    };
    let inside = format!("{}\\", folder.trim_end_matches('\\'));
    inside.len() > 4 && sys::process_paths().iter().any(|p| p.starts_with(&inside))
}

// ---- the made-up PC ----

pub fn demo_programs() -> Vec<Program> {
    let p = |name: &str, publisher: &str, version: &str, date: &str, mb: u64| Program {
        key: format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{name}"),
        name: name.into(),
        publisher: publisher.into(),
        version: version.into(),
        bytes: mb << 20,
        date: date.into(),
        location: format!(r"C:\Program Files\{name}"),
        icon: name.into(),
        uninstall: "uninstall.exe".into(),
        ..Program::default()
    };
    let mut all = vec![
        p("Steam", "Valve Corporation", "2.10.91.91", "2026-10-01", 1434),
        p("Telegram Desktop", "Telegram FZ-LLC", "5.9.0", "2026-10-02", 180),
        p("Google Chrome", "Google LLC", "144.0.7559.59", "2026-12-12", 640),
        p("VLC media player", "VideoLAN", "3.0.20", "2026-10-04", 190),
        p("NVIDIA App", "NVIDIA Corporation", "11.0.5.266", "2026-10-05", 655),
        p("Discord", "Discord Inc.", "1.0.9214", "2026-10-06", 412),
        p("Zoom Workplace", "Zoom Communications, Inc.", "6.6.11", "2026-10-07", 340),
        p("PowerShell 7-x64", "Microsoft Corporation", "7.5.4", "2026-10-08", 210),
        p("OBS Studio", "OBS Project", "31.0.0", "2026-10-09", 497),
        p("Spotify", "Spotify AB", "1.2.40.599", "2026-10-10", 312),
        p("7-Zip", "Igor Pavlov", "23.01", "2026-10-11", 6),
        p("LibreOffice 26.2", "The Document Foundation", "26.2.1.2", "2026-09-14", 1210),
        p("Git", "The Git Development Community", "2.52.0", "2026-08-30", 384),
        p("Microsoft Visual Studio Code", "Microsoft Corporation", "1.107.1", "2026-12-18", 455),
        p("qBittorrent", "The qBittorrent project", "5.1.4", "2026-07-21", 88),
        p("Realtek High Definition Audio Driver", "Realtek Semiconductor Corp.", "6.0.9767.1", "2026-05-03", 64),
        p("Epic Games Launcher", "Epic Games, Inc.", "1.3.149.0", "2026-11-02", 520),
        p("GIMP 3.0.6", "The GIMP Team", "3.0.6", "2026-06-16", 1105),
        // A game that only Steam can remove
        Program {
            key: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 620".into(),
            location: r"C:\Program Files\Steam\steamapps\common\Portal 2".into(),
            uninstall: r#""C:\Program Files\Steam\steam.exe" steam://uninstall/620"#.into(),
            ..p("Portal 2", "Valve", "", "2026-11-21", 12400)
        },
    ];
    all.sort_by_key(|p| p.name.to_lowercase());
    all
}

fn demo_updates() -> Vec<Update> {
    let u = |id: &str, title: &str, current: &str, available: &str, host: &str| Update {
        id: id.into(),
        title: title.into(),
        version: current.into(),
        current: current.into(),
        available: available.into(),
        host: host.into(),
        installed_name: title.into(),
        package: Package {
            publisher: String::new(),
            notes: if title == "Telegram Desktop" {
                "New: folders can be shared with a link, long voice messages can be turned into text, and a chat \
                 keeps its place when you come back to it.\n\nFixed: a rare crash while a video is being sent, wrong \
                 names in the list of downloads, sound that stopped after a call.\n\nSmaller things: the window opens \
                 faster, and the program needs less memory with many chats."
                    .into()
            } else {
                "Bug fixes and a faster start.".into()
            },
            notes_url: format!("https://{host}/"),
            sha256: true,
            ..Package::default()
        },
        program: Some(Program { icon: title.into(), urls: vec![format!("https://{host}/")], ..Program::default() }),
        proof: Some(Proof::Listed),
        ..Update::default()
    };
    vec![
        u("Telegram.TelegramDesktop", "Telegram Desktop", "5.9.0", "5.9.2", "github.com/telegramdesktop"),
        u("7zip.7zip", "7-Zip", "23.01", "26.04", "github.com/ip7z"),
        u("OBSProject.OBSStudio", "OBS Studio", "31.0.0", "32.0.4", "github.com/obsproject"),
        Update { running: true, ..u("VideoLAN.VLC", "VLC media player", "3.0.20", "3.0.21", "get.videolan.org") },
        Update {
            proof: None,
            doubt: Some(Doubt::Store),
            ..u("Spotify.Spotify", "Spotify", "1.2.40.599", "1.2.48.405", "spotify.com")
        },
        Update {
            proof: None,
            doubt: Some(Doubt::Author),
            installed_name: "FlClash X".into(),
            installed_owner: "pluralplay".into(),
            catalogue_owner: "chen08209".into(),
            ..u("chen08209.FlClash", "FlClash", "0.4.2", "0.8.92", "github.com/chen08209")
        },
    ]
}

/// A rounded square whose colour comes from the name.
fn demo_picture(name: &str, side: usize) -> Vec<u8> {
    let sum = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b.into()));
    let hue = |shift: f32| {
        let wave = ((sum % 360) as f32 + shift).to_radians().cos();
        (150.0 + 85.0 * wave) as u8
    };
    let (colour, middle, half, round) = ([hue(0.0), hue(240.0), hue(120.0)], side as f32 / 2.0, 14.0f32, 7.0f32);
    let mut out = Vec::with_capacity(side * side * 4);
    for i in 0..side * side {
        let from = |at: usize| ((at as f32 + 0.5 - middle).abs() - (half - round)).max(0.0);
        let far = from(i % side).hypot(from(i / side)) - round;
        out.extend(colour);
        out.push(((0.5 - far).clamp(0.0, 1.0) * 255.0) as u8);
    }
    out
}

/// Two looks a day for two weeks; the last one has found something.
fn demo_looks() -> Vec<guard::Look> {
    let today = chrono::Local::now().date_naive();
    (0..27u64)
        .map(|n| {
            let day = today - chrono::Days::new(n.div_ceil(2));
            let clock = if n % 2 == 0 { "09:16:00" } else { "12:00:00" };
            guard::Look { t: format!("{day}T{clock}"), back: if n == 0 { 2 } else { 0 } }
        })
        .collect()
}

pub fn demo_watch() -> Watch {
    let drift = Drift {
        privacy: vec!["activity".into()],
        apps: vec!["king.com.CandyCrushSaga".into()],
        build: "26200.7462".into(),
    };
    let event =
        guard::Event { t: "2026-12-11T12:00:00".into(), build_changed: true, fixed: false, drift: drift.clone() };
    let off = [1, 3, 6].map(|n: usize| sweep_core::privacy::ITEMS[n].id.to_string());
    let privacy = off.into_iter().chain(["activity".to_string()]).collect();
    let state = guard::State {
        enabled: true,
        privacy: Some(privacy),
        apps: ["king.com.CandyCrushSaga".to_string(), "Microsoft.BingWeather".to_string()].into(),
        last_run: "2026-12-27T12:00:00".into(),
        last_build: "26200.7462".into(),
        events: vec![event],
        looks: demo_looks(),
        ..guard::State::default()
    };
    Watch { state, back: drift }
}
