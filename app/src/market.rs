//! Programs from the winget catalogue: newer versions of what is installed, new programs, and the queue that puts
//! them on the PC one after another.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use sweep_core::Job;
use sweep_core::catalog::{self, CATEGORIES, Category, PRESETS, PROGRAMS};
use sweep_core::programs::Program;
use sweep_core::winget::identity;
use sweep_core::winget::parse::SearchRow;
use sweep_core::winget::progress::{Phase, State};
use sweep_core::winget::reason::Reason;
use sweep_core::winget::source::{Doubt, Proof};
use sweep_core::winget::updates::{Done, Update};

use crate::installed::pictured;
use crate::lists::row;
use crate::more::noun;
use crate::pages::{BlockOf, DIM, GOOD, PLAIN, Pane, Search, View, WARN, act, cell, column, filled, pair, tool};
use crate::pc::programs::{Here, Order, Trouble};
use crate::state::{App, Tab, later, list};
use crate::words::{Lang, Text, Words};
use crate::{Row, Tool, icons};

/// App Installer, the program that brings winget.
const APP_INSTALLER: &str = "ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1";

/// Short names of the groups, to stand below their cells.
const GROUPS: [Text; CATEGORIES.len()] = [
    Text::new("Браузеры", "Browsers"),
    Text::new("Общение", "Chat"),
    Text::new("Медиа", "Media"),
    Text::new("Документы", "Documents"),
    Text::new("Утилиты", "Utilities"),
    Text::new("Защита", "Security"),
    Text::new("Игры", "Games"),
    Text::new("Разработка", "Code"),
    Text::new("Основа", "Runtimes"),
];

#[derive(Default)]
pub struct Market {
    updates: Option<Result<Vec<Update>, Trouble>>,
    /// The check that is going on: what it does, how many of how many.
    scan: Option<(String, u64, u64)>,
    checked_at: String,
    /// This winget is too old to be relied on.
    old: bool,
    ticks: HashSet<String>,

    here: Option<Here>,
    asking: bool,
    /// What to install, in the order it was ticked: id and name.
    wanted: Vec<(String, String)>,
    pub search: String,
    /// What the whole catalogue has for these words.
    found: Option<(String, Vec<SearchRow>)>,
    searching: bool,
    group: Option<Category>,

    queue: Option<Queue>,
}

/// Programs that are being updated or installed.
struct Queue {
    updates: bool,
    items: Vec<Item>,
    at: usize,
    now: State,
    /// Bytes a second, and the last measurement it comes from.
    speed: f64,
    measured: Option<(Instant, f64)>,
    job: Arc<Job>,
    over: bool,
    /// The user looks at the list meanwhile.
    aside: bool,
}

struct Item {
    order: Order,
    size: f64,
    done: Option<Done>,
}

impl Queue {
    fn failed(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.done.as_ref().is_none_or(|d| !d.ok))
    }

    /// How much of the present program is there, 0 to 1. Windows does not say how far an installer is.
    fn share(&self) -> f32 {
        match self.now.phase {
            Phase::Prepare => 0.0,
            Phase::Download if self.now.total > 0.0 => (self.now.got / self.now.total) as f32 * 0.9,
            Phase::Download => 0.05,
            Phase::Install => 0.95,
        }
    }

    fn whole(&self) -> f32 {
        if self.over { 1.0 } else { (self.at as f32 + self.share()) / self.items.len() as f32 }
    }
}

impl Market {
    pub fn is_working(&self) -> bool {
        self.queue.as_ref().is_some_and(|q| !q.over)
    }

    /// These programs are gone: nothing to update, and they can be installed again. `keys` are theirs in the registry.
    pub fn forget(&mut self, keys: &HashSet<String>) {
        self.here = None;
        if let Some(Ok(list)) = &mut self.updates {
            list.retain(|u| u.program.as_ref().is_none_or(|p| !keys.contains(&p.key)));
        }
    }

    /// The program at hand is finished, then the queue ends.
    pub fn stop(&self) {
        if let Some(q) = &self.queue {
            q.job.cancel();
        }
    }

    /// What stands in the menu next to the section.
    pub fn count(&self, updates: bool) -> Option<String> {
        match &self.queue {
            Some(q) if !q.over && q.updates == updates => {
                Some(format!("{}\u{a0}%", (q.whole() * 100.0).round() as u32))
            }
            _ => None,
        }
    }

    /// Pictures of the first programs that wait for an update.
    pub fn first_pictures(&self, known: &HashMap<String, slint::Image>, most: usize) -> Vec<slint::Image> {
        let updates = self.updates.iter().flatten().flatten().filter(|u| can_update(u));
        updates.filter_map(|u| known.get(&picture_of(u)).cloned()).take(most).collect()
    }

    pub fn updates_found(&self) -> Option<usize> {
        self.updates.as_ref().and_then(|u| u.as_ref().ok()).map(|all| all.iter().filter(|u| can_update(u)).count())
    }

    fn is_wanted(&self, id: &str) -> bool {
        self.wanted.iter().any(|(w, _)| w == id)
    }

    fn state_of(&self, id: &str, name: &str) -> Presence {
        let Some(here) = &self.here else { return Presence::Unknown };
        if here.ids.iter().flatten().any(|(i, _)| i.eq_ignore_ascii_case(id)) {
            return Presence::Installed;
        }
        if identity::store_twin(name, &here.store).is_some() { Presence::FromStore } else { Presence::Absent }
    }

    fn queue_of(&self, updates: bool) -> Option<&Queue> {
        self.queue.as_ref().filter(|q| q.updates == updates && !q.aside)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Unknown,
    Absent,
    Installed,
    /// The website's version would be a second copy.
    FromStore,
}

/// A row of the page that installs programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offered {
    Head(usize),
    Program(usize),
    /// "Look for it in the whole catalogue".
    Everywhere,
    FoundHead,
    Found(usize),
}

fn offered(m: &Market) -> Vec<Offered> {
    let words = m.search.trim().to_lowercase();
    let fits = |p: &catalog::Offer| {
        let there = |s: &str| s.to_lowercase().contains(&words);
        words.is_empty() || there(p.name) || there(p.id) || there(p.about.ru) || there(p.about.en)
    };
    let mut rows = Vec::new();
    for (n, (category, _)) in CATEGORIES.iter().enumerate() {
        if m.group.is_some_and(|g| g != *category) {
            continue;
        }
        let own: Vec<usize> =
            (0..PROGRAMS.len()).filter(|i| PROGRAMS[*i].category == *category && fits(&PROGRAMS[*i])).collect();
        if !own.is_empty() {
            rows.push(Offered::Head(n));
            rows.extend(own.into_iter().map(Offered::Program));
        }
    }
    if !words.is_empty() {
        match &m.found {
            Some((query, found)) if query.to_lowercase() == words => {
                rows.push(Offered::FoundHead);
                rows.extend((0..found.len()).map(Offered::Found));
            }
            _ => rows.push(Offered::Everywhere),
        }
    }
    rows
}

impl App {
    // ---- updates ----

    /// Ask the catalogue what is out of date.
    pub fn check_updates(&mut self) {
        if self.market.scan.is_some() || self.market.is_working() {
            return;
        }
        self.market.scan = Some(("list".into(), 0, 0));
        self.show();
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let job = Job::new(|stage, done, all| {
                let stage = stage.to_string();
                later(move |a| {
                    if a.market.scan.is_some() {
                        a.market.scan = Some((stage, done, all));
                        a.show();
                    }
                });
            });
            let found = pc.updates(&job);
            let (old, stored) = (pc.winget_is_old(), pc.program_updates());
            later(move |a| {
                a.market.scan = None;
                a.market.old = old;
                a.settings.prog_updates.last_check = stored.last_check;
                a.market.checked_at = chrono::Local::now().format("%H:%M").to_string();
                if let Ok(found) = &found {
                    a.load_pictures(found.iter().map(picture_of).collect());
                }
                a.market.updates = Some(found.map(|mut found| {
                    let skip = &a.settings.prog_updates.skip;
                    found.retain(|u| !skip.contains(&u.id));
                    found
                }));
                a.market.ticks.clear();
                a.tell_updates();
                a.show();
            });
        });
    }

    /// Found while the window was away.
    fn tell_updates(&mut self) {
        let (w, n) = (self.words, self.market.updates_found().unwrap_or(0));
        if n > 0 {
            let found = w.count(n, ["обновление", "обновления", "обновлений"], ["update", "updates"]);
            let title = w.t("Для программ есть ", "For your programs: ") + &found;
            self.say_if_hidden(
                "updates",
                &title,
                &w.t("Нажмите, чтобы выбрать, что обновить.", "Press to choose what to update."),
            );
        }
    }

    fn shown_updates(&self) -> &[Update] {
        self.market.updates.as_ref().and_then(|u| u.as_ref().ok()).map_or(&[], Vec::as_slice)
    }

    /// The update in a row. Below those that can be done stands a line of words, then those that Sweep leaves alone.
    fn update_at(&self, row: usize) -> Option<Update> {
        let sure = self.market.updates_found().unwrap_or(0);
        self.shown_updates().get(if row > sure { row - 1 } else { row }).cloned()
    }

    pub fn tick_update(&mut self, n: usize) {
        if self.market.queue_of(true).is_some() {
            return;
        }
        self.chosen = n;
        if let Some(u) = self.update_at(n).filter(can_update)
            && !self.market.ticks.remove(&u.id)
        {
            self.market.ticks.insert(u.id);
        }
        self.show();
    }

    // ---- installs ----

    /// See what is installed already.
    pub fn look_here(&mut self) {
        if self.market.asking {
            return;
        }
        self.market.asking = true;
        self.show();
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let here = pc.here();
            later(move |a| {
                a.market.asking = false;
                a.market.here = Some(here);
                a.show();
            });
        });
    }

    pub fn knows_updates(&self) -> bool {
        self.market.updates.is_some()
    }

    pub fn knows_here(&self) -> bool {
        self.market.here.is_some()
    }

    fn offer(&self, n: usize) -> Option<(String, String)> {
        match offered(&self.market).get(n)? {
            Offered::Program(p) => Some((PROGRAMS[*p].id.into(), PROGRAMS[*p].name.into())),
            Offered::Found(f) => {
                let found = &self.market.found.as_ref()?.1[*f];
                Some((found.id.clone(), found.name.clone()))
            }
            _ => None,
        }
    }

    pub fn tick_offer(&mut self, n: usize) {
        if self.market.queue_of(false).is_some() {
            return;
        }
        self.chosen = n;
        if let Some((id, name)) = self.offer(n) {
            let known = self.market.wanted.len();
            self.market.wanted.retain(|(w, _)| *w != id);
            if self.market.wanted.len() == known
                && !matches!(self.market.state_of(&id, &name), Presence::Installed | Presence::FromStore)
            {
                self.market.wanted.push((id, name));
            }
        }
        self.show();
    }

    /// The row that starts the search was pressed.
    pub fn pick_offer(&mut self, n: usize) -> bool {
        let everywhere =
            self.market.queue_of(false).is_none() && offered(&self.market).get(n) == Some(&Offered::Everywhere);
        if everywhere {
            self.search_everywhere();
        }
        everywhere
    }

    /// A group of the catalogue alone, or everything again.
    pub fn choose_group(&mut self, n: usize) {
        if self.tab == Tab::Install && self.market.queue_of(false).is_none() {
            let to = CATEGORIES.get(n).map(|(c, _)| *c);
            self.market.group = if self.market.group == to { None } else { to };
            self.chosen = 1;
            self.show();
        }
    }

    pub fn search_everywhere(&mut self) {
        let query = self.market.search.trim().to_string();
        if query.is_empty() || self.market.searching {
            return;
        }
        self.market.searching = true;
        self.show();
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let mut found = pc.search(&query);
            found.retain(|f| !PROGRAMS.iter().any(|p| p.id == f.id));
            later(move |a| {
                a.market.searching = false;
                a.market.found = Some((query, found));
                a.show();
            });
        });
    }

    // ---- the queue ----

    fn start_queue(&mut self, updates: bool, orders: Vec<Order>) {
        let w = self.words;
        if orders.is_empty() || self.market.is_working() {
            return;
        }
        if self.installed.is_working() {
            let wait = w.t("Сейчас удаляются программы, подождите", "Programs are being removed, please wait");
            self.lists.note = Some((self.tab, wait));
            self.show();
            return;
        }
        let job = Arc::new(Job::silent());
        let items = orders.iter().map(|o| Item { order: o.clone(), size: 0.0, done: None }).collect();
        self.market.queue = Some(Queue {
            updates,
            items,
            at: 0,
            now: State { phase: Phase::Prepare, got: 0.0, total: 0.0 },
            speed: 0.0,
            measured: None,
            job: Arc::clone(&job),
            over: false,
            aside: false,
        });
        self.lists.note = None;
        self.chosen = 0;
        self.show();
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let mut names = Vec::new();
            for (n, order) in orders.iter().enumerate() {
                if job.cancelled() {
                    break;
                }
                let mut told = Instant::now();
                let mut phase = None;
                let mut sink = |s: State| {
                    // The window needs no more than a dozen of these a second
                    if phase == Some(s.phase) && told.elapsed().as_millis() < 80 {
                        return;
                    }
                    (told, phase) = (Instant::now(), Some(s.phase));
                    later(move |a| a.package_step(n, s));
                };
                let done = pc.package(order, &job, &mut sink);
                if done.ok {
                    names.push(order.title.clone());
                }
                later(move |a| {
                    if let Some(q) = &mut a.market.queue {
                        q.items[n].done = Some(done);
                    }
                    a.show();
                });
            }
            pc.remember_packages(updates, names);
            later(move |a| a.queue_over());
        });
    }

    /// For screenshots: everything is known at once.
    pub fn market_now(&mut self) {
        let found = self.pc.updates(&Job::silent());
        let programs = self.pc.read(Tab::Programs).map(|r| self.take(r)).and(self.installed.icons());
        for file in found.iter().flatten().map(picture_of).chain(programs.into_iter().flatten()) {
            if let Some(points) = self.pc.picture(&file) {
                self.pictures.insert(file, slint::Image::from_rgba8(points));
            }
        }
        self.market.updates = Some(found);
        self.market.checked_at = "14:30".into();
        self.market.here = Some(self.pc.here());
        self.market.wanted.clear();
        self.market.queue = None;
    }

    /// For screenshots: the queue in the middle of its work, or at its end.
    pub fn queue_now(&mut self, over: bool) {
        let done = |ok, reason, after: &str| Done { ok, reason, code: 0, after: after.into(), over: false };
        let items = self
            .shown_updates()
            .iter()
            .take(4)
            .enumerate()
            .map(|(n, u)| Item {
                order: Order { id: u.id.clone(), title: u.title.clone(), update: Some(u.clone()) },
                size: if n < 2 || over { (151 - n * 30) as f64 * 1_048_576.0 } else { 0.0 },
                done: match (n, over) {
                    (3, true) => Some(done(false, Some(Reason::Running), "")),
                    (0, _) | (_, true) => Some(done(true, None, &u.available)),
                    _ => None,
                },
            })
            .collect();
        let now = State { phase: Phase::Download, got: 78.0 * 1_048_576.0, total: 121.0 * 1_048_576.0 };
        self.market.queue = Some(Queue {
            updates: true,
            items,
            at: 1,
            now,
            speed: 8.4 * 1_048_576.0,
            measured: None,
            job: Arc::new(Job::silent()),
            over,
            aside: false,
        });
        self.chosen = if over { 3 } else { 1 };
        self.show();
    }

    fn package_step(&mut self, n: usize, s: State) {
        let Some(q) = &mut self.market.queue else { return };
        if q.at != n {
            // The one the queue works on stands chosen, unless the user looks at another
            if self.chosen == q.at && !q.aside {
                self.chosen = n;
            }
            (q.at, q.speed, q.measured) = (n, 0.0, None);
        }
        // winget gives percent with a total of 100 where it knows no sizes
        let sized = s.total > 1000.0;
        if sized {
            q.items[n].size = s.total;
        }
        if s.phase == Phase::Download && sized {
            let now = Instant::now();
            match q.measured {
                Some((when, got)) if now.duration_since(when).as_secs_f64() > 0.7 => {
                    let speed = (s.got - got).max(0.0) / now.duration_since(when).as_secs_f64();
                    q.speed = if q.speed > 0.0 { q.speed * 0.6 + speed * 0.4 } else { speed };
                    q.measured = Some((now, s.got));
                }
                None => q.measured = Some((now, s.got)),
                _ => {}
            }
        }
        q.now = s;
        self.show();
    }

    fn queue_over(&mut self) {
        let Some(q) = &mut self.market.queue else { return };
        q.over = true;
        let done: HashSet<&str> =
            q.items.iter().filter(|i| i.done.as_ref().is_some_and(|d| d.ok)).map(|i| i.order.id.as_str()).collect();
        if q.updates {
            if let Some(Ok(list)) = &mut self.market.updates {
                list.retain(|u| !done.contains(u.id.as_str()));
            }
            self.market.ticks.retain(|id| !done.contains(id.as_str()));
        } else {
            self.market.wanted.retain(|(id, _)| !done.contains(id.as_str()));
        }
        let (updates, failed) = (q.updates, q.failed().count());
        let title = match (updates, failed) {
            (true, 0) => self.words.t("Программы обновлены", "The programs are updated"),
            (false, 0) => self.words.t("Программы установлены", "The programs are installed"),
            _ => self.words.t("Не всё получилось: ", "Some did not work: ") + &failed.to_string(),
        };
        let text = self.words.t("Нажмите, чтобы посмотреть.", "Press to see.");
        self.say_if_hidden(if updates { "updates" } else { "install" }, &title, &text);
        let Some(q) = &self.market.queue else { return };
        // Nobody looks at the queue: one line is enough when everything went well
        if q.aside && q.failed().count() == 0 {
            let (w, updates, n) = (self.words, q.updates, q.items.len());
            let text = if updates {
                w.t("Обновлено программ: ", "Updated: ")
            } else {
                w.t("Установлено программ: ", "Installed: ")
            };
            self.lists.note = Some((if updates { Tab::Updates } else { Tab::Install }, text + &n.to_string()));
            self.market.queue = None;
        }
        // What is installed now is read again
        self.look_here();
        self.show();
    }

    pub fn market_act(&mut self, id: &str) -> bool {
        let w = self.words;
        let order = |u: Update| Order { id: u.id.clone(), title: u.title.clone(), update: Some(u) };
        let fresh = |(id, title): (String, String)| Order { id, title, update: None };
        match id {
            "updates-all" | "updates-ticked" => {
                let all = id == "updates-all";
                let wanted = |u: &&Update| {
                    can_update(u) && if all { !wants_own_tick(u) } else { self.market.ticks.contains(&u.id) }
                };
                let orders = self.shown_updates().iter().filter(wanted).cloned().map(order).collect();
                self.start_queue(true, orders);
            }
            "update-one" => {
                let one = self.update_at(self.chosen).filter(can_update);
                self.start_queue(true, one.into_iter().map(order).collect());
            }
            "update-site" => {
                let program = self.update_at(self.chosen).and_then(|u| u.program);
                program.iter().filter_map(own_site).for_each(|site| self.pc.open(site));
            }
            "update-skip" => {
                if let (Some(u), Some(Ok(list))) = (self.update_at(self.chosen), &mut self.market.updates) {
                    list.retain(|other| other.id != u.id);
                    self.market.ticks.remove(&u.id);
                    self.settings.prog_updates.skip.push(u.id);
                    self.pc.save(&self.settings);
                    let hidden = w.t("Больше не предлагаю обновлять ", "No longer offered: ") + &u.title;
                    self.lists.note = Some((Tab::Updates, hidden));
                }
            }
            "updates-hidden" => {
                self.settings.prog_updates.skip.clear();
                self.pc.save(&self.settings);
                self.check_updates();
            }
            "update-notes" => {
                if let Some(u) = self.update_at(self.chosen) {
                    let page = [&u.package.notes_url, &u.package.homepage].into_iter().find(|l| !l.is_empty());
                    page.into_iter().for_each(|link| self.pc.open(link));
                }
            }
            "store-updates" => self.pc.open("ms-windows-store://downloadsandupdates"),
            "get-winget" => self.pc.open(APP_INSTALLER),
            "install-ticked" => {
                let wanted = self.market.wanted.clone();
                self.start_queue(false, wanted.into_iter().map(fresh).collect());
            }
            "install-one" => {
                let one = self.offer(self.chosen);
                self.start_queue(false, one.into_iter().map(fresh).collect());
            }
            "install-none" => self.market.wanted.clear(),
            "install-group" => self.market.group = None,
            "queue-stop" => self.market.stop(),
            "queue-aside" | "queue-back" => {
                if let Some(q) = &mut self.market.queue {
                    q.aside = !q.aside;
                }
                self.chosen = 0;
            }
            "queue-done" => {
                self.market.queue = None;
                self.chosen = 0;
            }
            "queue-again" => {
                let Some(q) = self.market.queue.take() else { return true };
                let orders = q.failed().map(|i| i.order.clone()).collect();
                self.start_queue(q.updates, orders);
            }
            _ => {
                let Some(preset) = PRESETS.iter().find(|p| id.strip_prefix("preset-") == Some(p.id)) else {
                    return false;
                };
                let missing: Vec<(String, String)> = PROGRAMS
                    .iter()
                    .filter(|p| preset.programs.contains(&p.id))
                    .filter(|p| matches!(self.market.state_of(p.id, p.name), Presence::Absent | Presence::Unknown))
                    .map(|p| (p.id.to_string(), p.name.to_string()))
                    .collect();
                if missing.is_empty() {
                    let all = w.t("Всё из этого набора уже установлено", "Everything in this set is installed");
                    self.lists.note = Some((Tab::Install, all));
                }
                self.market.wanted.retain(|(id, _)| !missing.iter().any(|(m, _)| m == id));
                self.market.wanted.extend(missing);
                self.market.group = None;
            }
        }
        self.show();
        true
    }
}

fn picture_of(u: &Update) -> String {
    match (&u.program, &u.store) {
        (Some(p), _) => p.icon.clone(),
        (None, Some(s)) => s.icon.as_ref().map(|i| i.to_string_lossy().into_owned()).unwrap_or_default(),
        (None, None) => String::new(),
    }
}

/// 8 to 9 changes more than 8.6 to 8.7.
fn is_large(u: &Update) -> bool {
    let first = |v: &str| v.split('.').next().and_then(|n| n.trim().parse::<u32>().ok());
    matches!((first(&u.current), first(&u.available)), (Some(a), Some(b)) if a < b)
}

/// Only what has a proof, see `core/src/winget/source.rs`.
fn can_update(u: &Update) -> bool {
    u.doubt.is_none() && u.proof.is_some()
}

/// A large step of a program that is not on Sweep's list: "Update all" leaves it to the user.
fn wants_own_tick(u: &Update) -> bool {
    is_large(u) && u.proof != Some(Proof::Listed)
}

/// The site the installed program names as its own.
fn own_site(p: &Program) -> Option<&str> {
    p.urls.iter().map(String::as_str).find(|u| u.starts_with("https://") || u.starts_with("http://"))
}

// ---- the pages ----

pub fn updates_page(app: &App) -> View {
    if let Some(q) = app.market.queue_of(true) {
        return queue_page(app, q);
    }
    let w = app.words;
    let m = &app.market;
    let all = app.shown_updates();
    let found: Vec<&Update> = all.iter().filter(|u| can_update(u)).collect();
    let left: Vec<&Update> = all.iter().filter(|u| !can_update(u)).collect();
    let ticked = m.ticks.len();
    // The line of words between the two lists cannot be chosen
    let chosen = app.chosen + usize::from(app.chosen == found.len());
    let mut v = View {
        tools: vec![tool("look", icons::REFRESH_CW, w.t("Проверить снова", "Check again"), m.scan.is_none())],
        number: found.len().to_string(),
        say: noun(
            w,
            found.len(),
            ["обновление доступно", "обновления доступны", "обновлений доступно"],
            ["update available", "updates available"],
        ),
        say_more: if ticked > 0 {
            format!("{} {ticked}", w.t("выбрано", "chosen"))
        } else {
            w.t("отметьте нужные или обновите всё сразу", "tick some or update everything at once")
        },
        columns: vec![
            column(&w.t("Программа", "Program"), 0.0, false),
            column(&w.t("Сейчас", "Now"), 114.0, false),
            column(&w.t("Новая", "New"), 114.0, false),
            column(&w.t("Состояние", "State"), 158.0, true),
        ],
        pictures: true,
        chosen: Some(chosen),
        remark: {
            let sources = w
                .t("Только с адресов авторов, с проверкой SHA-256", "From the makers' addresses only, SHA-256 checked");
            let checked = w.t(". Проверено в ", ". Checked at ") + &m.checked_at;
            if m.checked_at.is_empty() { sources } else { sources + &checked }
        },
        cells_press: true,
        framed: Some(chosen).filter(|n| *n < found.len()),
        columns_of_cells: found.len().max(22),
        ..View::default()
    };
    let daily = app.settings.prog_updates.auto;
    let label = if daily {
        w.t("Проверяется раз в день", "Checked once a day")
    } else {
        w.t("Проверять раз в день", "Check once a day")
    };
    v.tools.push(tool("updates-daily", if daily { icons::CHECK_CHECK } else { icons::TIMER }, label, true));
    let hidden = app.settings.prog_updates.skip.len();
    if hidden > 0 {
        let label = format!("{} {hidden}", w.t("Вернуть скрытые:", "Show hidden:"));
        v.tools.push(tool("updates-hidden", icons::ROTATE_CCW, label, m.scan.is_none()));
    }
    back_to_queue(app, true, &mut v);
    v.cells = found.iter().map(|u| if m.ticks.contains(&u.id) { 9 } else { 1 }).collect();
    if let Some((stage, done, all)) = &m.scan {
        (v.number, v.say) = ("0".into(), w.t("Ищу обновления", "Looking for updates"));
        v.framed = None;
        v.cells = filled(22, *done as f32 / (*all).max(1) as f32, 1);
        v.columns_of_cells = 22;
        v.say_more = match stage.as_str() {
            "details" => {
                format!(
                    "{} {done} {} {all}",
                    w.t("проверяю источник и автора:", "checking source and author:"),
                    w.t("из", "of")
                )
            }
            "match" => w.t("сверяю с установленными программами", "matching with installed programs"),
            _ => w.t("сверяю программы с каталогом winget", "comparing with the winget catalogue"),
        };
        v.empty = String::new();
        v.remark = w.t("Каталог winget от Microsoft", "The winget catalogue of Microsoft");
        return v;
    }
    match &m.updates {
        None => {
            v.say_more = w.t("ещё не проверено", "not checked yet");
            return v;
        }
        Some(Err(Trouble::NoWinget)) => {
            no_winget(w, &mut v);
            return v;
        }
        Some(Err(Trouble::Failed(e))) => {
            (v.number, v.say) = ("0".into(), w.t("Проверить не вышло", "The check did not work"));
            v.say_more = reason_text(w, e.reason, e.code);
            v.acts = vec![act("look", w.t("Проверить ещё раз", "Check again"), true)];
            v.empty = if m.old {
                w.t(
                    "На этом компьютере старый winget. Обновите «Установщик приложений» в Microsoft Store.",
                    "This PC has an old winget. Update App Installer in Microsoft Store.",
                )
            } else {
                e.said.clone()
            };
            v.columns.clear();
            v.columns.push(column("", 0.0, false));
            return v;
        }
        Some(Ok(_)) => {}
    }
    if found.is_empty() {
        v.say = w.t("Всё обновлено", "Everything is up to date");
        v.say_more = w.t("у программ последние версии", "programs have their newest versions");
        v.cells = vec![7; 22];
        (v.columns_of_cells, v.cells_press) = (22, false);
        v.empty = w.t(
            "winget знает не все программы, остальные обновляются сами",
            "winget does not know every program, the others update themselves",
        );
        if left.is_empty() {
            return v;
        }
    }
    let can = found.iter().filter(|u| !wants_own_tick(u)).count();
    let free = !m.is_working();
    if ticked > 0 && free {
        v.acts = vec![act("updates-ticked", w.t("Обновить выбранные", "Update chosen"), true)];
    } else if can > 0 && free {
        v.acts = vec![act("updates-all", w.t("Обновить всё", "Update all"), true)];
    }
    let line = |u: &Update, tick: i32, (state, tone): (String, i32)| {
        let new = if can_update(u) { PLAIN } else { DIM };
        let cells = vec![cell(u.current.clone(), DIM), cell(u.available.clone(), new), cell(state, tone)];
        Row { tick, cells: list(cells), ..pictured(app, &picture_of(u), row(called(u), -1)) }
    };
    let sure = found.iter().map(|u| {
        let state = if u.running {
            (w.t("открыта", "open"), WARN)
        } else if wants_own_tick(u) {
            (w.t("крупное, отметьте сами", "major, tick it yourself"), DIM)
        } else if is_large(u) {
            (w.t("крупное обновление", "major update"), DIM)
        } else {
            (String::new(), DIM)
        };
        line(u, i32::from(m.ticks.contains(&u.id)), state)
    });
    v.rows = sure.collect();
    if !left.is_empty() {
        let name = w.t("Эти Sweep не обновляет", "These Sweep leaves alone");
        v.rows.push(Row { head: true, ..row(name, -1) });
        v.rows.extend(left.iter().map(|u| line(u, 3, (in_short(w, u), DIM))));
    }
    v.pane = app.update_at(chosen).map(|u| update_pane(app, &u));
    v
}

/// What is left alone goes by the name the user knows from Windows, for the catalogue may mean something else.
fn called(u: &Update) -> String {
    if can_update(u) || u.installed_name.is_empty() { u.title.clone() } else { u.installed_name.clone() }
}

/// Why Sweep leaves it alone, for the list.
fn in_short(w: Words, u: &Update) -> String {
    match u.doubt {
        Some(Doubt::Store) => w.t("из Microsoft Store", "from Microsoft Store"),
        Some(Doubt::Itself) => w.t("обновляется сама", "updates itself"),
        Some(Doubt::Edition | Doubt::Name | Doubt::Nobody) => w.t("другая программа?", "another program?"),
        Some(Doubt::Author) => w.t("другой автор", "another author"),
        Some(Doubt::Line) => w.t("другая ветка", "another line"),
        Some(Doubt::Early) => w.t("пробная версия", "a trial version"),
        Some(Doubt::Address) => w.t("источник не подтверждён", "source not proven"),
        Some(Doubt::Unchecked) | None => w.t("файл не проверить", "cannot be checked"),
    }
}

/// The same in whole sentences.
fn at_length(w: Words, u: &Update) -> String {
    let (mine, theirs) = (&u.installed_name, &u.title);
    match u.doubt {
        Some(Doubt::Store) => w.t(
            "Программа из Microsoft Store и обновляется там. Версия с сайта встала бы второй копией.",
            "The program came from Microsoft Store and is updated there. The website's version would be a second copy.",
        ),
        Some(Doubt::Itself) => w.t(
            "Эта программа обновляется сама, вместе с Windows или своим обновлением. Второе поверх только мешает.",
            "It updates itself, together with Windows or on its own. A second hand would only be in the way.",
        ),
        Some(Doubt::Nobody) => w.t(
            "В списке программ Windows её нет, поэтому сверить не с чем.",
            "Windows does not list this program, so there is nothing to compare it with.",
        ),
        Some(Doubt::Author) if !u.installed_owner.is_empty() && !u.catalogue_owner.is_empty() => match w.0 {
            Lang::Ru => format!(
                "Это другая программа: ваша от {}, а в каталоге от {}. Она заменила бы вашу, поэтому Sweep её не ставит.",
                u.installed_owner, u.catalogue_owner
            ),
            Lang::En => format!(
                "This is another program: yours is by {}, the catalogue's by {}. It would replace yours, so Sweep does not install it.",
                u.installed_owner, u.catalogue_owner
            ),
        },
        Some(Doubt::Author) => w.t(
            "В каталоге программа с таким же названием, но от другого автора.",
            "The catalogue has a program with the same name by another author.",
        ),
        Some(Doubt::Edition | Doubt::Name) => match w.0 {
            Lang::Ru => {
                format!("У вас «{mine}», а в каталоге «{theirs}». Sweep не уверен, что это одна и та же программа.")
            }
            Lang::En => {
                format!("You have {mine}, the catalogue has {theirs}. Sweep is not sure that they are the same.")
            }
        },
        Some(Doubt::Line) => match w.0 {
            Lang::Ru => format!("У вас «{mine}», а в каталоге «{theirs}»: другая ветка или другой язык."),
            Lang::En => format!("You have {mine}, the catalogue has {theirs}: another line or another language."),
        },
        Some(Doubt::Early) => w.t(
            "Новая версия пробная. Sweep предлагает только готовые.",
            "The new version is a trial one. Sweep offers finished versions only.",
        ),
        Some(Doubt::Address) => match w.0 {
            Lang::Ru => format!(
                "Каталог скачивает её с {}. Подтвердить, что это адрес автора, не удалось. Новую версию берите на сайте программы.",
                u.host
            ),
            Lang::En => format!(
                "The catalogue downloads it from {}. Sweep cannot prove that this is its maker's address. Get the new version from the program's site.",
                u.host
            ),
        },
        Some(Doubt::Unchecked) | None => w.t(
            "В каталоге нет контрольной суммы или защищённого адреса, проверить файл нечем.",
            "The catalogue has no checksum or no encrypted address, so the file cannot be checked.",
        ),
    }
}

fn update_pane(app: &App, u: &Update) -> Pane {
    let w = app.words;
    let mut pairs = vec![
        pair(w.t("Сейчас", "Now"), u.current.clone()),
        pair(w.t("Новая", "New"), u.available.clone()),
        pair(w.t("Источник", "Source"), u.host.split('/').next().unwrap_or_default().into()),
    ];
    pairs.retain(|p| !p.value.is_empty());
    let mut acts = vec![act("update-skip", w.t("Не предлагать", "Do not offer"), false)];
    let note = if can_update(u) {
        let proof = match u.proof {
            Some(Proof::SameSite) => {
                w.t("Адрес автора, его же называет сама программа: ", "The maker's address, the program names it too: ")
            }
            _ => w.t("Адрес автора проверен: ", "The maker's own address: "),
        };
        let notes: String = u.package.notes.chars().take(700).collect();
        let more = if notes.len() < u.package.notes.len() { "…" } else { "" };
        let open = w.t(
            "Программа открыта. Закройте её, иначе обновление может не встать.",
            "The program is open. Close it, or the update may not take.",
        );
        let rest = if u.running { open } else { notes + more };
        if !u.package.notes_url.is_empty() || !u.package.homepage.is_empty() {
            acts.push(act("update-notes", w.t("Что нового", "What is new"), false));
        }
        if !app.market.is_working() {
            acts.push(act("update-one", w.t("Обновить только эту", "Update only this one"), false));
        }
        format!("{proof}{}\n\n{rest}", u.host).trim_end().to_string()
    } else {
        if u.doubt == Some(Doubt::Store) {
            acts.push(act("store-updates", w.t("Открыть Microsoft Store", "Open Microsoft Store"), false));
        } else if u.program.as_ref().is_some_and(|p| own_site(p).is_some()) {
            acts.push(act("update-site", w.t("Сайт программы", "The program's site"), false));
        }
        at_length(w, u)
    };
    Pane {
        title: called(u),
        text: if can_update(u) { u.package.publisher.clone() } else { String::new() },
        picture: app.pictures.get(&picture_of(u)).cloned(),
        pairs,
        note,
        acts,
        ..Pane::default()
    }
}

fn no_winget(w: Words, v: &mut View) {
    (v.number, v.say) = ("0".into(), w.t("На компьютере нет winget", "There is no winget on this PC"));
    v.say_more = w.t("он входит в «Установщик приложений»", "it comes with App Installer");
    v.acts = vec![act("get-winget", w.t("Открыть Microsoft Store", "Open Microsoft Store"), true)];
    v.empty = w.t(
        "winget это менеджер программ от Microsoft. Поставьте «Установщик приложений» и проверьте снова.",
        "winget is Microsoft's package manager. Get App Installer and check again.",
    );
}

/// The user looks at the list while the queue works.
fn back_to_queue(app: &App, updates: bool, v: &mut View) {
    if let Some(q) = app.market.queue.as_ref().filter(|q| q.updates == updates && q.aside) {
        let w = app.words;
        let label = if q.over {
            w.t("Что не получилось", "What did not work")
        } else {
            w.t("К очереди", "To the queue")
        };
        v.tools.insert(0, tool("queue-back", icons::DOWNLOAD, label, true));
    }
}

pub fn install_page(app: &App) -> View {
    if let Some(q) = app.market.queue_of(false) {
        return queue_page(app, q);
    }
    let w = app.words;
    let m = &app.market;
    let rows = offered(m);
    let chosen = m.wanted.len();
    let mut v = View {
        tools: vec![Tool {
            menu: true,
            ..tool("presets", icons::LIST_CHECKS, w.t("Готовые наборы", "Ready-made sets"), true)
        }],
        menu: PRESETS
            .iter()
            .map(|p| {
                let label = format!("{} ({})", w.of(&p.name), p.programs.len());
                act(&format!("preset-{}", p.id), label, false)
            })
            .collect(),
        search: Some(Search {
            text: m.search.clone(), hint: w.t("Поиск в каталоге", "Search the catalogue")
        }),
        number: PROGRAMS.len().to_string(),
        say: noun(
            w,
            PROGRAMS.len(),
            ["программа в каталоге", "программы в каталоге", "программ в каталоге"],
            ["program to choose from", "programs to choose from"],
        ),
        say_more: w.t("скачиваются с сайтов их авторов", "downloaded from their makers' own sites"),
        columns: vec![
            column(&w.t("Программа", "Program"), 218.0, false),
            column(&w.t("Что это", "What it is"), 0.0, false),
            column(&w.t("Состояние", "State"), 104.0, true),
        ],
        blocks: groups(app),
        block_columns: 5,
        block_lines: 2,
        blocks_press: true,
        chosen: Some(app.chosen),
        remark: w.t("Каталог winget, проверка SHA-256", "The winget catalogue, SHA-256 checked"),
        ..View::default()
    };
    back_to_queue(app, false, &mut v);
    if m.group.is_some() {
        v.tools.push(tool("install-group", icons::CHEVRON_LEFT, w.t("Все группы", "All groups"), true));
    }
    if chosen > 0 {
        v.number = chosen.to_string();
        v.say = noun(
            w,
            chosen,
            ["программа выбрана", "программы выбраны", "программ выбрано"],
            ["program chosen", "programs chosen"],
        );
        v.say_more = w.t("встанут по очереди, без окон", "installed one after another, without windows");
        v.acts = vec![act("install-none", w.t("Снять выбор", "Clear"), false)];
        if !m.is_working() {
            v.acts.push(act("install-ticked", w.t("Установить выбранные", "Install chosen"), true));
        }
    } else if m.here.is_none() {
        v.say_more = w.t("смотрю, что уже установлено", "looking what is installed already");
    } else if m.here.as_ref().is_some_and(|h| h.ids.is_none()) {
        no_winget(w, &mut v);
    }
    let about = |a: &str, b: (String, i32)| list(vec![cell(a.to_string(), DIM), cell(b.0, b.1)]);
    let program = |id: &str, name: &str, text: &str, version: &str| {
        let presence = m.state_of(id, name);
        let state = match presence {
            Presence::Installed => (w.t("установлено", "installed"), PLAIN),
            Presence::FromStore => (w.t("есть из Store", "from Store"), PLAIN),
            _ => (version.to_string(), DIM),
        };
        Row {
            tick: match presence {
                Presence::Installed | Presence::FromStore => 2,
                _ => i32::from(m.is_wanted(id)),
            },
            cells: about(text, state),
            ..row(name.to_string(), -1)
        }
    };
    let head = |name: String| Row { head: true, ..row(name, -1) };
    v.rows = rows
        .iter()
        .map(|r| match r {
            Offered::Head(n) => head(w.of(&CATEGORIES[*n].1).into()),
            Offered::Program(n) => {
                let p = &PROGRAMS[*n];
                program(p.id, p.name, w.of(&p.about), "")
            }
            Offered::Everywhere => Row {
                leads: !m.searching,
                icon: icons::SEARCH.into(),
                cells: about(&w.quoted(m.search.trim()), (String::new(), DIM)),
                ..row(
                    if m.searching {
                        w.t("Ищу в каталоге winget", "Searching winget")
                    } else {
                        w.t("Искать во всём каталоге", "Search the whole catalogue")
                    },
                    -1,
                )
            },
            Offered::FoundHead => head(if m.found.as_ref().is_some_and(|(_, f)| f.is_empty()) {
                w.t("Больше в каталоге ничего нет", "The catalogue has nothing more")
            } else {
                w.t("Во всём каталоге winget", "In the whole winget catalogue")
            }),
            Offered::Found(n) => {
                let Some((_, found)) = &m.found else { return Row::default() };
                program(&found[*n].id, &found[*n].name, &found[*n].id, &found[*n].version)
            }
        })
        .collect();
    let of = |id: &str, name: &str, text: String| {
        let presence = m.state_of(id, name);
        let free = matches!(presence, Presence::Absent | Presence::Unknown);
        Pane {
            title: name.to_string(),
            text,
            note: match presence {
                Presence::Installed => w.t(
                    "Уже установлена. Новые версии появляются в разделе «Обновления».",
                    "Already installed. New versions appear on the Updates page.",
                ),
                Presence::FromStore => w.t(
                    "Уже стоит из Microsoft Store. Версия с сайта была бы второй копией.",
                    "Already here from Microsoft Store. The website's version would be a second copy.",
                ),
                _ => w.t(
                    "Sweep проверит, что установщик лежит у автора программы, и сверит контрольную сумму. Если подтвердить не выйдет, ничего не скачает.",
                    "Sweep makes sure that the installer comes from the program's maker and compares its checksum. Without proof nothing is downloaded.",
                ),
            },
            acts: if free && !m.is_working() {
                vec![act("install-one", w.t("Установить только эту", "Install only this one"), false)]
            } else {
                Vec::new()
            },
            ..Pane::default()
        }
    };
    v.pane = Some(match rows.get(app.chosen) {
        Some(Offered::Program(n)) => of(PROGRAMS[*n].id, PROGRAMS[*n].name, w.of(&PROGRAMS[*n].about).into()),
        Some(Offered::Found(n)) if m.found.is_some() => {
            let f = &m.found.as_ref().map(|(_, f)| f[*n].clone()).unwrap_or(SearchRow {
                name: String::new(),
                id: String::new(),
                version: String::new(),
            });
            of(&f.id, &f.name, f.id.clone())
        }
        _ => Pane {
            title: w.t("Каталог", "The catalogue"),
            text: w.t(
                "Отметьте программы или возьмите готовый набор. Чего нет в списке, найдёт поиск: наберите название и нажмите Enter.",
                "Tick programs or take a ready-made set. What is not in the list can be searched: type a name and press Enter.",
            ),
            ..Pane::default()
        },
    });
    v
}

/// The groups of the catalogue as blocks of cells: installed ones pale, chosen ones with a check mark.
fn groups(app: &App) -> Vec<BlockOf> {
    let (w, m) = (app.words, &app.market);
    CATEGORIES
        .iter()
        .zip(&GROUPS)
        .map(|((category, _), name)| BlockOf {
            label: w.of(name).into(),
            strong: m.group == Some(*category),
            cells: PROGRAMS
                .iter()
                .filter(|p| p.category == *category)
                .map(|p| match m.state_of(p.id, p.name) {
                    _ if m.is_wanted(p.id) => 9,
                    Presence::Installed | Presence::FromStore => 2,
                    _ => 5,
                })
                .collect(),
        })
        .collect()
}

fn queue_page(app: &App, q: &Queue) -> View {
    let w = app.words;
    let all = q.items.len();
    let mut v = View {
        title: if q.updates { w.t("Обновления", "Updates") } else { w.t("Установка", "Install") },
        tools: vec![tool(
            if q.over { "queue-done" } else { "queue-aside" },
            icons::CHEVRON_LEFT,
            if q.updates { w.t("К списку", "To the list") } else { w.t("Каталог", "Catalogue") },
            true,
        )],
        columns: vec![
            column(&w.t("Программа", "Program"), 0.0, false),
            column(&w.t("Источник", "Source"), 150.0, false),
            column(&w.t("Размер", "Size"), 80.0, true),
            column(&w.t("Состояние", "State"), 170.0, true),
        ],
        block_lines: 2,
        pictures: true,
        chosen: Some(app.chosen),
        remark: w.t("Официальные сайты, проверка SHA-256", "Official sites, SHA-256 checked"),
        ..View::default()
    };
    // As many blocks as can be told apart, around the program at hand
    let shown = all.min(6);
    let first = q.at.saturating_sub(shown / 2).min(all - shown);
    v.block_columns = 36 / shown;
    let cells = v.block_columns * 2;
    v.blocks = (first..first + shown)
        .map(|n| {
            let i = &q.items[n];
            let now = n == q.at && !q.over && i.done.is_none();
            BlockOf {
                label: i.order.title.clone(),
                strong: now,
                cells: match &i.done {
                    Some(d) if d.ok => vec![2; cells],
                    Some(_) => vec![5; cells],
                    None if now => filled(cells, q.share(), 1),
                    None => vec![0; cells],
                },
            }
        })
        .collect();
    let good = q.items.iter().filter(|i| i.done.as_ref().is_some_and(|d| d.ok)).count();
    let failed = q.failed().count();
    let done_of =
        if q.updates { w.t("Обновлено", "Updated") } else { w.t("Установлено", "Installed") };
    v.facts = vec![pair(done_of, format!("{good} {} {all}", w.t("из", "of")))];
    if q.over {
        v.number = good.to_string();
        v.number_tail = format!("{} {all}", w.t("из", "of"));
        v.say = match (failed, q.updates) {
            (0, true) => w.t("Обновление завершено", "The update is finished"),
            (0, false) => w.t("Установка завершена", "The installation is finished"),
            _ if q.job.cancelled() => w.t("Остановлено", "Stopped"),
            _ => w.t("Не всё получилось", "Not everything worked"),
        };
        let restart = q.items.iter().any(|i| i.done.as_ref().is_some_and(|d| d.reason == Some(Reason::Reboot)));
        v.say_more = if restart {
            w.t("перезагрузите компьютер, когда будет удобно", "restart the PC when it suits you")
        } else if failed > 0 {
            w.t("причина рядом с программой", "the reason stands next to the program")
        } else {
            w.t("всё готово", "all done")
        };
        v.acts = vec![act("queue-done", w.t("Готово", "Done"), true)];
        if failed > 0 {
            v.acts.insert(0, act("queue-again", w.t("Повторить", "Try again"), false));
        }
    } else {
        let name = q.items.get(q.at).map(|i| i.order.title.clone()).unwrap_or_default();
        v.number = format!("{}\u{a0}%", (q.share() * 100.0).round() as u32);
        v.say = name;
        v.say_more = now_text(w, q);
        let left = all - q.at - 1;
        if left > 0 {
            v.corner = w.t("В очереди ", "Waiting: ") + &left.to_string();
            if q.job.cancelled() {
                v.say_more = w.t("остановлю после этой программы", "stopping after this program");
            } else {
                v.acts = vec![act("queue-stop", w.t("Остановить после этой", "Stop after this one"), false)];
            }
        }
        v.facts.push(pair(w.t("Всего", "In all"), format!("{}\u{a0}%", (q.whole() * 100.0).round() as u32)));
    }
    v.rows = q
        .items
        .iter()
        .enumerate()
        .map(|(n, i)| {
            let (state, tone) = item_state(w, q, n);
            let host = i.order.update.as_ref().map(|u| u.host.clone()).unwrap_or_else(|| "winget".into());
            let size = if i.size > 0.0 { w.size(i.size as u64) } else { String::new() };
            let file = i.order.update.as_ref().map(picture_of).unwrap_or_default();
            Row {
                cells: list(vec![cell(host, DIM), cell(size, DIM), cell(state, tone)]),
                ..pictured(app, &file, row(i.order.title.clone(), -1))
            }
        })
        .collect();
    v.pane = q.items.get(app.chosen).map(|i| Pane {
        title: i.order.title.clone(),
        text: i.order.update.as_ref().map(|u| format!("{} → {}", u.current, u.available)).unwrap_or_default(),
        note: match &i.done {
            Some(Done { reason: Some(r), code, .. }) => reason_text(w, *r, *code),
            Some(d) if !d.after.is_empty() => w.t("Стоит версия ", "The version is now ") + &d.after,
            Some(_) => w.t("Готово.", "Done."),
            None if app.chosen == q.at && !q.over => now_text(w, q),
            None if q.over => w.t("До этой программы очередь не дошла.", "The queue did not get to this one."),
            None => w.t("Ждёт своей очереди.", "Waiting for its turn."),
        },
        ..Pane::default()
    });
    v
}

/// What happens to the program at hand.
fn now_text(w: Words, q: &Queue) -> String {
    let State { phase, got, total } = q.now;
    match phase {
        Phase::Prepare => w.t("готовлю", "getting ready"),
        Phase::Install => w.t("устанавливается, это может занять минуту", "installing, this may take a minute"),
        Phase::Download if total > 1000.0 => {
            let mut s = format!(
                "{} {} {} {}",
                w.t("скачиваю", "downloading"),
                w.size(got as u64),
                w.t("из", "of"),
                w.size(total as u64)
            );
            if q.speed > 1000.0 {
                s += &format!(", {}/{}", w.size(q.speed as u64), w.t("с", "s"));
            }
            s
        }
        Phase::Download => w.t("скачиваю", "downloading"),
    }
}

fn item_state(w: Words, q: &Queue, n: usize) -> (String, i32) {
    match &q.items[n].done {
        Some(Done { ok: true, reason: None, .. }) => (
            if q.updates { w.t("обновлено", "updated") } else { w.t("установлено", "installed") },
            GOOD,
        ),
        Some(Done { ok, reason, .. }) => (short_reason(w, *ok, *reason), WARN),
        None if q.over => (w.t("не начато", "not started"), DIM),
        None if n == q.at => (
            match q.now.phase {
                Phase::Prepare => w.t("готовится", "getting ready"),
                Phase::Download => w.t("скачивается", "downloading"),
                Phase::Install => w.t("устанавливается", "installing"),
            },
            PLAIN,
        ),
        None => (w.t("в очереди", "waiting"), DIM),
    }
}

fn short_reason(w: Words, ok: bool, reason: Option<Reason>) -> String {
    match reason {
        Some(Reason::Reboot | Reason::RebootFirst) => w.t("нужна перезагрузка", "restart needed"),
        Some(Reason::RestartApp) => w.t("закройте и откройте", "close and open it"),
        Some(Reason::UpToDate) => w.t("уже новая", "already new"),
        Some(Reason::Already) => w.t("уже стояла", "was installed"),
        Some(Reason::Running | Reason::InUse) => w.t("закройте программу", "close the program"),
        Some(Reason::Cancel) => w.t("отменено", "cancelled"),
        Some(Reason::Network | Reason::Net) => w.t("нет связи", "no connection"),
        Some(Reason::Download | Reason::Gone | Reason::Server) => w.t("не скачалась", "not downloaded"),
        _ if ok => w.t("готово", "done"),
        _ => w.t("не получилось", "did not work"),
    }
}

/// Why something did not work, and what to do about it.
fn reason_text(w: Words, reason: Reason, code: u32) -> String {
    match reason {
        Reason::Reboot => w.t(
            "Установлено. Windows заменит занятые файлы после перезагрузки.",
            "Installed. Windows replaces the files in use after a restart.",
        ),
        Reason::UpToDate => w.t("Уже стоит последняя версия.", "The newest version is already there."),
        Reason::RestartApp => w.t(
            "Обновление установлено. Закройте программу и откройте снова, чтобы оно применилось.",
            "The update is installed. Close the program and open it again.",
        ),
        Reason::Already => w.t("Программа уже была установлена.", "The program was installed before."),
        Reason::NoChange => w.t(
            "Установщик закончил, но версия осталась прежней. Попробуйте ещё раз.",
            "The installer finished, but the version did not change. Try again.",
        ),
        Reason::Running | Reason::InUse => w.t(
            "Программа была открыта, поэтому её файлы не заменились. Закройте её и повторите.",
            "The program was open, so its files could not be replaced. Close it and try again.",
        ),
        Reason::NotFound => w.t(
            "winget не видит эту программу установленной. Обновите её с сайта автора.",
            "winget does not see this program installed. Update it from its maker's site.",
        ),
        Reason::Unproven => w.t(
            "Не удалось подтвердить, что файл лежит у автора программы, поэтому ничего не скачано.",
            "Sweep could not prove that the file comes from the program's maker, so nothing was downloaded.",
        ),
        Reason::Hash => w.t(
            "Файл не совпал с контрольной суммой, поэтому не запускался.",
            "The file did not match its checksum, so it was not started.",
        ),
        Reason::Download => w.t("Не удалось скачать установщик.", "The installer could not be downloaded."),
        Reason::Net => w.t(
            "Связь с сервером оборвалась дважды. Проверьте интернет или VPN.",
            "The connection dropped twice. Check the internet or VPN.",
        ),
        Reason::Server => w.t(
            "Сервер автора программы сейчас не отвечает. Попробуйте позже.",
            "The maker's server is not answering right now. Try later.",
        ),
        Reason::Gone => w.t(
            "Установщика нет по адресу из каталога. Обычно каталог исправляют за день или два.",
            "The installer is not at its address any more. The catalogue is usually corrected in a day or two.",
        ),
        Reason::Network => w.t("Нет подключения к интернету.", "No internet connection."),
        Reason::Busy => w.t("Идёт другая установка. Повторите позже.", "Another installation is running. Try later."),
        Reason::Deps => w.t("Не хватает компонентов, нужных программе.", "A component the program needs is missing."),
        Reason::Disk => w.t("Мало места на диске.", "Not enough space on the disk."),
        Reason::Memory => w.t("Мало памяти для установки.", "Not enough memory to install."),
        Reason::RebootFirst => w.t("Сначала перезагрузите компьютер.", "Restart the PC first."),
        Reason::Cancel => w.t("Установку отменили.", "The installation was cancelled."),
        Reason::Policy => w.t("Запрещено политикой этого компьютера.", "Blocked by a policy on this PC."),
        Reason::NoAdmin => w.t(
            "Установщик не работает с правами администратора. Обновите программу из её меню.",
            "The installer refuses administrator rights. Update the program from its own menu.",
        ),
        Reason::Source => w.t(
            "Каталог winget повреждён, и починить его не вышло. Обновите «Установщик приложений» в Microsoft Store.",
            "The winget catalogue is damaged and could not be repaired. Update App Installer in Microsoft Store.",
        ),
        Reason::Timeout => w.t("Установщик не ответил за 30 минут.", "The installer did not finish in 30 minutes."),
        Reason::NoWinget => w.t("winget не запустился.", "winget did not start."),
        Reason::Code => format!("{} 0x{code:08X}", w.t("Ошибка установщика:", "Installer error:")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_is_filtered_and_offers_to_search_everywhere() {
        let mut m = Market::default();
        let all = offered(&m);
        assert_eq!(all.iter().filter(|r| matches!(r, Offered::Program(_))).count(), PROGRAMS.len());
        assert_eq!(all[0], Offered::Head(0));
        m.search = " firefox ".into();
        let rows = offered(&m);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2], Offered::Everywhere);
        m.found = Some(("Firefox".into(), Vec::new()));
        assert_eq!(offered(&m)[2], Offered::FoundHead);
        (m.search, m.group) = (String::new(), Some(Category::Browsers));
        assert_eq!(offered(&m).len(), 3, "the group and its two browsers");
    }

    #[test]
    fn every_group_has_room_for_its_cells() {
        for (category, _) in CATEGORIES {
            assert!(PROGRAMS.iter().filter(|p| p.category == category).count() <= 10, "{category:?}");
        }
    }

    #[test]
    fn large_updates() {
        let u = |a: &str, b: &str| Update { current: a.into(), available: b.into(), ..Update::default() };
        assert!(is_large(&u("23.01", "26.04")) && !is_large(&u("8.6.9", "8.7.8")) && !is_large(&u("< 3", "4")));
    }
}
