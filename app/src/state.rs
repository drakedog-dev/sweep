//! What the window knows, and what happens after a click. Lives in the thread of the window; long work runs in threads
//! of its own and hands its results back through [`later`].

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use sweep_core::drives::{self, DriveJunk, ROWS};
use sweep_core::junk::{CATEGORIES, Look};
use sweep_core::pc::{Class, Load, Monitor};
use sweep_core::settings::Settings;
use sweep_core::sys::Volume;
use sweep_core::{Job, Lang};

use crate::installed::Installed;
use crate::lists::Lists;
use crate::market::Market;
use crate::more::More;
use crate::overview::Map;
use crate::own::Own;
use crate::pc::programs::Watch;
use crate::pc::{Done, Overall, Part, Pc};
use crate::peek::Peek;
use crate::space::Places;
use crate::tray::Corner;
use crate::wipe::Wipe;
use crate::words::Words;
use crate::{
    Act, Ask, Block, Column, Fact, Finder, Main, Mark, Nav, Note, Overview, Page, Pair, Row, Run, Section, Share, Tile,
    Toggle, Tool, pages,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Junk,
    Drives,
    Registry,
    Startup,
    Boot,
    Privacy,
    Services,
    History,
    Quarantine,
    Backups,
    Settings,
    Gone,
    Builtin,
    System,
    Speed,
    Programs,
    Updates,
    Install,
    Guard,
    Space,
}

/// The names the menu knows them by.
pub const TABS: [(Tab, &str); 21] = [
    (Tab::Overview, "overview"),
    (Tab::Junk, "junk"),
    (Tab::Drives, "drives"),
    (Tab::Registry, "registry"),
    (Tab::Startup, "startup"),
    (Tab::Boot, "boot"),
    (Tab::Privacy, "privacy"),
    (Tab::Services, "services"),
    (Tab::History, "history"),
    (Tab::Quarantine, "quarantine"),
    (Tab::Backups, "backups"),
    (Tab::Settings, "settings"),
    (Tab::Gone, "gone"),
    (Tab::Builtin, "builtin"),
    (Tab::System, "system"),
    (Tab::Speed, "speed"),
    (Tab::Programs, "programs"),
    (Tab::Updates, "updates"),
    (Tab::Install, "install"),
    (Tab::Guard, "guard"),
    (Tab::Space, "space"),
];

pub struct Drive {
    pub volume: Volume,
    /// The user wants forgotten files to be looked for here.
    pub on: bool,
    pub junk: Option<DriveJunk>,
    /// One for each of [`ROWS`].
    pub ticks: [bool; ROWS.len()],
}

/// Where a look is right now. The window shares it with the thread that looks, so a drive can be switched off meanwhile.
#[derive(Default)]
pub struct Search {
    off: BTreeSet<char>,
    now: Option<(char, Arc<Job>)>,
}

/// Work in progress. The window stays alive, but nothing else can be started.
pub enum Busy {
    /// Looking through the PC; what is being looked at now.
    Looking { at: String, job: Arc<Job> },
    Cleaning {
        /// The page it was started on.
        tab: Tab,
        parts: Vec<(Part, u64)>,
        job: Arc<Job>,
        wipe: Wipe,
        /// The cells before the eraser came.
        cells: Vec<i32>,
        columns: usize,
        bytes: u64,
        done: Option<Done>,
        frame: Instant,
    },
    /// Files go back to their places, or are deleted for good.
    Finishing(&'static str, &'static str),
}

/// How the last cleaning ended. Shown on the page where it was started until the next look.
pub enum Outcome {
    Stored { done: Done },
    Freed { bytes: u64 },
    Returned { items: usize, kept: usize },
    Failed(String),
}

/// What a "yes" in the question starts.
#[derive(Clone)]
pub enum Wish {
    Clean,
    FreeNow,
    /// Delete a session from quarantine.
    Delete(String),
    Restart,
    RemoveApps,
    ClearHistory,
    Recommend(Class),
    /// Agree to the terms of use; "no" closes Sweep.
    Terms,
    /// The cross was pressed: keep Sweep next to the clock; "no" closes it.
    Corner,
}

/// Raised when the terms change, then everybody is asked again. The number and the text are those of Sweep 1.x.
const TERMS: u32 = 3;

pub struct App {
    pub ui: Weak<Main>,
    pub pc: Pc,
    pub words: Words,
    pub settings: Settings,
    pub tab: Tab,
    pub junk: [Option<Look>; CATEGORIES.len()],
    pub ticks: [bool; CATEGORIES.len()],
    pub drives: Vec<Drive>,
    search: Arc<Mutex<Search>>,
    /// Drives that were switched on and still wait for their look.
    asked: Vec<char>,
    pub overall: Overall,
    pub load: Load,
    pub checked_at: String,
    pub last_cleaning: Option<String>,
    pub chosen: usize,
    pub busy: Option<Busy>,
    pub outcome: Option<(Tab, Outcome)>,
    pub wish: Option<Wish>,
    pub lists: Lists,
    pub more: More,
    pub installed: Installed,
    /// The page with the files behind a row, on top of this one.
    pub peek: Option<Peek>,
    /// What takes the room on the drives.
    pub places: Places,
    pub market: Market,
    pub watch: Option<Watch>,
    pub own: Own,
    /// GitHub was not reached: it is asked again in an hour.
    pub ask_again: bool,
    pub corner: Corner,
    /// Pictures of programs by the file they come from.
    pub pictures: HashMap<String, slint::Image>,
    pub map: Map,
    /// Width of the field of cells in logical pixels.
    pub field: f32,
    pub cells: Rc<VecModel<i32>>,
    pub shown: Shown,
    timer: slint::Timer,
    clock: slint::Timer,
    /// When Sweep last looked for new versions by itself.
    pub hour: Instant,
    /// Number of the last look: an older one that is still on its way out has nothing to say any more.
    look: u64,
    /// The window is closed and only waits for work that must not be cut in half.
    leaving: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Work with the state from the thread of the window.
pub fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Hand something over to the window from another thread.
pub fn later(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(f);
    });
}

/// The language from the settings; otherwise Russian where Windows speaks Russian, Ukrainian, Belarusian or Kazakh.
pub fn language(set: &str, windows: u16) -> Lang {
    match set {
        "ru" => Lang::Ru,
        "en" => Lang::En,
        _ if matches!(windows & 0x3ff, 0 | 0x19 | 0x22 | 0x23 | 0x3f) => Lang::Ru,
        _ => Lang::En,
    }
}

impl App {
    pub fn start(ui: &Main, pc: Pc, lang: Lang) {
        let settings = pc.settings();
        let ticks = std::array::from_fn(|n| {
            let c = &CATEGORIES[n];
            *settings.junk.get(c.id).unwrap_or(&c.ticked)
        });
        let cells = Rc::new(VecModel::default());
        let flat = settings.other.get("map").is_some_and(|v| v == "flat");
        let app = Self {
            map: Map::new(flat, Self::is_light(&settings)),
            shown: Shown::new(ui, &cells),
            ui: ui.as_weak(),
            words: Words(lang),
            settings,
            tab: Tab::Overview,
            junk: Default::default(),
            ticks,
            drives: Vec::new(),
            search: Arc::default(),
            asked: Vec::new(),
            overall: Overall::default(),
            load: Load::default(),
            checked_at: String::new(),
            last_cleaning: None,
            chosen: 0,
            busy: None,
            outcome: None,
            wish: None,
            lists: Lists::default(),
            more: More::default(),
            installed: Installed::default(),
            peek: None,
            places: Places::default(),
            market: Market::default(),
            watch: None,
            own: Own::default(),
            ask_again: false,
            corner: Corner::default(),
            pictures: HashMap::new(),
            field: 880.0,
            cells,
            timer: slint::Timer::default(),
            clock: slint::Timer::default(),
            hour: Instant::now(),
            look: 0,
            leaving: false,
            pc,
        };
        app.tell_search();
        app.clock.start(slint::TimerMode::Repeated, Duration::from_secs(600), || {
            with(Self::every_ten_minutes);
        });
        APP.with(|a| *a.borrow_mut() = Some(app));
    }

    /// Close Sweep. Files on their way to quarantine or back get there first: cleaning stops after the file at hand.
    pub fn leave(&mut self) {
        if !self.leaving {
            self.remember_window();
            if self.is_working() {
                self.pc.log("closing: waits for the work at hand");
            }
        }
        self.leaving = true;
        // An installer at work is waited for, the ones after it are not started
        self.market.stop();
        self.installed.cancel();
        self.places.stop();
        if let Some(Busy::Cleaning { job, .. }) = &self.busy {
            job.cancel();
        } else if !self.is_working() {
            let _ = slint::quit_event_loop();
            // Nothing is left to do. If the window does not get to closing, an installer would wait for it in vain
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                crate::win::end();
            });
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            let _ = ui.hide();
        }
    }

    pub fn stay_after_all(&mut self) {
        self.leaving = false;
    }

    /// The next time the window opens as large as it was.
    pub fn remember_window(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let window = ui.window();
        let was = Self::window_size(&self.settings);
        let size = window.size().to_logical(window.scale_factor());
        // Maximised it says nothing about the size before
        let (w, h) = if window.is_maximized() {
            was.map_or((1220, 800), |s| (s.0, s.1))
        } else {
            (size.width as u32, size.height as u32)
        };
        let now = (w, h, window.is_maximized());
        if was != Some(now) && w > 0 && h > 0 {
            self.settings.other.insert("window".into(), serde_json::json!([w, h, now.2]));
            self.pc.save(&self.settings);
        }
    }

    /// Width, height and whether it was maximised.
    pub fn window_size(settings: &Settings) -> Option<(u32, u32, bool)> {
        serde_json::from_value(settings.other.get("window")?.clone()).ok()
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    pub fn show(&mut self) {
        // Every piece of work ends with this
        if self.leaving {
            self.leave();
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            pages::show(self, &ui);
        }
    }

    pub fn go(&mut self, id: &str) {
        if id == "new-version" {
            return self.show_new_version();
        }
        // A drive on the page that shows what takes the room
        if let Some(letter) = id.strip_prefix("space-").and_then(|l| l.chars().next()) {
            return self.space_choose(letter);
        }
        let Some((to, _)) = TABS.iter().find(|(_, name)| *name == id) else { return };
        if *to == self.tab {
            self.peek_close(); // the menu leads to the page itself
        }
        if *to != self.tab {
            (self.tab, self.chosen, self.peek) = (*to, 0, None);
            self.show();
            self.read(*to);
            if let Some(ui) = self.ui.upgrade() {
                // The new page comes up softly
                ui.global::<Page>().set_fresh(true);
                slint::Timer::single_shot(Duration::from_millis(1), move || ui.global::<Page>().set_fresh(false));
            }
        }
    }

    // ---- looking ----

    /// Look through everything the current page shows. Nothing is changed on the PC.
    pub fn look(&mut self) {
        if self.peek.is_some() {
            return self.peek_read();
        }
        if self.busy.is_some() {
            return;
        }
        match self.tab {
            Tab::Updates => return self.check_updates(),
            Tab::Install => return self.look_here(),
            Tab::Space => return self.space_look(),
            _ => {}
        }
        if !matches!(self.tab, Tab::Overview | Tab::Junk | Tab::Drives) {
            // "Refresh" shows the page as it is now, without what was done last
            (self.lists.cleaned, self.lists.note, self.more.removed) = (None, None, None);
            self.read(self.tab);
            return;
        }
        self.outcome = None;
        let (junk, drives) = (self.tab != Tab::Drives, self.tab != Tab::Junk);
        if drives {
            self.drives.iter_mut().for_each(|d| d.junk = None);
        }
        self.asked.clear();
        self.look_through(junk, drives, None);
    }

    /// The window was away for long: what it says about files is old. What was just cleaned stays on the page.
    pub fn look_anew(&mut self) {
        let here = matches!(self.tab, Tab::Overview | Tab::Junk | Tab::Drives) && self.peek.is_none();
        if !here {
            self.read(self.tab);
        } else if !matches!(self.outcome, Some((_, Outcome::Stored { .. }))) {
            self.look();
        }
        self.glance_at_guard(); // it looks at noon and after sign-in, with or without the window
    }

    /// Looks for junk, and for forgotten files on the chosen drives, or `only` on some of them.
    fn look_through(&mut self, junk: bool, drives: bool, only: Option<Vec<char>>) {
        if junk {
            self.junk = Default::default();
        }
        let search = Arc::clone(&self.search);
        let job = Arc::new(Job::silent());
        self.busy = Some(Busy::Looking { at: String::new(), job: Arc::clone(&job) });
        self.look += 1;
        let (pc, words, look) = (self.pc.clone(), self.words, self.look);
        std::thread::spawn(move || {
            crate::win::give_way();
            let tell = |f: Box<dyn FnOnce(&mut Self) + Send>| {
                later(move |a| {
                    if a.look == look {
                        f(a);
                        a.show();
                    }
                });
            };
            let now = |at: String| {
                tell(Box::new(move |a| {
                    if let Some(Busy::Looking { at: shown, .. }) = &mut a.busy {
                        *shown = at;
                    }
                }));
            };
            if junk {
                for (n, c) in CATEGORIES.iter().enumerate() {
                    if job.cancelled() {
                        break;
                    }
                    now(words.of(&c.name).to_string());
                    let look = pc.junk(n);
                    tell(Box::new(move |a| a.junk[n] = Some(look)));
                }
                let last = pc.last_cleaning();
                tell(Box::new(move |a| a.last_cleaning = last));
            }
            if drives && !job.cancelled() {
                let overall = pc.overall();
                let volumes = pc.volumes();
                let letters: Vec<char> =
                    volumes.iter().map(|v| v.letter).filter(|l| only.as_ref().is_none_or(|o| o.contains(l))).collect();
                tell(Box::new(move |a| {
                    a.overall = overall;
                    a.take_volumes(volumes);
                }));
                for letter in letters {
                    let here = Arc::new(Job::linked(&job, |_, _, _| {}));
                    {
                        let mut search = search.lock().unwrap_or_else(PoisonError::into_inner);
                        if search.off.contains(&letter) {
                            continue;
                        }
                        search.now = Some((letter, Arc::clone(&here)));
                    }
                    now(words.t("диск ", "drive ") + &letter.to_string() + ":");
                    let junk = pc.drive(letter, &here);
                    // Half of a drive says nothing about the whole of it
                    if here.cancelled() {
                        continue;
                    }
                    tell(Box::new(move |a| {
                        if let Some(d) = a.drives.iter_mut().find(|d| d.volume.letter == letter) {
                            d.junk = Some(junk);
                        }
                    }));
                }
            }
            tell(Box::new(move |a| {
                a.busy = None;
                a.checked_at = chrono::Local::now().format("%H:%M").to_string();
                if job.cancelled() {
                    a.asked.clear();
                }
                a.look_at_asked();
            }));
        });
        self.show();
    }

    /// The list of what is never touched has changed: junk is counted anew, that takes a second.
    pub fn look_at_junk_again(&mut self) {
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            for n in 0..CATEGORIES.len() {
                let look = pc.junk(n);
                later(move |a| {
                    // Nothing was found there yet, or it has just been cleaned
                    if a.junk[n].is_some() && !matches!(a.busy, Some(Busy::Cleaning { .. })) {
                        a.junk[n] = Some(look);
                        a.show();
                    }
                });
            }
        });
    }

    /// A drive was switched on: only that one is looked through, what is known about the others stays.
    fn look_at_asked(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let mut asked = std::mem::take(&mut self.asked);
        asked.retain(|l| self.drives.iter().any(|d| d.volume.letter == *l && d.on && d.junk.is_none()));
        if !asked.is_empty() {
            self.look_through(false, true, Some(asked));
        }
    }

    /// Whether forgotten files are looked for on this drive.
    pub fn switch_drive(&mut self, letter: char) {
        if matches!(self.busy, Some(Busy::Cleaning { .. } | Busy::Finishing(..))) {
            return;
        }
        let Some(d) = self.drives.iter_mut().find(|d| d.volume.letter == letter) else { return };
        d.on = !d.on;
        let on = d.on;
        if on && !self.asked.contains(&letter) {
            self.asked.push(letter);
        }
        self.settings.search_drives.insert(letter.to_string(), on);
        self.pc.save(&self.settings);
        self.tell_search();
        self.chosen = 0;
        if !matches!(self.outcome, Some((_, Outcome::Stored { .. }))) {
            self.outcome = None;
        }
        self.look_at_asked();
        self.show();
    }

    /// The thread that looks passes over what is switched off, and leaves a drive it is on.
    fn tell_search(&self) {
        let mut search = self.search.lock().unwrap_or_else(PoisonError::into_inner);
        search.off =
            self.settings.search_drives.iter().filter(|(_, on)| !**on).filter_map(|(l, _)| l.chars().next()).collect();
        if let Some((_, job)) = search.now.as_ref().filter(|(l, _)| search.off.contains(l)) {
            job.cancel();
        }
    }

    /// Something can be cleaned although the look is not over: junk is known in a second, a full drive takes minutes.
    pub fn can_clean(&self) -> bool {
        let known = self.tab == Tab::Drives || self.junk.iter().all(Option::is_some);
        let free = matches!(self.busy, None | Some(Busy::Looking { .. }));
        free && known && !self.parts().is_empty()
    }

    pub fn take_volumes(&mut self, volumes: Vec<Volume>) {
        let mut old = std::mem::take(&mut self.drives);
        self.drives = volumes
            .into_iter()
            .map(|volume| {
                let was = old.iter().position(|d| d.volume.letter == volume.letter).map(|n| old.swap_remove(n));
                let (ticks, junk) = was.map_or((None, None), |d| (Some(d.ticks), d.junk));
                // Old Windows installations and the Recycle Bin only go when the user ticks them
                let safe = |n: usize| !matches!(ROWS[n].kind, drives::Kind::Bin | drives::Kind::OldWindows);
                let on = self.settings.searches(volume.letter);
                Drive { volume, on, junk, ticks: ticks.unwrap_or_else(|| std::array::from_fn(safe)) }
            })
            .collect();
    }

    /// For screenshots: everything is known at once.
    pub fn look_now(&mut self) {
        for n in 0..CATEGORIES.len() {
            self.junk[n] = Some(self.pc.junk(n));
        }
        self.take_volumes(self.pc.volumes());
        for d in &mut self.drives {
            d.junk = Some(self.pc.drive(d.volume.letter, &Job::silent()));
        }
        self.overall = self.pc.overall();
        self.last_cleaning = self.pc.last_cleaning();
        self.checked_at = "14:30".into();
        self.load = Pc::demo_load();
    }

    /// For screenshots: this many drives more.
    pub fn many_drives(&mut self, more: usize) {
        self.drives.truncate(2);
        for (letter, label) in
            ['E', 'F', 'G', 'H', 'I'].into_iter().zip(["Games", "Фильмы и сериалы", "", "Backup", "SSD"]).take(more)
        {
            let Some(d) = self.drives.last() else { return };
            let volume = Volume { letter, label: label.into(), ..d.volume.clone() };
            self.drives.push(Drive { volume, on: letter != 'F', junk: Some(DriveJunk::default()), ticks: d.ticks });
        }
    }

    // ---- what is ticked ----

    pub fn junk_bytes(&self) -> u64 {
        let ticked = self.junk.iter().zip(&self.ticks).filter(|(_, t)| **t);
        ticked.filter_map(|(l, _)| l.as_ref()).map(|l| l.bytes).sum()
    }

    /// The Recycle Bin of a drive is part of the one on the Junk page: it counts once.
    pub fn drive_row_counts(&self, d: &Drive, row: usize, with_junk: bool) -> bool {
        let bin_twice = with_junk && ROWS[row].kind == drives::Kind::Bin && self.ticks[1];
        d.ticks[row] && !bin_twice
    }

    pub fn drive_bytes(&self, with_junk: bool) -> u64 {
        self.drive_parts(with_junk).iter().map(|(_, bytes)| bytes).sum()
    }

    fn drive_parts(&self, with_junk: bool) -> Vec<(Part, u64)> {
        let mut out = Vec::new();
        for d in self.drives.iter().filter(|d| d.on) {
            let Some(junk) = &d.junk else { continue };
            for (n, row) in ROWS.iter().enumerate() {
                let pile = junk.pile(row.kind);
                if pile.bytes > 0 && self.drive_row_counts(d, n, with_junk) {
                    out.push((Part::Drive(d.volume.letter, n, pile.clone()), pile.bytes));
                }
            }
        }
        out
    }

    /// What the button on this page would clean.
    fn parts(&self) -> Vec<(Part, u64)> {
        let mut out = Vec::new();
        if self.tab != Tab::Drives {
            for (n, look) in self.junk.iter().enumerate() {
                if let Some(look) = look.as_ref().filter(|l| l.bytes > 0 && self.ticks[n]) {
                    out.push((Part::Junk(n), look.bytes));
                }
            }
        }
        if self.tab != Tab::Junk {
            out.extend(self.drive_parts(self.tab == Tab::Overview));
        }
        out
    }

    pub fn tick(&mut self, row: usize) {
        if matches!(self.busy, Some(Busy::Cleaning { .. })) {
            return;
        }
        if self.peek.is_some() {
            return self.peek_tick(row);
        }
        match self.tab {
            Tab::Registry => return self.tick_registry(row),
            Tab::Gone => return self.tick_more(|m| &mut m.gone_ticks, row),
            Tab::Builtin => return self.tick_more(|m| &mut m.builtin_ticks, row),
            Tab::Programs => return self.tick_program(row),
            Tab::Updates => return self.tick_update(row),
            Tab::Install => return self.tick_offer(row),
            Tab::Junk => {
                let Some(t) = self.ticks.get_mut(row) else { return };
                *t = !*t;
                self.settings.junk.insert(CATEGORIES[row].id.into(), *t);
                self.pc.save(&self.settings);
            }
            Tab::Overview => return self.tick_share(row),
            Tab::Drives => {
                let Some((d, n)) = self.drive_row(row) else { return };
                let t = &mut self.drives[d].ticks[n];
                *t = !*t;
            }
            _ => return,
        }
        self.chosen = row;
        if !matches!(self.outcome, Some((_, Outcome::Stored { .. }))) {
            self.outcome = None;
        }
        self.show();
    }

    /// Everything on this page is ticked.
    pub fn all_ticked(&self) -> bool {
        match self.tab {
            Tab::Junk => self.ticks.iter().all(|t| *t),
            _ => {
                let mut on = self.drives.iter().filter(|d| d.on).peekable();
                on.peek().is_some() && on.all(|d| d.ticks.iter().all(|t| *t))
            }
        }
    }

    pub fn tick_all(&mut self) {
        if matches!(self.busy, Some(Busy::Cleaning { .. })) {
            return;
        }
        match self.tab {
            Tab::Junk => {
                let all = self.all_ticked();
                for (t, c) in self.ticks.iter_mut().zip(&CATEGORIES) {
                    *t = !all;
                    self.settings.junk.insert(c.id.into(), *t);
                }
                self.pc.save(&self.settings);
            }
            Tab::Drives => {
                let all = self.all_ticked();
                self.drives.iter_mut().filter(|d| d.on).for_each(|d| d.ticks = [!all; ROWS.len()]);
            }
            _ => {}
        }
        self.show();
    }

    /// Rows of the Drives page: only piles that hold something. Drive and pile of a row.
    pub fn drive_rows(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (d, drive) in self.drives.iter().enumerate().filter(|(_, d)| d.on) {
            let Some(junk) = &drive.junk else { continue };
            out.extend((0..ROWS.len()).filter(|n| junk.pile(ROWS[*n].kind).bytes > 0).map(|n| (d, n)));
        }
        out
    }

    fn drive_row(&self, row: usize) -> Option<(usize, usize)> {
        self.drive_rows().get(row).copied()
    }

    // ---- cleaning ----

    pub fn act(&mut self, id: &str) {
        match id {
            "look" => self.look(),
            "stop" => {
                if let Some(Busy::Cleaning { job, .. } | Busy::Looking { job, .. }) = &self.busy {
                    job.cancel();
                }
            }
            "clean" => self.ask_to_clean(),
            "back" => self.give_back(),
            "free" => self.ask_to_free(),
            "all" => self.tick_all(),
            other => {
                let _ = self.peek_act(other)
                    || self.installed_act(other)
                    || self.own_act(other)
                    || self.market_act(other)
                    || self.watch_act(other)
                    || self.space_act(other)
                    || {
                        self.list_act(other);
                        true
                    };
            }
        }
    }

    // ---- the parts of the page that only some sections have ----

    pub fn sort(&mut self, column: usize) {
        if self.tab == Tab::Programs {
            self.sort_programs(column);
        }
    }

    pub fn searched(&mut self, text: String) {
        if let Some(peek) = &mut self.peek {
            (peek.search, self.chosen) = (text, 0);
            return self.show();
        }
        match self.tab {
            Tab::Programs => (self.installed.search, self.chosen) = (text, 0),
            Tab::Install => (self.market.search, self.chosen) = (text, 0),
            _ => return,
        }
        self.show();
    }

    pub fn search_enter(&mut self) {
        if self.tab == Tab::Install {
            self.search_everywhere();
        }
    }

    /// Cleaning goes through quarantine, so it starts at once. Only what cannot be returned is asked about first.
    fn ask_to_clean(&mut self) {
        if !self.can_clean() {
            return;
        }
        let parts = self.parts();
        if parts.is_empty() {
            return;
        }
        let bin: u64 = parts
            .iter()
            .filter(|(p, _)| match p {
                Part::Junk(n) => CATEGORIES[*n].for_good,
                Part::Drive(_, row, _) => ROWS[*row].kind == drives::Kind::Bin,
            })
            .map(|(_, bytes)| bytes)
            .sum();
        if bin == 0 {
            self.clean(parts);
            return;
        }
        let w = self.words;
        let text = match w.0 {
            Lang::Ru => format!(
                "В ней {}. Корзина не попадает в карантин, вернуть эти файлы будет нельзя. Остальное можно вернуть 30 дней.",
                w.size(bin)
            ),
            Lang::En => format!(
                "It holds {}. The Recycle Bin does not go to quarantine, these files cannot be returned. Everything else can be returned for 30 days.",
                w.size(bin)
            ),
        };
        self.ask(
            Wish::Clean,
            w.t("Очистить корзину вместе с остальным?", "Empty the Recycle Bin too?"),
            text,
            w.t("Очистить", "Clean"),
        );
    }

    fn ask_to_free(&mut self) {
        let Some((_, Outcome::Stored { done })) = &self.outcome else { return };
        let w = self.words;
        let size = w.size(done.moved.bytes);
        let text = match w.0 {
            Lang::Ru => format!("Освободится {size}. Вернуть эти файлы будет нельзя."),
            Lang::En => format!("{size} will become free. These files cannot be returned."),
        };
        self.ask(
            Wish::FreeNow,
            w.t("Удалить файлы из карантина навсегда?", "Delete the files from quarantine for good?"),
            text,
            w.t("Освободить", "Free the space"),
        );
    }

    pub fn ask(&mut self, wish: Wish, title: String, text: String, yes: String) {
        self.wish = Some(wish);
        if let Some(ui) = self.ui.upgrade() {
            let ask = ui.global::<Ask>();
            ask.set_title(title.into());
            ask.set_text(text.into());
            ask.set_yes(yes.into());
            ask.set_no(self.words.t("Отмена", "Cancel").into());
            ask.set_wide(false);
            ask.set_other(Default::default());
            ask.set_shown(true);
        }
    }

    /// The terms of use, shown over the window at the first start.
    pub fn ask_for_terms(&mut self) {
        let w = self.words;
        let text = [
            w.t(
                "Sweep бесплатная программа с открытым кодом под лицензией MIT. Она предоставляется «как есть», без гарантий, вы используете её на свой риск.",
                "Sweep is free, open-source software under the MIT licence. It is provided as is, without warranty; you use it at your own risk.",
            ),
            w.t(
                "Sweep меняет настройки Windows, службы и автозагрузку и убирает файлы только когда вы сами нажимаете кнопку или переключатель.",
                "Sweep changes Windows settings, services and startup and removes files only when you press a button or flip a switch yourself.",
            ),
            w.t(
                "Файлы сначала попадают в карантин, реестр сохраняется в резервную копию, переключатели возвращаются обратно, так что почти всё можно отменить.",
                "Files go to quarantine first, the registry is backed up and switches can be turned back, so almost everything can be undone.",
            ),
            w.t(
                "Sweep не собирает и не отправляет личные данные и телеметрию. В интернет он обращается к GitHub за своими обновлениями, а когда вы проверяете обновления программ, ищете или устанавливаете программы, winget обращается к каталогу Microsoft и сайтам производителей.",
                "Sweep collects and sends no personal data and no telemetry. It contacts GitHub for its own updates; when you check for program updates or search for and install programs, winget contacts the Microsoft catalogue and the vendors' sites.",
            ),
        ];
        let title = w.t("Добро пожаловать в Sweep", "Welcome to Sweep");
        self.ask(Wish::Terms, title, text.join("\n\n"), w.t("Принимаю", "I accept"));
        if let Some(ui) = self.ui.upgrade() {
            let ask = ui.global::<Ask>();
            ask.set_no(w.t("Не принимаю", "Decline").into());
            // The other language, in its own words
            ask.set_other(w.t("English", "Русский").into());
            ask.set_wide(true);
        }
    }

    /// The first question of all has the language next to it.
    pub fn other_language(&mut self) {
        self.switch_language();
        self.ask_for_terms();
    }

    pub fn needs_terms(&self) -> bool {
        matches!(self.pc, Pc::This(_)) && self.settings.terms_accepted < TERMS
    }

    pub fn answer(&mut self, yes: bool) {
        let wish = self.wish.take();
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Ask>().set_shown(false);
            // The keyboard belongs to the page again
            let page = ui.global::<Page>();
            page.set_keys_back(page.get_keys_back() + 1);
        }
        if matches!(wish, Some(Wish::Terms)) {
            if yes {
                self.settings.terms_accepted = TERMS;
                self.pc.save(&self.settings);
            } else {
                self.leave();
            }
            return;
        }
        if matches!(wish, Some(Wish::Corner)) {
            return self.answer_about_corner(yes);
        }
        match wish.filter(|_| yes) {
            Some(Wish::Clean) if self.can_clean() => self.clean(self.parts()),
            Some(Wish::FreeNow) => self.free_now(),
            Some(Wish::Delete(session)) => self.delete_session(session),
            Some(Wish::Restart) => self.restart(),
            Some(Wish::RemoveApps) => self.remove_apps(),
            Some(Wish::ClearHistory) => self.work(None, |pc| {
                pc.clear_history();
                None
            }),
            Some(Wish::Recommend(class)) => self.recommend(class),
            _ => {}
        }
    }

    /// Escape: neither of the answers. Without the terms Sweep cannot go on, so there it means "no".
    pub fn no_answer(&mut self) {
        if matches!(self.wish, Some(Wish::Corner)) {
            self.wish = None;
        }
        self.answer(false);
    }

    fn clean(&mut self, parts: Vec<(Part, u64)>) {
        if let Some(Busy::Looking { job, .. }) = &self.busy {
            job.cancel();
            self.look += 1;
            self.busy = None;
        }
        self.show();
        let job = Arc::new(Job::new(|_, done, all| {
            let share = done as f32 / all.max(1) as f32;
            later(move |a| {
                if let Some(Busy::Cleaning { wipe, .. }) = &mut a.busy {
                    // The last bit belongs to the end of the work
                    wipe.follow(share * 0.97);
                }
            });
        }));
        if self.tab == Tab::Overview {
            self.keep_parts();
        }
        self.busy = Some(Busy::Cleaning {
            tab: self.tab,
            parts: parts.clone(),
            columns: self.ui.upgrade().map_or(1, |ui| ui.global::<Page>().get_cell_columns().max(1) as usize),
            job: Arc::clone(&job),
            wipe: Wipe::default(),
            cells: self.cells.iter().collect(),
            bytes: parts.iter().map(|(_, bytes)| bytes).sum(),
            done: None,
            frame: Instant::now(),
        });
        self.outcome = None;
        let what = match self.tab {
            Tab::Overview => "found",
            Tab::Junk => "clean",
            _ => "drives",
        };
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let result = pc.clean(&parts, &job, what);
            later(move |a| {
                if let Some(Busy::Cleaning { wipe, done, .. }) = &mut a.busy {
                    if !job.cancelled() {
                        wipe.follow(1.0);
                    }
                    *done = Some(result);
                }
            });
        });
        // More often than any screen shows pictures: Slint draws only as many as the screen can show
        self.timer.start(slint::TimerMode::Repeated, Duration::from_millis(7), || {
            with(App::frame);
        });
        self.show();
    }

    /// One frame of the eraser.
    fn frame(&mut self) {
        let Some(Busy::Cleaning { tab, wipe, cells, columns, bytes, frame, .. }) = &mut self.busy else {
            self.timer.stop();
            return;
        };
        let now = Instant::now();
        let seconds = now.duration_since(*frame).as_secs_f32();
        let crossed = wipe.step(seconds);
        *frame = now;
        let Some(ui) = self.ui.upgrade() else { return };
        let page = ui.global::<Page>();
        if *tab == self.tab {
            let look = wipe.look();
            page.set_eraser(true);
            page.set_eraser_x(look.x);
            page.set_eraser_y(look.y);
            page.set_eraser_shape(look.body.into());
            page.set_eraser_crumbs(look.crumbs.into());
        }
        if *tab == self.tab && *tab != Tab::Overview {
            let (columns, lines) = (*columns, cells.len().div_ceil(*columns).max(1));
            let (mut left, mut all) = (0, 0);
            for (i, kind) in cells.iter().enumerate().filter(|(_, k)| matches!(k, 1 | 2 | 8)) {
                let place = ((i % columns) as f32 + 0.5, (i / columns) as f32 + 0.5);
                let passed = wipe.passed(place.0 / columns as f32, place.1 / lines as f32);
                let shown = if passed { 3 } else { *kind };
                left += u64::from(!passed);
                all += 1;
                if self.cells.row_data(i).is_some_and(|was| was != shown) {
                    self.cells.set_row_data(i, shown);
                }
            }
            page.set_number(self.words.size(*bytes * left / all.max(1)).into());
        }
        if *tab == self.tab && *tab == Tab::Overview {
            self.map_cleans(seconds);
        }
        let Some(Busy::Cleaning { tab, parts, job, done, .. }) = &mut self.busy else { return };
        if done.is_some() && (crossed || job.cancelled()) {
            let (tab, parts, done) = (*tab, std::mem::take(parts), done.take().unwrap_or_default());
            self.timer.stop();
            page.set_eraser(false);
            self.busy = None;
            self.cleaned(tab, &parts, done);
        }
    }

    /// For screenshots: the eraser stands still at this share of its way.
    pub fn still(&mut self, share: f32) {
        self.timer.stop();
        if let Some(Busy::Cleaning { wipe, .. }) = &mut self.busy {
            wipe.stand(share);
        }
        self.frame();
        self.timer.stop();
    }

    pub fn cleaned(&mut self, tab: Tab, parts: &[(Part, u64)], done: Done) {
        self.places.forget();
        let nothing = done.moved.items == 0 && done.emptied == 0;
        // What was cleaned is gone from the lists; the next look tells about files that were in use
        let through = if nothing { 0 } else { done.through };
        let outcome = if !nothing {
            Some(Outcome::Stored { done })
        } else if !done.errors.is_empty() {
            Some(Outcome::Failed(done.errors.join(" ")))
        } else {
            // Stopped before the first file, or every file stayed where it was
            pages::stayed(self.words, &done.moved).map(Outcome::Failed)
        };
        for (part, _) in parts.iter().take(through) {
            match part {
                Part::Junk(n) => self.junk[*n] = Some(Look::default()),
                Part::Drive(letter, row, _) => {
                    let drive = self.drives.iter_mut().find(|d| d.volume.letter == *letter);
                    if let Some(j) = drive.and_then(|d| d.junk.as_mut()) {
                        let pile = match ROWS[*row].kind {
                            drives::Kind::Bin => &mut j.bin,
                            drives::Kind::Tmp => &mut j.tmp,
                            drives::Kind::Logs => &mut j.logs,
                            drives::Kind::Thumbs => &mut j.thumbs,
                            drives::Kind::OldWindows => &mut j.old_windows,
                        };
                        *pile = Default::default();
                    }
                }
            }
        }
        self.last_cleaning = self.pc.last_cleaning();
        self.outcome = outcome.map(|o| (tab, o));
        let w = self.words;
        if let Some((_, Outcome::Stored { done })) = &self.outcome {
            let text = w.t("Убрано: ", "Cleaned: ") + &w.size(done.moved.bytes + done.emptied);
            self.say_if_hidden(pages::name_of(tab), &w.t("Очистка закончена", "The cleaning is over"), &text);
        }
        self.show();
    }

    fn give_back(&mut self) {
        let Some((_, Outcome::Stored { done })) = &self.outcome else { return };
        if self.busy.is_some() {
            return;
        }
        let (pc, session, tab) = (self.pc.clone(), done.session.clone(), self.tab);
        self.busy = Some(Busy::Finishing("возвращаю файлы", "returning the files"));
        self.show();
        std::thread::spawn(move || {
            let outcome = match pc.restore(&session) {
                Ok(back) => Outcome::Returned { items: back.items, kept: back.kept.len() },
                Err(e) => Outcome::Failed(e.to_string()),
            };
            later(move |a| {
                a.busy = None;
                a.places.forget();
                if matches!(a.tab, Tab::Overview | Tab::Junk | Tab::Drives) {
                    a.look();
                } else {
                    a.look_through(true, true, None); // the user has gone to another page meanwhile
                }
                a.outcome = Some((tab, outcome));
                a.show();
            });
        });
    }

    fn free_now(&mut self) {
        let Some((tab, Outcome::Stored { done })) = &self.outcome else { return };
        let (pc, session, bytes, emptied, tab) =
            (self.pc.clone(), done.session.clone(), done.moved.bytes, done.emptied, *tab);
        self.busy = Some(Busy::Finishing("освобождаю место", "freeing the space"));
        self.show();
        std::thread::spawn(move || {
            let outcome = match pc.free_now(&session, bytes) {
                Ok(bytes) => Outcome::Freed { bytes: bytes + emptied },
                Err(e) => Outcome::Failed(e.to_string()),
            };
            let volumes = pc.volumes();
            later(move |a| {
                for v in volumes {
                    if let Some(d) = a.drives.iter_mut().find(|d| d.volume.letter == v.letter) {
                        d.volume = v;
                    }
                }
                a.busy = None;
                a.places.forget();
                a.outcome = Some((tab, outcome));
                a.show();
            });
        });
    }

    // ---- small things ----

    /// Dark or light glass. Until the user chooses, it is dark.
    pub fn is_light(settings: &Settings) -> bool {
        // Sweep 1.x called it a theme
        settings.other.get("glass").or(settings.other.get("theme")).is_some_and(|v| v == "light")
    }

    pub fn switch_glass(&mut self) -> bool {
        let light = !Self::is_light(&self.settings);
        self.settings.other.insert("glass".into(), if light { "light" } else { "dark" }.into());
        self.pc.save(&self.settings);
        light
    }

    /// Keys on the page: arrows, the space bar, Enter and F5.
    pub fn key(&mut self, key: &str) {
        if self.wish.is_some() {
            return;
        }
        if key == "find" {
            return self.find_open();
        }
        if key == "back" {
            return if self.tab == Tab::Space { self.space_out() } else { self.peek_close() };
        }
        if self.tab == Tab::Overview {
            return self.overview_key(key);
        }
        let rows = &self.shown.rows;
        let is_row = |n: &usize| rows.row_data(*n).is_some_and(|r| !r.head);
        match key {
            "up" => {
                if let Some(n) = (0..self.chosen.min(rows.row_count())).rev().find(is_row) {
                    self.choose(n);
                }
            }
            "down" => {
                if let Some(n) = (self.chosen + 1..rows.row_count()).find(is_row) {
                    self.choose(n);
                }
            }
            "space" => match rows.row_data(self.chosen) {
                Some(r) if r.flip >= 0 => self.flip(self.chosen),
                Some(r) if matches!(r.tick, 0 | 1) => self.tick(self.chosen),
                _ => {}
            },
            "enter" if self.tab == Tab::Space => self.space_into(self.chosen),
            "enter" => self.pick(self.chosen),
            "refresh" => self.look(),
            _ => {}
        }
    }

    fn choose(&mut self, row: usize) {
        self.chosen = row;
        self.show();
    }

    pub fn pick(&mut self, row: usize) {
        if self.tab == Tab::Install && self.pick_offer(row) {
            return;
        }
        // The name of a group is not a row to choose
        if self.shown.rows.row_data(row).is_some_and(|r| !r.head) {
            self.chosen = row;
            self.show();
        }
    }

    /// Pressed twice.
    pub fn open(&mut self, row: usize) {
        if self.tab == Tab::Space {
            self.space_into(row);
        }
    }

    pub fn field_width(&mut self, width: f32) {
        let low = self.ui.upgrade().is_some_and(|ui| ui.global::<Page>().get_row_height() < 36.0);
        let height = crate::space::HEIGHTS[usize::from(!low)];
        if ((width - self.field).abs() >= 1.0 || height != self.places.height) && width > 100.0 {
            (self.field, self.places.height) = (width, height);
            if !matches!(self.busy, Some(Busy::Cleaning { .. })) {
                self.show();
            }
        }
    }

    /// The load of the PC, measured somewhere else: asking a sleeping disk can take a second.
    pub fn take_load(&mut self, load: Load) {
        self.load = load;
        if self.tab == Tab::Overview {
            sync(&self.shown.pc_facts, crate::overview::facts(self));
        }
    }

    // ---- the search over all pages ----

    pub fn find_open(&mut self) {
        let Some(ui) = self.ui.upgrade().filter(|_| self.wish.is_none()) else { return };
        ui.global::<Finder>().set_text(Default::default());
        self.find("");
        ui.global::<Finder>().set_shown(true);
    }

    pub fn find_close(&mut self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Finder>().set_shown(false);
            let page = ui.global::<Page>();
            page.set_keys_back(page.get_keys_back() + 1);
        }
    }

    pub fn find(&mut self, text: &str) {
        sync(&self.shown.hits, pages::find(self.words, text));
        self.find_choose(0);
    }

    fn find_choose(&mut self, n: usize) {
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Finder>().set_chosen(n as i32);
        }
    }

    pub fn find_move(&mut self, by: i32) {
        let count = self.shown.hits.row_count() as i32;
        let at = self.ui.upgrade().map_or(0, |ui| ui.global::<Finder>().get_chosen());
        if count > 0 {
            self.find_choose((at + by).rem_euclid(count) as usize);
        }
    }

    pub fn find_go(&mut self, n: usize) {
        let Some(hit) = self.shown.hits.row_data(n) else { return };
        self.find_close();
        match hit.id.as_str() {
            "theme" => self.press_theme(),
            "language" => self.switch_language(),
            id => self.go(id),
        }
    }

    /// The menu with words or only with pictures.
    pub fn fold(&mut self) -> bool {
        let folded = !Self::is_folded(&self.settings);
        self.settings.other.insert("folded".into(), folded.into());
        self.pc.save(&self.settings);
        folded
    }

    pub fn is_folded(settings: &Settings) -> bool {
        settings.other.get("folded").is_some_and(|v| v == true)
    }
}

/// Measures the load every two seconds for as long as the program runs.
pub fn watch_load(pc: Pc) {
    std::thread::spawn(move || {
        let mut monitor = Monitor::default();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if crate::tray::HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            let load = if matches!(pc, Pc::This(_)) { monitor.sample() } else { Pc::demo_load() };
            later(move |a| a.take_load(load));
        }
    });
}

/// The lists on the screen. They are changed in place, so only what is different is drawn again, and a switch or a cell
/// glides from its old state to the new one.
pub struct Shown {
    pub sections: Rc<VecModel<Section>>,
    pub below: Rc<VecModel<Section>>,
    pub tools: Rc<VecModel<Tool>>,
    pub acts: Rc<VecModel<Act>>,
    pub marks: Rc<VecModel<Mark>>,
    pub runs: Rc<VecModel<Run>>,
    pub columns: Rc<VecModel<Column>>,
    pub rows: Rc<VecModel<Row>>,
    pub pairs: Rc<VecModel<Pair>>,
    pub pane_acts: Rc<VecModel<Act>>,
    pub twins: Rc<VecModel<Act>>,
    pub facts: Rc<VecModel<Pair>>,
    pub tabs: Rc<VecModel<crate::Tab>>,
    pub drives: Rc<VecModel<crate::DriveBox>>,
    pub shares: Rc<VecModel<Share>>,
    pub notes: Rc<VecModel<Note>>,
    pub pc_facts: Rc<VecModel<Fact>>,
    pub hits: Rc<VecModel<Section>>,
    pub menu: Rc<VecModel<Act>>,
    pub toggles: Rc<VecModel<Toggle>>,
    pub blocks: Rc<VecModel<Block>>,
    pub tiles: Rc<VecModel<Tile>>,
}

impl Shown {
    fn new(ui: &Main, cells: &Rc<VecModel<i32>>) -> Self {
        fn made<T: Clone + 'static>(set: impl FnOnce(ModelRc<T>)) -> Rc<VecModel<T>> {
            let model = Rc::new(VecModel::default());
            set(ModelRc::from(Rc::clone(&model)));
            model
        }
        let (page, nav) = (ui.global::<Page>(), ui.global::<Nav>());
        let view = ui.global::<Overview>();
        page.set_cells(ModelRc::from(Rc::clone(cells)));
        Self {
            sections: made(|m| nav.set_sections(m)),
            below: made(|m| nav.set_below(m)),
            tools: made(|m| page.set_tools(m)),
            acts: made(|m| page.set_acts(m)),
            marks: made(|m| page.set_marks(m)),
            runs: made(|m| page.set_runs(m)),
            columns: made(|m| page.set_columns(m)),
            rows: made(|m| page.set_rows(m)),
            pairs: made(|m| page.set_pane_pairs(m)),
            pane_acts: made(|m| page.set_pane_acts(m)),
            twins: made(|m| page.set_pane_twins(m)),
            facts: made(|m| page.set_facts(m)),
            tabs: made(|m| page.set_tabs(m)),
            drives: made(|m| page.set_drives(m)),
            shares: made(|m| view.set_shares(m)),
            notes: made(|m| view.set_notes(m)),
            pc_facts: made(|m| view.set_facts(m)),
            hits: made(|m| ui.global::<Finder>().set_hits(m)),
            menu: made(|m| page.set_menu(m)),
            toggles: made(|m| page.set_pane_toggles(m)),
            blocks: made(|m| page.set_blocks(m)),
            tiles: made(|m| page.set_tiles(m)),
        }
    }
}

/// Whether two things look the same on the screen.
pub trait Same {
    fn same(&self, other: &Self) -> bool;
}

macro_rules! same_when_equal {
    ($($t:ty),*) => { $(impl Same for $t { fn same(&self, other: &Self) -> bool { self == other } })* };
}
same_when_equal!(i32, Section, Tool, Act, Mark, Run, Column, Pair, Toggle, Share, Fact, crate::Tab, crate::DriveBox);

impl Same for Note {
    fn same(&self, other: &Self) -> bool {
        let plain = |n: &Self| (n.id.clone(), n.name.clone(), n.text.clone(), n.lit, n.all);
        plain(self) == plain(other)
            && self.bars.iter().eq(other.bars.iter())
            && self.pictures.iter().eq(other.pictures.iter())
    }
}

impl Same for Block {
    fn same(&self, other: &Self) -> bool {
        self.label == other.label && self.strong == other.strong && self.cells.iter().eq(other.cells.iter())
    }
}

impl Same for Row {
    fn same(&self, other: &Self) -> bool {
        // The list inside a row is a new one every time, what counts is what stands in it
        let plain = |r: &Self| (r.tick, r.flip, r.head, r.busy, r.leads, r.bin, r.icon.clone(), r.name.clone());
        let pictures = self.pictured == other.pictured && self.picture == other.picture;
        plain(self) == plain(other) && pictures && self.cells.iter().eq(other.cells.iter())
    }
}

impl Same for Tile {
    fn same(&self, other: &Self) -> bool {
        let plain = |t: &Self| (t.x, t.y, t.w, t.h, t.name.clone(), t.size.clone(), t.tone, t.opens);
        plain(self) == plain(other) && self.inner.iter().eq(other.inner.iter())
    }
}

/// Make the list on the screen the same as `new`, touching only what differs.
pub fn sync<T: Same + Clone + 'static>(model: &VecModel<T>, new: Vec<T>) {
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
    let there = model.row_count();
    for (n, item) in new.into_iter().enumerate() {
        if n >= there {
            model.push(item);
        } else if model.row_data(n).is_some_and(|old| !old.same(&item)) {
            model.set_row_data(n, item);
        }
    }
}

/// A list for the interface.
pub fn list<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}
