//! What the window asks the PC for. On a system that is not Windows, and with `--demo`, a made-up PC answers instead.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sweep_core::boot::{Boot, Culprit, Report};
use sweep_core::drives::{self, DriveJunk, Pile, ROWS};
use sweep_core::history::{self, Entry};
use sweep_core::host::ThisPc;
use sweep_core::junk::{self, CATEGORIES, Kind, Look};
use sweep_core::pc::{Load, Memory};
use sweep_core::privacy::ITEMS;
use sweep_core::quarantine::{self, Moved, Restored};
use sweep_core::regclean::{Backup, Found};
use sweep_core::services::{self, SERVICES};
use sweep_core::settings::{self, Settings};
use sweep_core::space::{self, Space};
use sweep_core::sys::Volume;
use sweep_core::tuning::{self, Effects, Power};
use sweep_core::uninstall::leftovers::{self, Gone, Traces};
use sweep_core::uninstall::remove;
use sweep_core::{
    Ctx, Job, Text, actions, apps, boot, fsx, pc, privacy, programs as installed, regclean, release, restore_point,
    startup, sys,
};

use crate::lists::Read;
use crate::peek::{Item, Of};
use crate::state::Tab;

mod disk;
pub mod programs;

#[derive(Clone)]
pub enum Pc {
    This(Arc<Ctx>),
    /// The flag is off for screenshots: nothing waits.
    Demo {
        slow: bool,
    },
}

/// One thing to clean: a kind of junk, or a pile on a drive (its row in [`ROWS`] and what was found).
#[derive(Clone)]
pub enum Part {
    Junk(usize),
    Drive(char, usize, Pile),
}

/// A program that starts with Windows.
#[derive(Clone)]
pub struct StartItem {
    pub title: String,
    pub command: String,
    pub from: Text,
    pub on: bool,
    /// By an administrator's policy.
    pub locked: bool,
    entry: Option<startup::Entry>,
}

impl StartItem {
    fn new(e: startup::Entry) -> Self {
        let from = match e.source {
            startup::Source::User => Text::new("ваша запись Run", "your Run key"),
            startup::Source::System | startup::Source::System32 => {
                Text::new("запись Run для всех", "Run key of all users")
            }
            startup::Source::Folder => Text::new("папка автозагрузки", "Startup folder"),
            startup::Source::FolderAll => Text::new("общая папка", "common Startup folder"),
            startup::Source::Store => Text::same("Microsoft Store"),
        };
        Self {
            title: e.title.clone(),
            command: e.command.clone(),
            from,
            on: e.enabled,
            locked: e.locked,
            entry: Some(e),
        }
    }
}

/// What is left of a program that is gone.
#[derive(Clone)]
pub struct Trace {
    pub name: String,
    pub items: Vec<TraceItem>,
    source: Option<Gone>,
}

#[derive(Clone)]
pub struct TraceItem {
    pub kind: leftovers::Kind,
    pub path: String,
    pub bytes: u64,
    /// Surely the program's own: only this is ever removed.
    pub exact: bool,
    /// Something in it may be the user's.
    pub personal: bool,
}

impl Trace {
    fn new(g: Gone) -> Self {
        let item = |l: &leftovers::Leftover| TraceItem {
            kind: l.kind,
            path: l.path.clone(),
            bytes: l.bytes,
            exact: l.is_exact(),
            personal: l.personal,
        };
        Self { name: g.name.clone(), items: g.items.iter().map(item).collect(), source: Some(g) }
    }
}

/// Speed settings of Windows.
#[derive(Clone, Copy)]
pub struct Speed {
    pub effects: Effects,
    pub power: Power,
}

/// Everything the overview says besides junk.
#[derive(Clone, Debug, Default)]
pub struct Overall {
    pub registry: Option<usize>,
    pub startup: Option<usize>,
    /// Switched off and all of them.
    pub privacy: Option<(usize, usize)>,
    /// Seconds: the last start and the usual one.
    pub boot: Option<(f64, f64)>,
    /// Seconds of the last starts, the newest at the end.
    pub boots: Vec<f64>,
    /// `Windows 11 Pro`
    pub windows: String,
}

/// What a cleaning did.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub session: String,
    pub moved: Moved,
    /// Bytes of the Recycle Bin, which is emptied at once.
    pub emptied: u64,
    pub errors: Vec<String>,
    /// So many parts, from the first one, were gone through to their end. The rest was stopped.
    pub through: usize,
}

impl Pc {
    pub fn this() -> std::io::Result<Self> {
        Ok(if cfg!(windows) { Self::This(Arc::new(Ctx::system()?)) } else { Self::Demo { slow: true } })
    }

    fn wait(&self, ms: u64) {
        if matches!(self, Self::Demo { slow: true }) {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    pub fn log(&self, message: &str) {
        match self {
            Self::This(ctx) => ctx.log(message),
            Self::Demo { .. } => eprintln!("{message}"),
        }
    }

    pub fn settings(&self) -> Settings {
        match self {
            Self::This(ctx) => settings::load(ctx),
            Self::Demo { .. } => Settings::default(),
        }
    }

    pub fn save(&self, settings: &Settings) {
        if let Self::This(ctx) = self {
            // Guard's own start may have written meanwhile, and the window never changes these by itself
            let disk = settings::load(ctx);
            let (guard, last_restore_point) = (disk.guard, disk.last_restore_point);
            settings::save(ctx, &Settings { guard, last_restore_point, ..settings.clone() });
        }
    }

    /// What a loss of power has left half done is settled. Installers of Sweep that have done their work go. And with `purge` what was promised at the cleaning: after 30 days
    /// the space becomes free.
    pub fn tidy_up(&self, purge: bool) {
        if let Self::This(ctx) = self {
            // Another Sweep may be at work: a cleaning from before the start of Windows or from yesterday is nobody's
            let now = chrono::Local::now().timestamp();
            quarantine::finish_moves(ctx, now - (sys::uptime() as i64).min(12 * 3600));
            if purge {
                quarantine::purge(ctx, Some(quarantine::KEEP));
            }
            release::tidy(ctx);
        }
    }

    /// The files behind a row, the largest first. `paths` are those of a drive, known since the look.
    pub fn files(&self, of: &Of, paths: Vec<PathBuf>) -> Vec<Item> {
        let Self::This(ctx) = self else {
            self.wait(150);
            return demo_files(of);
        };
        let item = |path: &Path| Item { path: path.display().to_string(), bytes: fsx::size(path), ..Item::default() };
        let mut out: Vec<Item> = match of {
            Of::Junk(n) => junk::files(ctx, &CATEGORIES[*n], &sys::registry()).iter().map(|p| item(p)).collect(),
            Of::Drive(..) => paths.iter().map(|p| item(p)).collect(),
            Of::Session(session) => {
                let stored = quarantine::files(ctx, session).into_iter();
                let one = |s: quarantine::Stored| Item {
                    path: s.original.display().to_string(),
                    bytes: fsx::size(&s.copy),
                    copy: s.copy.display().to_string(),
                };
                stored.map(one).collect()
            }
            Of::Kept => Vec::new(),
        };
        // Traces of removed programs say the most about a cleaning, however small they are
        out.sort_by_key(|i| (!i.copy.contains("uninstall_"), std::cmp::Reverse(i.bytes)));
        out
    }

    /// Put some things from a cleaning back, by the places where they lie in quarantine.
    pub fn restore_some(&self, session: &str, copies: &[String]) -> std::io::Result<Restored> {
        let Self::This(ctx) = self else {
            self.wait(300);
            return Ok(Restored { items: copies.len(), ..Restored::default() });
        };
        let copies: Vec<PathBuf> = copies.iter().map(PathBuf::from).collect();
        let back = quarantine::restore_some(ctx, session, &copies)?;
        history::add(ctx, Entry { n: Some(back.items as i64), what: session.into(), ..Entry::new("restored") });
        Ok(back)
    }

    /// Show a file in its folder.
    pub fn reveal(&self, path: &str) {
        match self {
            Self::This(ctx) => {
                if let Err(e) = sys::reveal(Path::new(path)) {
                    ctx.log(&format!("show {path}: {e}"));
                }
            }
            Self::Demo { .. } => eprintln!("show {path}"),
        }
    }

    /// Ask for a folder with the dialog of Windows. Waits for the answer.
    pub fn choose_folder(&self, title: &str) -> Option<String> {
        match self {
            Self::This(_) => sys::choose_folder(title).map(|p| p.display().to_string()),
            Self::Demo { .. } => Some(r"D:\Photos".into()),
        }
    }

    pub fn junk(&self, n: usize) -> Look {
        match self {
            Self::This(ctx) => junk::look(ctx, &CATEGORIES[n], &sys::registry()),
            Self::Demo { .. } => {
                self.wait(90);
                demo_junk(CATEGORIES[n].kind)
            }
        }
    }

    pub fn volumes(&self) -> Vec<Volume> {
        match self {
            Self::This(_) => sys::volumes().into_iter().filter(|v| v.fixed).collect(),
            Self::Demo { .. } => {
                let v = |letter, label: &str, total: u64, free: u64| Volume {
                    letter,
                    label: label.into(),
                    total: total << 30,
                    free: free << 30,
                    fixed: true,
                    ntfs: true,
                };
                vec![v('C', "Windows", 931, 700), v('D', "Data", 1863, 512)]
            }
        }
    }

    pub fn drive(&self, letter: char, job: &Job) -> DriveJunk {
        if let Self::This(ctx) = self {
            return drives::scan(ctx, letter, job);
        }
        self.wait(500);
        let pile = |mb: u64, items| Pile { bytes: mb << 20, items, paths: Vec::new() };
        if letter == 'C' {
            DriveJunk { tmp: pile(214, 41), logs: pile(128, 212), thumbs: pile(3, 9), ..DriveJunk::default() }
        } else {
            DriveJunk { bin: pile(612, 38), tmp: pile(2465, 17), logs: pile(364, 96), ..DriveJunk::default() }
        }
    }

    /// What takes the room on a drive. `None`: cancelled.
    pub fn space(&self, letter: char, job: &Job) -> Option<Space> {
        match self {
            Self::This(ctx) => {
                let start = std::time::Instant::now();
                let used = self.volumes().iter().find(|v| v.letter == letter).map_or(0, |v| v.total - v.free);
                let (found, way) = space::look_at_drive(letter, used, job, crate::win::give_way);
                if let Some(s) = &found {
                    let (gb, seconds) = (s.root.bytes >> 30, start.elapsed().as_secs_f32());
                    ctx.log(&format!("space on {letter}: {gb} GB in {} files, {seconds:.1} s, {way}", s.root.files));
                }
                found
            }
            Self::Demo { slow } => disk::look(letter, *slow, job),
        }
    }

    pub fn overall(&self) -> Overall {
        let Self::This(ctx) = self else {
            self.wait(300);
            return Overall {
                registry: Some(28),
                startup: Some(7),
                privacy: Some((3, 17)),
                boot: Some((29.4, 48.0)),
                boots: vec![49.0, 50.0, 54.0, 50.0, 59.0, 51.0, 55.0, 50.0, 52.0, 48.0, 31.0, 29.4],
                windows: "Windows 11 Pro".into(),
            };
        };
        let reg = sys::registry();
        let boots = boot::report();
        Overall {
            registry: Some(regclean::problems(&reg)),
            startup: Some(startup::entries(ctx, &reg, &[]).iter().filter(|e| e.enabled).count()),
            privacy: Some((
                privacy::ITEMS.iter().filter(|i| privacy::is_protected(i, &reg)).count(),
                privacy::ITEMS.len(),
            )),
            boot: boots.last().zip(boots.average()),
            boots: boots.boots.iter().take(12).rev().map(|b| b.total).collect(),
            windows: sweep_core::pc::windows_name(&reg),
        }
    }

    /// Move the parts to quarantine, one after another. `progress` gets the share that is done, 0 to 1.
    pub fn clean(&self, parts: &[(Part, u64)], job: &Arc<Job>, what: &str) -> Done {
        let total = parts.iter().map(|(_, bytes)| bytes).sum::<u64>().max(1) as f64;
        let mut before = 0;
        let Self::This(ctx) = self else {
            for n in 0..60 {
                if job.cancelled() {
                    break;
                }
                job.step("", n * 1000 / 60, 1000);
                self.wait(30);
            }
            let bytes = parts.iter().map(|(_, b)| b).sum();
            let moved = Moved { bytes, items: 14_231, ..Moved::default() };
            return Done { session: "demo".into(), moved, through: parts.len(), ..Done::default() };
        };
        let reg = sys::registry();
        let mut done = Done { session: quarantine::new_session(ctx), ..Done::default() };
        for (part, bytes) in parts {
            if job.cancelled() {
                break;
            }
            // Every part reports its own files; the window wants the share of everything
            let (outer, before_now, own) = (Arc::clone(job), before as f64, *bytes as f64);
            let inner = Job::linked(job, move |_, n, all| {
                let share = (before_now + own * n as f64 / all.max(1) as f64) / total;
                outer.step("", (share * 1000.0) as u64, 1000);
            });
            let (result, for_good) = match part {
                Part::Junk(n) => {
                    let c = &CATEGORIES[*n];
                    (junk::clean(ctx, c, &done.session, &reg, &inner), c.for_good)
                }
                Part::Drive(letter, row, pile) => {
                    let row = &ROWS[*row];
                    (drives::clean(ctx, *letter, row, pile, &done.session, &inner), row.kind == drives::Kind::Bin)
                }
            };
            match result {
                Ok(moved) if for_good => done.emptied += moved.bytes,
                Ok(moved) => done.moved += moved,
                Err(e) => done.errors.push(e.to_string()),
            }
            before += bytes;
            if !job.cancelled() {
                done.through += 1;
            }
        }
        let freed = done.moved.bytes + done.emptied;
        ctx.log(&format!(
            "{what} {}: {} files, {} bytes to quarantine, {} left in use, {} without room, {} bytes from the Recycle Bin, errors: {:?}",
            done.session,
            done.moved.items,
            done.moved.bytes,
            done.moved.skipped,
            done.moved.no_room,
            done.emptied,
            done.errors
        ));
        if freed > 0 {
            let session = done.session.clone();
            history::add(ctx, Entry { freed: Some(freed as f64), session, ..Entry::new(what) });
        }
        done
    }

    pub fn restore(&self, session: &str) -> std::io::Result<Restored> {
        let Self::This(ctx) = self else {
            self.wait(600);
            return Ok(Restored { items: 14_231, ..Restored::default() });
        };
        let back = quarantine::restore(ctx, session)?;
        history::add(ctx, Entry { n: Some(back.items as i64), what: session.into(), ..Entry::new("restored") });
        Ok(back)
    }

    /// The list is forgotten, quarantine and backups stay.
    pub fn clear_history(&self) {
        match self {
            Self::This(ctx) => history::clear(ctx),
            Self::Demo { .. } => drop(DEMO.lock().map(|mut d| d.forgotten = true)),
        }
    }

    /// Tracking off, and on a slower PC needless services too. Returns the tracking items that stayed on.
    pub fn apply_recommendations(&self, class: pc::Class) -> Vec<usize> {
        let Self::This(ctx) = self else {
            self.wait(1200);
            if let Ok(mut d) = DEMO.lock() {
                d.privacy.fill(true);
            }
            return Vec::new();
        };
        let mut settings = settings::load(ctx);
        let failed = actions::apply_recommendations(ctx, &sys::registry(), &ThisPc::new(ctx), &mut settings, class);
        (0..ITEMS.len()).filter(|n| failed.iter().any(|f| f.id == ITEMS[*n].id)).collect()
    }

    pub fn free_now(&self, session: &str, demo_bytes: u64) -> std::io::Result<u64> {
        match self {
            Self::This(ctx) => quarantine::free_now(ctx, session),
            Self::Demo { .. } => {
                self.wait(300);
                Ok(demo_bytes)
            }
        }
    }

    /// The date of the last cleaning, `2026-12-03T14:05:09`.
    pub fn last_cleaning(&self) -> Option<String> {
        match self {
            Self::This(ctx) => {
                history::load(ctx).into_iter().find(|e| matches!(e.kind.as_str(), "clean" | "found")).map(|e| e.t)
            }
            Self::Demo { .. } => Some("2026-12-03T14:05:09".into()),
        }
    }

    // ---- lists ----

    pub fn restart(&self) -> std::io::Result<()> {
        if let Self::This(_) = self { boot::restart() } else { Ok(()) }
    }

    pub fn is_admin(&self) -> bool {
        matches!(self, Self::Demo { .. }) || sys::is_admin()
    }

    /// The antivirus that may block changes, if it is not Windows' own.
    pub fn antivirus(&self) -> Option<&'static str> {
        if let Self::This(_) = self { actions::other_antivirus() } else { None }
    }

    /// What a list page shows; `None` for the pages that are looked through instead.
    pub fn read(&self, tab: Tab) -> Option<Read> {
        let Self::This(ctx) = self else {
            self.wait(120);
            if tab == Tab::Guard {
                return Some(Read::Guard(Box::new(self.guard(false))));
            }
            return DEMO.lock().ok()?.read(tab);
        };
        let reg = sys::registry();
        Some(match tab {
            Tab::Privacy => Read::Privacy(ITEMS.iter().map(|i| privacy::is_protected(i, &reg)).collect()),
            Tab::Startup => {
                let entries = startup::entries(ctx, &reg, &sys::store_titles());
                Read::Startup(entries.into_iter().map(StartItem::new).collect())
            }
            Tab::Services => {
                let host = ThisPc::new(ctx);
                let state =
                    SERVICES.iter().enumerate().filter_map(|(n, s)| Some((n, services::is_enabled(&host, s.name)?)));
                Read::Services(state.collect())
            }
            Tab::Boot => Read::Boot(boot::report()),
            Tab::Registry => Read::Registry(regclean::CATEGORIES.iter().map(|c| regclean::scan(c, &reg)).collect()),
            Tab::History => Read::History(history::load(ctx), quarantine::sessions(ctx), regclean::backups(ctx)),
            Tab::Quarantine => Read::Quarantine(quarantine::sessions(ctx)),
            Tab::Backups => Read::Backups(regclean::backups(ctx)),
            Tab::Gone => {
                let traces = Traces::read(&reg, &ThisPc::new(ctx));
                let gone = leftovers::of_gone(ctx, &reg, &traces, &installed::installed(&reg));
                Read::Gone(gone.into_iter().map(Trace::new).collect())
            }
            Tab::Builtin => {
                Read::Builtin(apps::present(&reg, &ThisPc::new(ctx)).into_iter().map(|a| (a.id, a.opens)).collect())
            }
            Tab::System => Read::System(Box::new(pc::info(&reg))),
            Tab::Speed => Read::Speed(Speed { effects: tuning::effects(&reg), power: tuning::power(&reg) }),
            Tab::Programs => Read::Programs(installed::installed(&reg)),
            Tab::Guard => Read::Guard(Box::new(self.guard(false))),
            Tab::Settings => Read::Weekly(self.weekly()),
            Tab::Overview | Tab::Junk | Tab::Drives | Tab::Updates | Tab::Install | Tab::Space => return None,
        })
    }

    /// Switch tracking items off or on. Returns those that did not change. Everything at once is a big change, so a
    /// restore point comes first.
    pub fn set_privacy(&self, items: &[usize], off: bool) -> Vec<usize> {
        let Self::This(ctx) = self else {
            self.wait(150);
            if let Ok(mut d) = DEMO.lock() {
                items.iter().for_each(|n| d.privacy[*n] = off);
            }
            return Vec::new();
        };
        let (reg, mut settings) = (sys::registry(), settings::load(ctx));
        if items.len() > 1 {
            restore_point::before(ctx, &mut settings, &reg, "privacy");
        }
        let wanted: Vec<_> = items.iter().map(|n| &ITEMS[*n]).collect();
        let failed = actions::set_privacy(ctx, &reg, &ThisPc::new(ctx), &mut settings, &wanted, off);
        items.iter().copied().filter(|n| failed.iter().any(|f| f.id == ITEMS[*n].id)).collect()
    }

    pub fn set_startup(&self, item: &StartItem, on: bool) -> std::io::Result<()> {
        if let (Self::This(ctx), Some(entry)) = (self, &item.entry) {
            return actions::set_startup(ctx, &sys::registry(), entry, on);
        }
        self.wait(150);
        if let Ok(mut d) = DEMO.lock() {
            d.startup.iter_mut().filter(|i| i.title == item.title).for_each(|i| i.on = on);
        }
        Ok(())
    }

    pub fn set_service(&self, n: usize, on: bool) -> std::io::Result<()> {
        if let Self::This(ctx) = self {
            return actions::set_service(ctx, &ThisPc::new(ctx), &SERVICES[n], on);
        }
        self.wait(300);
        if let Ok(mut d) = DEMO.lock() {
            d.services.iter_mut().filter(|s| s.0 == n).for_each(|s| s.1 = on);
        }
        Ok(())
    }

    /// Returns the session with the copy and how many entries went.
    pub fn clean_registry(&self, found: &[Found]) -> (String, usize) {
        let Self::This(ctx) = self else {
            self.wait(400);
            if let Ok(mut d) = DEMO.lock() {
                d.registry = Default::default();
            }
            return ("demo".into(), found.len());
        };
        let (reg, mut settings) = (sys::registry(), settings::load(ctx));
        restore_point::before(ctx, &mut settings, &reg, "registry");
        let session = quarantine::new_session(ctx);
        let n = regclean::clean(ctx, found, &session, &reg);
        ctx.log(&format!("registry {session}: {n} of {} entries", found.len()));
        if n > 0 {
            history::add(ctx, Entry { n: Some(n as i64), session: session.clone(), ..Entry::new("registry") });
        }
        (session, n)
    }

    /// Returns the session, the bytes in quarantine, how many traces went and how many stayed.
    pub fn remove_traces(&self, traces: &[Trace]) -> (String, u64, usize, usize) {
        let Self::This(ctx) = self else {
            self.wait(600);
            let exact = || traces.iter().flat_map(|t| &t.items).filter(|i| i.exact);
            if let Ok(mut d) = DEMO.lock() {
                d.gone.retain(|g| !traces.iter().any(|t| t.name == g.name));
            }
            return ("demo".into(), exact().map(|i| i.bytes).sum(), exact().count(), 0);
        };
        let (reg, host, session) = (sys::registry(), ThisPc::new(ctx), quarantine::new_session(ctx));
        let (mut bytes, mut items, mut failed) = (0, 0, 0);
        for gone in traces.iter().filter_map(|t| t.source.as_ref()) {
            let exact: Vec<_> = gone.items.iter().filter(|i| i.is_exact()).cloned().collect();
            let done = remove::remove(ctx, &reg, &host, &exact, &gone.name, &session, &Job::silent());
            (bytes, items, failed) = (bytes + done.bytes, items + done.items, failed + done.failed.len());
            if done.items > 0 {
                let (what, freed, session) = (gone.name.clone(), Some(done.bytes as f64), session.clone());
                history::add(
                    ctx,
                    Entry { what, freed, n: Some(done.items as i64), session, ..Entry::new("uninstall") },
                );
            }
        }
        (session, bytes, items, failed)
    }

    /// Returns the names of those that stayed.
    pub fn remove_apps(&self, ids: &[&'static str]) -> Vec<String> {
        let known: Vec<&apps::App> = ids.iter().filter_map(|id| apps::app(id)).collect();
        let Self::This(ctx) = self else {
            self.wait(800);
            if let Ok(mut d) = DEMO.lock() {
                d.builtin.retain(|(id, _)| !ids.contains(id));
            }
            return Vec::new();
        };
        let (reg, host, mut settings) = (sys::registry(), ThisPc::new(ctx), settings::load(ctx));
        let mut failed = Vec::new();
        for app in known {
            if let Err(e) = actions::remove_app(ctx, &reg, &host, &mut settings, app) {
                ctx.log(&format!("built-in app {}: {e}", app.id));
                failed.push(app.name.to_string());
            }
        }
        failed
    }

    /// Less animation, or the way it was before.
    pub fn set_effects(&self, fast: bool) -> std::io::Result<()> {
        if let Self::This(ctx) = self {
            return tuning::set_effects(ctx, &sys::registry(), fast);
        }
        self.wait(200);
        let to = if fast { Effects::Fast } else { Effects::Pretty };
        DEMO.lock().map(|mut d| d.speed.effects = to).map_err(|_| std::io::ErrorKind::Other.into())
    }

    /// Full power, or the plan from before.
    pub fn set_power(&self, high: bool) -> std::io::Result<()> {
        if let Self::This(ctx) = self {
            return tuning::set_power(ctx, &sys::registry(), high);
        }
        self.wait(200);
        let to = if high { Power::High } else { Power::Balanced };
        DEMO.lock().map(|mut d| d.speed.power = to).map_err(|_| std::io::ErrorKind::Other.into())
    }

    /// Returns the drives that are done.
    pub fn optimize_drives(&self) -> Vec<char> {
        if let Self::This(ctx) = self {
            return tuning::optimize_drives(ctx, &Job::silent());
        }
        self.wait(1500);
        vec!['C', 'D']
    }

    pub fn restore_registry(&self, session: &str) -> usize {
        let Self::This(ctx) = self else {
            self.wait(300);
            if let Ok(mut d) = DEMO.lock() {
                d.registry = DEMO_REGISTRY;
            }
            return 5;
        };
        let n = regclean::restore(ctx, session, &sys::registry());
        history::add(ctx, Entry { n: Some(n as i64), what: session.into(), ..Entry::new("regrestored") });
        n
    }

    pub fn demo_load() -> Load {
        Load { processor: 18.0, memory: Memory { total: 32 << 30, free: 21 << 30 }, disk_mb: 3.0 }
    }
}

fn demo_junk(kind: Kind) -> Look {
    let mb = |v: f64| (v * 1_048_576.0) as u64;
    let look = |size: f64, files, parts: &[(Text, f64)]| Look {
        bytes: mb(size),
        files,
        parts: parts.iter().map(|(name, size)| (*name, mb(*size))).collect(),
    };
    let same = Text::same;
    match kind {
        Kind::Temp => look(
            1843.0,
            4812,
            &[
                (Text::new("Ваша папка Temp", "Your Temp folder"), 1530.0),
                (Text::new("Папка Temp Windows", "Windows Temp folder"), 313.0),
            ],
        ),
        Kind::Bin => look(612.0, 38, &[]),
        Kind::Thumbs => look(140.0, 15, &[]),
        Kind::WindowsUpdate => look(1126.0, 64, &[]),
        Kind::Dumps => look(96.0, 21, &[]),
        Kind::Logs => look(38.0, 340, &[]),
        Kind::Cache => look(1566.0, 9207, &[(same("Chrome"), 1136.0), (same("Firefox"), 318.0), (same("Edge"), 112.0)]),
        Kind::History => look(212.0, 12, &[(same("Chrome"), 180.0), (same("Firefox"), 32.0)]),
        Kind::Cookies => look(24.0, 6, &[(same("Chrome"), 17.0), (same("Firefox"), 7.0)]),
    }
}

/// The made-up PC remembers what was switched, so every page can be tried out.
struct Demo {
    privacy: Vec<bool>,
    startup: Vec<StartItem>,
    services: Vec<(usize, bool)>,
    registry: [usize; regclean::CATEGORIES.len()],
    gone: Vec<Trace>,
    builtin: Vec<(&'static str, Vec<String>)>,
    speed: Speed,
    programs: Vec<installed::Program>,
    watch: programs::Watch,
    weekly: bool,
    /// The history was cleared.
    forgotten: bool,
}

const DEMO_REGISTRY: [usize; regclean::CATEGORIES.len()] = [64, 12, 3, 6, 5, 2];

static DEMO: std::sync::LazyLock<Mutex<Demo>> = std::sync::LazyLock::new(|| {
    let item = |title: &str, command: &str, from, on| StartItem {
        title: title.into(),
        command: command.into(),
        from,
        on,
        locked: false,
        entry: None,
    };
    let (user, all) =
        (Text::new("ваша запись Run", "your Run key"), Text::new("запись Run для всех", "Run key of all users"));
    let programs = r"C:\Program Files";
    Mutex::new(Demo {
        privacy: (0..ITEMS.len()).map(|n| matches!(n, 1 | 3 | 6)).collect(),
        startup: vec![
            item("Discord", r"C:\Users\User\AppData\Local\Discord\Update.exe --processStart Discord.exe", user, true),
            item("Steam", &format!(r"{programs} (x86)\Steam\steam.exe -silent"), user, true),
            item(
                "Telegram Desktop",
                r"C:\Users\User\AppData\Roaming\Telegram Desktop\Telegram.exe -autostart",
                user,
                true,
            ),
            item("NVIDIA App", &format!(r"{programs}\NVIDIA Corporation\NVIDIA App\NVIDIA App.exe"), all, true),
            item("Realtek HD Audio", &format!(r"{programs}\Realtek\Audio\HDA\RtkAudUService64.exe"), all, true),
            item("Windows Security", r"C:\Windows\System32\SecurityHealthSystray.exe", all, true),
            item("Spotify", "SpotifyAB.SpotifyMusic", Text::same("Microsoft Store"), true),
            item(
                "Microsoft Edge",
                &format!(r"{programs} (x86)\Microsoft\Edge\Application\msedge.exe --no-startup-window"),
                user,
                false,
            ),
            item("OneDrive", &format!(r"{programs}\Microsoft OneDrive\OneDrive.exe /background"), user, false),
        ],
        services: (0..SERVICES.len()).map(|n| (n, !matches!(n, 7 | 8))).collect(),
        registry: DEMO_REGISTRY,
        programs: programs::demo_programs(),
        watch: programs::demo_watch(),
        weekly: false,
        forgotten: false,
        speed: Speed { effects: Effects::Pretty, power: Power::Balanced },
        gone: vec![
            trace("Opera GX", 412, true),
            trace("Zoom Workplace", 186, true),
            trace("Epic Games Launcher", 91, true),
            trace("CCleaner", 4, true),
            trace("Old Player", 0, false),
        ],
        builtin: vec![
            ("Microsoft.BingNews", vec![]),
            ("Microsoft.549981C3F5F10", vec![]),
            ("Clipchamp.Clipchamp", vec![]),
            ("Microsoft.OutlookForWindows", vec!["mailto:".into()]),
            ("Microsoft.WindowsFeedbackHub", vec![]),
            ("MSTeams", vec![]),
            ("Microsoft.WindowsMaps", vec![]),
            ("king.com.CandyCrushSaga", vec![]),
        ],
    })
});

fn demo_files(of: &Of) -> Vec<Item> {
    let there: &[(&str, u64)] = match of {
        Of::Junk(_) => &[
            (r"C:\Users\User\AppData\Local\Temp\NVIDIA installer", 912),
            (r"C:\Users\User\AppData\Local\Temp\chrome_url_fetcher_4120", 344),
            (r"C:\Users\User\AppData\Local\Temp\7zS4C1F", 208),
            (r"C:\Users\User\AppData\Local\Temp\Teams update.nupkg", 131),
            (r"C:\Windows\Temp\MpSigStub.log", 48),
            (r"C:\Users\User\AppData\Local\Temp\tmp81F2.tmp", 22),
        ],
        Of::Session(_) => &[
            (r"C:\Users\User\Desktop\Zoom.lnk", 0),
            (r"C:\Users\User\AppData\Local\Zoom", 186),
            (r"C:\Users\User\AppData\Local\Temp\NVIDIA installer", 912),
            (r"D:\Downloads\film.mkv.crdownload", 640),
            (r"D:\Video\encoder.log", 96),
            (r"C:\Users\User\AppData\Local\CrashDumps\Discord.exe.8812.dmp", 61),
        ],
        Of::Drive(_, 1) => &[
            (r"C:\Downloads\film.mkv.crdownload", 640),
            (r"C:\Downloads\setup.part", 420),
            (r"C:\Video\render_0412.tmp", 131),
            (r"C:\Backup\phone.tmp", 74),
        ],
        _ => &[(r"C:\Backup\phone.log", 96), (r"C:\Video\render.dmp", 61), (r"C:\Video\last year.log", 12)],
    };
    let copy = |n: usize| {
        if matches!(of, Of::Session(_)) { format!(r"C:\ProgramData\Sweep\Quarantine\{n}") } else { String::new() }
    };
    let item = |(n, (path, mb)): (usize, &(&str, u64))| Item {
        path: (*path).into(),
        copy: copy(n),
        bytes: (mb << 20).max(1300),
    };
    there.iter().enumerate().map(item).collect()
}

fn trace(name: &str, mb: u64, exact: bool) -> Trace {
    let item = |kind, path: String, bytes| TraceItem { kind, path, bytes, exact, personal: false };
    let items = vec![
        item(leftovers::Kind::Folder, format!(r"C:\Users\User\AppData\Local\{name}"), mb << 20),
        item(leftovers::Kind::Shortcut, format!(r"C:\Users\User\Desktop\{name}.lnk"), 1300),
        item(leftovers::Kind::Key, format!(r"HKCU\Software\{name}"), 0),
    ];
    Trace { name: name.into(), items, source: None }
}

fn demo_info() -> pc::Info {
    let stick = |slot: &str| pc::Module {
        slot: slot.into(),
        maker: "Kingston".into(),
        bytes: 16 << 30,
        speed: 3200,
        runs_at: 3200,
    };
    let disk = |name: &str, bytes, ssd, bus| pc::Disk { name: name.into(), bytes, ssd: Some(ssd), bus };
    pc::Info {
        windows: "Windows 11 Pro 24H2".into(),
        build: "26100.4061".into(),
        board: "ASUS TUF GAMING B550-PLUS".into(),
        bios: "American Megatrends 3405".into(),
        processor: "AMD Ryzen 5 5600X 6-Core Processor".into(),
        mhz: 3700,
        cores: 6,
        threads: 12,
        memory: Memory { total: 32 << 30, free: 21 << 30 },
        modules: vec![stick("DIMM_A2"), stick("DIMM_B2")],
        graphics: vec![pc::Graphics { name: "NVIDIA GeForce RTX 3060".into(), bytes: 12 << 30, ..Default::default() }],
        disks: vec![
            disk("Samsung SSD 980 PRO", 1_000_204_886_016, true, "NVMe"),
            disk("WDC WD20EZBX", 2_000_398_934_016, false, "SATA"),
        ],
        uptime: 3 * 86400 + 5 * 3600,
        ..Default::default()
    }
}

impl Demo {
    fn sessions(&self, now: i64) -> Vec<quarantine::Session> {
        let s = |n: usize, days: i64, mb: u64| quarantine::Session {
            name: if n == 0 { "demo".into() } else { format!("demo {n}") },
            path: Default::default(),
            time: now - days * 86400,
            bytes: mb << 20,
            items: 14_231 / (n + 1),
            what: [
                r"Desktop\Zoom.lnk",
                r"Local\Zoom",
                r"Temp\installer",
                r"Temp\update.tmp",
                r"CrashDumps\app.dmp",
                r"Logs\old.log",
            ]
            .map(String::from)
            .into(),
        };
        vec![s(0, 0, 7987), s(1, 9, 1240), s(2, 24, 2253)]
    }

    fn backups(&self, now: i64) -> Vec<Backup> {
        let b = |n: usize, days: i64, files| Backup { session: format!("demo {n}"), time: now - days * 86400, files };
        vec![b(3, 0, 5), b(4, 24, 3)]
    }

    fn read(&self, tab: Tab) -> Option<Read> {
        let now = chrono::Local::now().timestamp();
        let entry = |t: &str, kind: &str| Entry { t: t.into(), ..Entry::new(kind) };
        Some(match tab {
            Tab::Privacy => Read::Privacy(self.privacy.clone()),
            Tab::Startup => Read::Startup(self.startup.clone()),
            Tab::Services => Read::Services(self.services.clone()),
            Tab::Boot => {
                let run = |(n, total): (usize, &f64)| {
                    let main = (total * 7.25).round() / 10.0;
                    let time = now - 86400 * (n as i64 * 2 + 1);
                    Boot { time, total: *total, main, post: ((total - main) * 10.0).round() / 10.0 }
                };
                let seconds = [29.4, 31.0, 48.2, 52.3, 50.1, 55.4, 51.0, 58.9, 50.2, 54.0, 50.3, 48.9];
                let culprit = |name: &str, kind, average, times| Culprit {
                    name: name.into(),
                    file: format!("{name}.exe"),
                    kind,
                    average,
                    worst: average * 1.4,
                    times,
                };
                use boot::Kind::{App, Driver, Service};
                Read::Boot(Report {
                    boots: seconds.iter().enumerate().map(run).collect(),
                    culprits: vec![
                        culprit("Discord", App, 6.2, 5),
                        culprit("Steam Client Bootstrapper", App, 3.8, 4),
                        culprit("SysMain", Service, 2.3, 3),
                        culprit("Realtek HD Audio", Driver, 1.7, 5),
                    ],
                    window: 5,
                })
            }
            Tab::Registry => {
                let lists = regclean::CATEGORIES[0].keys;
                let old = [r"Opera GX\launcher.exe", r"Zoom\bin\Zoom.exe", r"CCleaner\CCleaner64.exe"];
                let found = |n: usize| Found {
                    backup: lists[(n * n) % lists.len()].into(),
                    key: r"HKCU\Software\Example".into(),
                    value: Some(format!(r"C:\Program Files\{}", old[n % old.len()])),
                };
                Read::Registry(self.registry.iter().map(|n| (1..=*n).map(found).collect()).collect())
            }
            Tab::History if self.forgotten => Read::History(Vec::new(), self.sessions(now), self.backups(now)),
            Tab::History => Read::History(
                vec![
                    Entry {
                        freed: Some(8_375_186_227.0),
                        session: "demo".into(),
                        ..entry("2026-12-27T14:05:09", "found")
                    },
                    Entry { n: Some(3), ..entry("2026-12-20T19:41:00", "updates") },
                    Entry { what: "adid".into(), on: Some(true), ..entry("2026-12-20T19:32:00", "privacy") },
                    Entry { what: "OneDrive".into(), on: Some(false), ..entry("2026-12-14T10:11:00", "startup") },
                    Entry { freed: Some(2_362_232_012.0), ..entry("2026-12-03T14:05:09", "clean") },
                    Entry { n: Some(24), ..entry("2026-12-03T14:01:30", "registry") },
                ],
                self.sessions(now),
                self.backups(now),
            ),
            Tab::Quarantine => Read::Quarantine(self.sessions(now)),
            Tab::Backups => Read::Backups(self.backups(now)),
            Tab::Gone => Read::Gone(self.gone.clone()),
            Tab::Builtin => Read::Builtin(self.builtin.clone()),
            Tab::System => Read::System(Box::new(demo_info())),
            Tab::Speed => Read::Speed(self.speed),
            Tab::Programs => Read::Programs(self.programs.clone()),
            Tab::Settings => Read::Weekly(self.weekly),
            Tab::Overview | Tab::Junk | Tab::Drives | Tab::Updates | Tab::Install | Tab::Guard | Tab::Space => {
                return None;
            }
        })
    }
}
