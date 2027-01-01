//! Installed programs: find one, remove it whole, or several at once.
//!
//! A removal goes in six steps on the same page: the question, the programs' own uninstallers, the search for what they
//! left behind, the choice, the clearing and the result. What is cleared goes to quarantine.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sweep_core::Job;
use sweep_core::games;
use sweep_core::programs::Program;
use sweep_core::uninstall::leftovers::Kind;
use sweep_core::uninstall::watch::Control;

use crate::lists::row;
use crate::more::{kind, noun};
use crate::pages::{
    BlockOf, DIM, GOOD, PLAIN, Pane, Search, View, WARN, act, amount, cell, column, filled, free_space, legend, pair,
    tool,
};
use crate::pc::programs::{Cleared, Left, Removal};
use crate::state::{App, Tab, later, list};
use crate::words::{Lang, Words};
use crate::{Row, icons};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Size,
    Name,
    Publisher,
    Date,
}

const SORTS: [Sort; 4] = [Sort::Name, Sort::Publisher, Sort::Date, Sort::Size];

/// How far the removal is.
enum Step {
    Asking {
        /// What is running now and has to be closed.
        open: Vec<String>,
        /// Programs that live in the folder of one that goes: games of a launcher.
        inside: Vec<String>,
    },
    /// `at` is empty until the first uninstaller starts: Windows may be making its restore point.
    Removing {
        at: Option<usize>,
        job: Arc<Job>,
        watch: Arc<Control>,
    },
    Looking,
    Choosing {
        items: Vec<Left>,
        ticks: Vec<bool>,
    },
    Clearing,
    Over(Cleared),
}

/// One removal, from the question to the result.
struct Flow {
    programs: Vec<Program>,
    /// Names of those that are gone, and of those whose uninstallers were cancelled or did not work.
    gone: HashSet<String>,
    stayed: HashSet<String>,
    /// The uninstaller was ended to go on without it.
    by_force: bool,
    step: Step,
}

#[derive(Default)]
pub struct Installed {
    list: Option<Vec<Program>>,
    pub search: String,
    sort: Sort,
    /// The other way round: smallest, last or oldest first.
    turned: bool,
    several: bool,
    /// Keys of ticked programs.
    ticks: HashSet<String>,
    flow: Option<Flow>,
}

impl Installed {
    pub fn is_working(&self) -> bool {
        matches!(&self.flow, Some(f) if matches!(f.step, Step::Removing { .. } | Step::Looking | Step::Clearing))
    }

    /// The page shows a removal, not the list.
    pub fn is_removing(&self) -> bool {
        self.flow.is_some()
    }

    /// Several programs are being ticked at once.
    pub fn is_choosing(&self) -> bool {
        self.several
    }

    pub fn count(&self) -> Option<usize> {
        self.list.as_ref().map(Vec::len)
    }

    /// Where the pictures of the programs come from.
    pub fn icons(&self) -> Option<Vec<String>> {
        self.list.as_ref().map(|l| l.iter().map(|p| p.icon.clone()).collect())
    }

    pub fn cancel(&self) {
        if let Some(Flow { step: Step::Removing { job, .. }, .. }) = &self.flow {
            job.cancel();
        }
    }

    /// What the page lists: found by the search, in the chosen order.
    fn shown(&self) -> Vec<&Program> {
        let wanted = self.search.trim().to_lowercase();
        let fits = |p: &&Program| {
            wanted.is_empty() || p.name.to_lowercase().contains(&wanted) || p.publisher.to_lowercase().contains(&wanted)
        };
        let mut out: Vec<&Program> = self.list.iter().flatten().filter(fits).collect();
        match self.sort {
            Sort::Size => out.sort_by_key(|p| std::cmp::Reverse(p.bytes)),
            Sort::Name => out.sort_by_cached_key(|p| p.name.to_lowercase()),
            Sort::Publisher => out.sort_by_cached_key(|p| (p.publisher.is_empty(), p.publisher.to_lowercase())),
            Sort::Date => out.sort_by(|a, b| b.date.cmp(&a.date)),
        }
        if self.turned {
            out.reverse();
        }
        out
    }

    fn ticked(&self) -> Vec<Program> {
        self.list.iter().flatten().filter(|p| self.ticks.contains(&p.key)).cloned().collect()
    }

    fn at(&self, n: usize) -> Option<Program> {
        self.shown().get(n).map(|p| (*p).clone())
    }
}

/// Everything that "Select all" may tick is ticked.
fn all_ticked(items: &[Left], ticks: &[bool]) -> bool {
    ticks.contains(&true) && items.iter().zip(ticks).all(|(l, t)| *t || l.what.personal)
}

/// The rows of the choice: the name of a program, then the places of what it left.
fn left_rows(items: &[Left]) -> Vec<Option<usize>> {
    let mut rows = Vec::new();
    for (n, item) in items.iter().enumerate() {
        if n == 0 || items[n - 1].program != item.program {
            rows.push(None);
        }
        rows.push(Some(n));
    }
    rows
}

impl App {
    pub fn take_programs(&mut self, found: Vec<Program>) {
        self.installed.ticks.retain(|key| found.iter().any(|p| p.key == *key));
        if self.installed.flow.is_some() {
            self.places.forget();
        }
        self.load_pictures(found.iter().map(|p| p.icon.clone()).collect());
        if let Some(flow) = self.installed.flow.as_mut().filter(|f| matches!(f.step, Step::Over(_))) {
            // The list of Windows has the last word on what is gone
            let is_there = |p: &&Program| found.iter().any(|f| f.key == p.key);
            flow.stayed.retain(|name| flow.programs.iter().filter(is_there).any(|p| p.name == *name));
            flow.gone = flow.programs.iter().filter(|p| !is_there(p)).map(|p| p.name.clone()).collect();
            let keys: HashSet<String> = flow.programs.iter().filter(|p| !is_there(p)).map(|p| p.key.clone()).collect();
            if !keys.is_empty() {
                self.market.forget(&keys);
            }
        }
        self.installed.list = Some(found);
    }

    /// Pictures of programs are read once, in the background: a hundred files take a moment.
    pub fn load_pictures(&mut self, mut files: Vec<String>) {
        files.retain(|f| !f.is_empty() && !self.pictures.contains_key(f));
        files.sort();
        files.dedup();
        if files.is_empty() {
            return;
        }
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            crate::win::give_way();
            let read: Vec<_> = files.into_iter().filter_map(|f| Some((pc.picture(&f)?, f))).collect();
            later(move |a| {
                let made: HashMap<_, _> =
                    read.into_iter().map(|(points, f)| (f, slint::Image::from_rgba8(points))).collect();
                a.pictures.extend(made);
                a.show();
            });
        });
    }

    pub fn sort_programs(&mut self, column: usize) {
        let Some(&to) = SORTS.get(column) else { return };
        let turned = self.installed.sort == to && !self.installed.turned;
        (self.installed.sort, self.installed.turned, self.chosen) = (to, turned, 0);
        self.show();
    }

    pub fn tick_program(&mut self, n: usize) {
        self.chosen = n;
        if let Some(flow) = &mut self.installed.flow {
            if let Step::Choosing { items, ticks } = &mut flow.step
                && let Some(Some(n)) = left_rows(items).get(n)
            {
                ticks[*n] = !ticks[*n];
            }
        } else if let Some(p) = self.installed.at(n) {
            // The first tick is also the wish to choose several
            self.installed.several = true;
            if !self.installed.ticks.remove(&p.key) {
                self.installed.ticks.insert(p.key);
            }
        }
        self.show();
    }

    pub fn bin(&mut self, n: usize) {
        if self.peek.is_some() {
            return self.peek_bin(n);
        }
        self.chosen = n;
        self.ask_to_uninstall(self.installed.at(n).into_iter().collect());
    }

    pub fn installed_act(&mut self, id: &str) -> bool {
        match id {
            "several" => {
                self.installed.several = !self.installed.several;
                self.installed.ticks.clear();
            }
            "several-all" => {
                let keys: HashSet<String> = self.installed.shown().iter().map(|p| p.key.clone()).collect();
                let all = keys.is_subset(&self.installed.ticks);
                self.installed.ticks = if all { HashSet::new() } else { keys };
            }
            "uninstall" => self.bin(self.chosen),
            "uninstall-ticked" => self.ask_to_uninstall(self.installed.ticked()),
            "uninstall-yes" => self.uninstall(),
            "uninstall-stop" => self.installed.cancel(),
            "uninstall-list" | "left-done" => self.end_flow(),
            "force" => self.look_for_left(true),
            "uninstall-end" => {
                if let Some(Flow { step: Step::Removing { watch, .. }, by_force, programs, .. }) =
                    &mut self.installed.flow
                {
                    // Out of several, the rest goes on; what is left of this one is a question for the end
                    *by_force = programs.len() == 1;
                    watch.end();
                }
            }
            "left-all" => {
                if let Some(Flow { step: Step::Choosing { items, ticks }, .. }) = &mut self.installed.flow {
                    // What may be the user's is never ticked together with the rest, only by hand
                    let all = all_ticked(items, ticks);
                    for (l, t) in items.iter().zip(ticks) {
                        *t = !all && (*t || !l.what.personal);
                    }
                }
            }
            "left-clear" => self.clear_left(),
            "left-keep" => self.over(Cleared::default()),
            "left-back" => {
                let Some(Flow { step: Step::Over(done), .. }) = &self.installed.flow else { return true };
                let (session, w) = (done.session.clone(), self.words);
                self.end_flow();
                self.work(None, move |pc| {
                    let files = pc.restore(&session).map_or(0, |r| r.items);
                    let n = files + pc.restore_registry(&session);
                    Some(w.t("Остатки вернулись на место: ", "Leftovers returned: ") + &n.to_string())
                });
            }
            "folder" => {
                if let Some(p) = self.installed.at(self.chosen) {
                    self.pc.open(&p.location);
                }
            }
            _ => return false,
        }
        self.show();
        true
    }

    fn ask_to_uninstall(&mut self, programs: Vec<Program>) {
        if programs.is_empty() || self.installed.flow.is_some() {
            return;
        }
        if self.market.is_working() {
            let w = self.words;
            let wait = w.t("Сейчас ставятся программы, подождите", "Programs are being installed, please wait");
            self.lists.note = Some((Tab::Programs, wait));
            return;
        }
        let (pc, wanted) = (self.pc.clone(), programs.clone());
        std::thread::spawn(move || {
            let found: Vec<String> = wanted.iter().filter(|p| pc.is_running(p)).map(|p| p.name.clone()).collect();
            later(move |a| {
                if let Some(Flow { step: Step::Asking { open, .. }, .. }) = &mut a.installed.flow {
                    *open = found;
                    a.show();
                }
            });
        });
        self.lists.note = None;
        self.chosen = 0;
        let inside = self.pc.living_inside(&programs, self.installed.list.as_deref().unwrap_or_default());
        self.installed.flow = Some(Flow {
            programs,
            gone: HashSet::new(),
            stayed: HashSet::new(),
            by_force: false,
            step: Step::Asking { open: Vec::new(), inside },
        });
    }

    /// Back to the list, which is read again.
    fn end_flow(&mut self) {
        let Some(flow) = self.installed.flow.take() else { return };
        self.chosen = 0;
        if !matches!(flow.step, Step::Asking { .. }) {
            self.installed.several = false;
            self.installed.ticks.clear();
            self.installed.search.clear();
            // Its traces are looked for anew as well
            self.more.gone = None;
            self.read(Tab::Programs);
        }
    }

    fn uninstall(&mut self) {
        let job = Arc::new(Job::new(|_, at, all| {
            later(move |a| {
                if let Some(Flow { step: Step::Removing { at: n, .. }, .. }) = &mut a.installed.flow
                    && at < all
                {
                    *n = Some(at as usize);
                    a.chosen = at as usize;
                    a.show();
                }
            });
        }));
        let Some(flow) = &mut self.installed.flow else { return };
        let watch = Arc::new(Control::default());
        flow.step = Step::Removing { at: None, job: Arc::clone(&job), watch: Arc::clone(&watch) };
        let (pc, wanted) = (self.pc.clone(), flow.programs.clone());
        std::thread::spawn(move || {
            let Removal { gone, stayed } = pc.uninstall(&wanted, &job, &watch);
            let disk = pc.settings();
            later(move |a| {
                a.settle(disk);
                let Some(flow) = &mut a.installed.flow else { return };
                flow.gone = gone.into_iter().map(|p| p.name).collect();
                flow.stayed = stayed.into_iter().map(|p| p.name).collect();
                let (nothing, by_force) = (flow.gone.is_empty(), flow.by_force);
                a.chosen = 0;
                if nothing && by_force && !a.is_leaving() {
                    a.look_for_left(true);
                } else if nothing || a.is_leaving() {
                    a.over(Cleared::default());
                    a.show();
                } else {
                    a.look_for_left(false);
                }
            });
        });
    }

    /// `force`: without the uninstallers, for programs whose own do not work. Everything they have is looked for then.
    fn look_for_left(&mut self, force: bool) {
        let Some(flow) = &mut self.installed.flow else { return };
        let first = flow.gone.is_empty() && flow.stayed.is_empty();
        let from = if force { &flow.stayed } else { &flow.gone };
        let wanted = |p: &&Program| first || from.contains(&p.name);
        let of: Vec<Program> = flow.programs.iter().filter(wanted).cloned().collect();
        flow.step = Step::Looking;
        self.show();
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            if force {
                of.iter().for_each(|p| pc.close_program(p));
            }
            let mut items = pc.left_by(&of);
            // Program after program, what is sure first
            let place = |name: &str| of.iter().position(|p| p.name == name);
            items.sort_by_key(|l| (place(&l.program), !l.what.exact));
            later(move |a| {
                a.chosen = 0;
                if items.is_empty() {
                    a.over(Cleared::default());
                } else if let Some(flow) = &mut a.installed.flow {
                    // Only what surely belonged to the program is ticked
                    let ticks = items.iter().map(|l| l.what.exact).collect();
                    flow.step = Step::Choosing { items, ticks };
                    a.chosen = 1;
                    let w = a.words;
                    a.say_if_hidden(
                        "programs",
                        &w.t("После удаления остались следы", "The removal left traces"),
                        &w.t("Нажмите, чтобы выбрать, что убрать.", "Press to choose what goes."),
                    );
                }
                a.show();
            });
        });
    }

    fn clear_left(&mut self) {
        let Some(flow) = &mut self.installed.flow else { return };
        let Step::Choosing { items, ticks } = std::mem::replace(&mut flow.step, Step::Clearing) else { return };
        let wanted: Vec<Left> = items.into_iter().zip(ticks).filter(|(_, t)| *t).map(|(l, _)| l).collect();
        self.chosen = 0;
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let done = pc.remove_left(&wanted);
            later(move |a| {
                a.over(done);
                a.show();
            });
        });
    }

    /// For screenshots: a removal at one of its steps.
    pub fn removal_now(&mut self, names: &[&str], step: usize) {
        let programs: Vec<Program> =
            self.installed.list.iter().flatten().filter(|p| names.contains(&p.name.as_str())).cloned().collect();
        let gone: HashSet<String> = programs.iter().map(|p| p.name.clone()).filter(|_| step > 2).collect();
        self.chosen = usize::from(step == 3);
        let watch = Arc::new(Control::default());
        watch.set_stuck(step == 1 && programs.len() == 1 && !games::removed_by_launcher(&programs[0]));
        let step = match step {
            0 => {
                let all = self.installed.list.as_deref().unwrap_or_default();
                Step::Asking { open: vec!["Discord".into()], inside: self.pc.living_inside(&programs, all) }
            }
            1 => Step::Removing { at: Some(usize::from(programs.len() > 1)), job: Arc::new(Job::silent()), watch },
            2 => Step::Removing { at: None, job: Arc::new(Job::silent()), watch },
            3 => {
                let items = self.pc.left_by(&programs);
                Step::Choosing { ticks: items.iter().map(|l| l.what.exact).collect(), items }
            }
            _ => Step::Over(Cleared { session: "demo".into(), items: 10, bytes: 474 << 20, ..Cleared::default() }),
        };
        self.installed.flow = Some(Flow { programs, gone, stayed: HashSet::new(), by_force: false, step });
        self.show();
    }

    fn over(&mut self, done: Cleared) {
        self.chosen = 0;
        if let Some(flow) = &mut self.installed.flow {
            flow.step = Step::Over(done);
        }
        let w = self.words;
        self.say_if_hidden(
            "programs",
            &w.t("Удаление закончено", "The removal is over"),
            &w.t("Нажмите, чтобы посмотреть.", "Press to see."),
        );
        self.read(Tab::Programs);
    }
}

// ---- the list ----

pub fn page(app: &App) -> View {
    if let Some(flow) = &app.installed.flow {
        return flow_page(app, flow);
    }
    let w = app.words;
    let i = &app.installed;
    let (shown, all) = (i.shown(), i.count().unwrap_or(0));
    let head = |title: String, sort, width, right| {
        let mut c = column(&title, width, right);
        let down = matches!(sort, Sort::Size | Sort::Date) != i.turned;
        c.sort = match i.sort == sort {
            true if down => 2,
            true => 3,
            false => 1,
        };
        c
    };
    let mut v = View {
        search: Some(Search { text: i.search.clone(), hint: w.t("Найти программу", "Find a program") }),
        number: w.number(all as u64),
        say: noun(
            w,
            all,
            ["программа установлена", "программы установлены", "программ установлено"],
            ["program installed", "programs installed"],
        ),
        say_more: w.t("занимают ", "they take ") + &w.size(i.list.iter().flatten().map(|p| p.bytes).sum()),
        acts: vec![act("several", w.t("Выбрать несколько", "Choose several"), true)],
        columns: vec![
            head(w.t("Программа", "Program"), Sort::Name, 0.0, false),
            head(w.t("Издатель", "Publisher"), Sort::Publisher, 148.0, false),
            head(w.t("Установлено", "Installed"), Sort::Date, 92.0, true),
            head(w.t("Размер", "Size"), Sort::Size, 78.0, true),
        ],
        bins: !i.several,
        pictures: true,
        chosen: Some(app.chosen),
        facts: free_space(app),
        remark: w.t("Остатки 30 дней лежат в карантине", "Leftovers stay in quarantine for 30 days"),
        empty: if i.list.is_none() {
            w.t("Читаю список программ", "Reading the list of programs")
        } else {
            w.t("Такой программы нет", "There is no such program")
        },
        ..View::default()
    };
    if i.list.is_none() {
        (v.say_more, v.acts) = (w.t("читаю список", "reading the list"), Vec::new());
    }
    if i.several {
        let chosen = i.ticked();
        let label = if shown.iter().all(|p| i.ticks.contains(&p.key)) {
            w.t("Снять всё", "Select none")
        } else {
            w.t("Выбрать всё", "Select all")
        };
        v.tools.push(tool("several-all", icons::CHECK_CHECK, label, true));
        v.number = w.size(chosen.iter().map(|p| p.bytes).sum());
        v.say = w.t("выбрано для удаления", "chosen for removal");
        v.say_more = if chosen.is_empty() {
            w.t("отметьте программы в списке", "tick programs in the list")
        } else {
            w.count(chosen.len(), ["программа", "программы", "программ"], ["program", "programs"])
        };
        v.acts = vec![act("several", w.t("Отмена", "Cancel"), false)];
        if !chosen.is_empty() {
            v.acts.push(act("uninstall-ticked", w.t("Удалить выбранные", "Uninstall chosen"), true));
        }
    }
    cells(app, &shown, &mut v);
    v.rows = shown
        .iter()
        .map(|p| {
            let (size, tone) = if p.bytes == 0 { (String::new(), DIM) } else { amount(w, p.bytes) };
            Row {
                tick: if i.several { i32::from(i.ticks.contains(&p.key)) } else { -1 },
                bin: !i.several && !p.no_remove,
                cells: list(vec![cell(p.publisher.clone(), DIM), cell(date(w, &p.date), DIM), cell(size, tone)]),
                ..pictured(app, &p.icon, row(p.name.clone(), -1))
            }
        })
        .collect();
    v.pane = shown.get(app.chosen).map(|p| {
        let mut pairs = Vec::new();
        for (name, value) in [
            (w.t("Версия", "Version"), p.version.clone()),
            (w.t("Установлено", "Installed"), date(w, &p.date)),
            (w.t("Размер", "Size"), if p.bytes > 0 { w.size(p.bytes) } else { String::new() }),
        ] {
            if !value.is_empty() {
                pairs.push(pair(name, value));
            }
        }
        let mut acts = Vec::new();
        if !p.location.is_empty() {
            acts.push(act("folder", w.t("Открыть папку", "Open the folder"), false));
        }
        if !i.several && !p.no_remove {
            acts.push(act("uninstall", w.t("Удалить программу", "Uninstall"), false));
        }
        Pane {
            title: p.name.clone(),
            text: p.publisher.clone(),
            picture: app.pictures.get(&p.icon).cloned(),
            pairs,
            note: if p.no_remove {
                w.t("Программа не даёт себя удалить", "The program does not allow its removal")
            } else {
                p.location.clone()
            },
            acts,
            ..Pane::default()
        }
    });
    v
}

/// The row with the picture of its program, or the outline of a box until there is one.
pub fn pictured(app: &App, file: &str, mut row: Row) -> Row {
    match app.pictures.get(file) {
        Some(picture) => (row.picture, row.pictured) = (picture.clone(), true),
        None => row.icon = icons::BOX.into(),
    }
    row
}

/// `2026-12-03` as `03.12.2026` in Russian.
fn date(w: Words, date: &str) -> String {
    let parts: Vec<&str> = date.split('-').collect();
    match (w.0, parts.as_slice()) {
        (Lang::Ru, [y, m, d]) => format!("{d}.{m}.{y}"),
        _ => date.to_string(),
    }
}

/// A cell for every program in the order of the list, brighter for the larger ones.
fn cells(app: &App, shown: &[&Program], v: &mut View) {
    let w = app.words;
    let i = &app.installed;
    let shade = |p: &Program| match p.bytes >> 20 {
        500.. => 1,
        100..500 => 8,
        _ => 2,
    };
    let lines = 2;
    let columns = ((app.field / 30.0).round().clamp(20.0, 120.0) as usize).max(shown.len().div_ceil(lines));
    v.columns_of_cells = columns;
    v.cells = shown
        .iter()
        .map(|p| match (i.several, i.ticks.contains(&p.key)) {
            (true, true) => 9,
            (true, false) => 5,
            _ => shade(p),
        })
        .collect();
    v.cells.resize(columns * lines, 0);
    v.framed = Some(app.chosen).filter(|n| *n < shown.len());
    v.cells_press = true;
    if i.several {
        let n = format!("{} {} {}", i.ticks.len(), w.t("из", "of"), i.count().unwrap_or(0));
        v.marks = legend(app, vec![(0, n, w.t("выбрано", "chosen"))]);
    } else {
        let count = |kind| shown.iter().filter(|p| shade(p) == kind).count().to_string();
        v.marks = legend(
            app,
            vec![
                (1, count(1), w.t("от 500 МБ", "from 500 MB")),
                (8, count(8), w.t("100–499 МБ", "100–499 MB")),
                (2, count(2), w.t("до 100 МБ", "under 100 MB")),
            ],
        );
    }
}

// ---- the removal ----

/// The six steps as blocks of cells: past ones pale, the present one bright.
fn steps(w: Words, now: usize, share: f32) -> Vec<BlockOf> {
    const CELLS: usize = 12;
    let names = [
        w.t("Вопрос", "Question"),
        w.t("Удаление", "Removal"),
        w.t("Поиск", "Search"),
        w.t("Что убрать", "Choice"),
        w.t("Уборка", "Clearing"),
        w.t("Итог", "Result"),
    ];
    let one = |(n, label): (usize, String)| BlockOf {
        label,
        strong: n == now,
        cells: match n.cmp(&now) {
            std::cmp::Ordering::Less => vec![2; CELLS],
            std::cmp::Ordering::Equal => filled(CELLS, share, 1),
            std::cmp::Ordering::Greater => vec![0; CELLS],
        },
    };
    names.into_iter().enumerate().map(one).collect()
}

fn flow_page(app: &App, flow: &Flow) -> View {
    let w = app.words;
    let all = flow.programs.len();
    let bytes: u64 = flow.programs.iter().map(|p| p.bytes).sum();
    let programs = |n| w.count(n, ["программа", "программы", "программ"], ["program", "programs"]);
    let mut v = View {
        title: w.t("Удаление", "Removal"),
        columns: vec![
            column(&w.t("Программа", "Program"), 0.0, false),
            column(&w.t("Издатель", "Publisher"), 170.0, false),
            column(&w.t("Размер", "Size"), 80.0, true),
            column(&w.t("Состояние", "State"), 100.0, true),
        ],
        block_columns: 6,
        block_lines: 2,
        pictures: true,
        chosen: Some(app.chosen),
        facts: vec![pair(String::new(), programs(all))],
        ..View::default()
    };
    let mut pane = Pane::default();
    let (mut step, mut share) = (0, 1.0);
    let mut state: Vec<(String, i32)> = flow
        .programs
        .iter()
        .map(|p| {
            if flow.gone.contains(&p.name) {
                (w.t("удалено", "removed"), GOOD)
            } else if flow.stayed.contains(&p.name) {
                (w.t("не удалилось", "still here"), WARN)
            } else {
                (w.t("к удалению", "to remove"), DIM)
            }
        })
        .collect();
    let list_tool = || tool("uninstall-list", icons::CHEVRON_LEFT, w.t("К списку программ", "To the list"), true);
    match &flow.step {
        Step::Asking { open, inside } => {
            v.tools = vec![list_tool()];
            v.number = w.size(bytes);
            v.say = match (w.0, flow.programs.as_slice()) {
                (Lang::Ru, [one]) => format!("Удалить {}?", one.name),
                (Lang::En, [one]) => format!("Uninstall {}?", one.name),
                (Lang::Ru, _) => {
                    format!("Удалить {}?", w.count(all, ["программу", "программы", "программ"], [""; 2]))
                }
                (Lang::En, _) => format!("Uninstall {all} programs?"),
            };
            v.say_more = if all == 1 {
                w.t("саму программу вернуть нельзя", "the program itself cannot be returned")
            } else {
                w.t("сами программы вернуть нельзя", "the programs themselves cannot be returned")
            };
            v.acts = vec![
                act("uninstall-list", w.t("Отмена", "Cancel"), false),
                act("uninstall-yes", w.t("Удалить", "Uninstall"), true),
            ];
            pane.title = w.t("Как это будет", "What happens");
            let by_launcher = flow.programs.iter().any(games::removed_by_launcher);
            pane.text = if all == 1 && by_launcher {
                w.t(
                    "Эту игру удаляет её лаунчер, например Steam: подтвердите в его окне. Потом Sweep покажет, что осталось. Сохранения и настройки он сам не отмечает.",
                    "This game is removed by its launcher, Steam for example: confirm it in its window. Then Sweep shows what is left. It never ticks saves and settings by itself.",
                )
            } else if all == 1 {
                w.t(
                    "Откроется деинсталлятор самой программы. Потом Sweep покажет, что после неё осталось, и вы решите, что убрать.",
                    "The program's own uninstaller opens. Then Sweep shows what is left behind, and you decide what goes.",
                )
            } else {
                w.t(
                    "Программы удалятся по очереди, по возможности без окон. Потом Sweep покажет, что осталось, и вы решите, что убрать.",
                    "The programs go one after another, without windows where possible. Then Sweep shows what is left, and you decide what goes.",
                )
            };
            pane.note = if open.is_empty() {
                w.t(
                    "Кнопка внизу нужна, только если деинсталлятор программы сломан.",
                    "The button below is only for a broken uninstaller.",
                )
            } else {
                match w.0 {
                    Lang::Ru => format!("Сейчас открыто: {}. Sweep закроет, сохраните свою работу.", w.list(open)),
                    Lang::En => format!("Open now: {}. Sweep closes it, save your work.", w.list(open)),
                }
            };
            if !inside.is_empty() {
                let more = inside.len().saturating_sub(4);
                let mut names = inside[..inside.len() - more].to_vec();
                if more > 0 {
                    names.push(format!("{} {more}", w.t("ещё", "more:")));
                }
                let names = w.list(&names);
                let note = match w.0 {
                    Lang::Ru => {
                        format!("В папке удаляемой программы есть ещё: {names}. Деинсталлятор может удалить и это.")
                    }
                    Lang::En => format!(
                        "The folder of a program that goes also holds: {names}. Its uninstaller may take that along."
                    ),
                };
                pane.note = note + "\n\n" + &pane.note;
            }
            pane.acts = vec![act("force", w.t("Удалить принудительно", "Remove by force"), false)];
            v.remark = w.t("Перед началом Windows сделает точку восстановления", "Windows makes a restore point first");
        }
        Step::Removing { at: None, job, .. } => {
            (step, share) = (1, 0.0);
            v.number = programs_number(flow);
            v.say = w.t("Готовлю удаление", "Getting ready");
            v.say_more = w.t("Windows делает точку восстановления", "Windows is making a restore point");
            pane.title = w.t("Точка восстановления", "Restore point");
            pane.text = w.t(
                "Раз в день, перед первым удалением, Windows запоминает своё состояние. Обычно это занимает меньше минуты, потом начнётся удаление.",
                "Once a day, before the first removal, Windows remembers its state. It usually takes less than a minute, then the removal begins.",
            );
            if job.cancelled() {
                v.say_more = w.t("останавливаюсь, ничего не удалено", "stopping, nothing is removed");
            } else {
                v.acts = vec![act("uninstall-stop", w.t("Отмена", "Cancel"), false)];
            }
        }
        Step::Removing { at: Some(at), job, watch } => {
            step = 1;
            share = (*at as f32 + 0.5) / all as f32;
            for (n, s) in state.iter_mut().enumerate() {
                *s = match n.cmp(at) {
                    std::cmp::Ordering::Less => (w.t("пройдено", "done"), DIM),
                    std::cmp::Ordering::Equal if watch.is_stuck() => (w.t("не отвечает", "no answer"), WARN),
                    std::cmp::Ordering::Equal => (w.t("удаляется", "going"), PLAIN),
                    std::cmp::Ordering::Greater => (w.t("в очереди", "waiting"), DIM),
                };
            }
            let name = flow.programs.get(*at).map(|p| p.name.clone()).unwrap_or_default();
            let by_launcher = flow.programs.get(*at).is_some_and(games::removed_by_launcher);
            v.number = (at + 1).to_string();
            v.number_tail = format!("{} {all}", w.t("из", "of"));
            v.say = w.t("Удаляю ", "Uninstalling ") + &name;
            pane.title = name;
            if by_launcher {
                v.say_more = w.t("подтвердите в окне лаунчера", "confirm it in the launcher's window");
                pane.text = w.t(
                    "Игру удаляет её лаунчер: Steam, Ubisoft Connect или другой. Как только она исчезнет, Sweep продолжит сам.",
                    "The game is removed by its launcher: Steam, Ubisoft Connect or another one. Once it is gone, Sweep goes on by itself.",
                );
                let stop = if all == 1 {
                    w.t("Не ждать", "Do not wait")
                } else {
                    w.t("Остановить после этой", "Stop after this one")
                };
                v.acts = vec![act("uninstall-stop", stop, false)];
            } else if all == 1 {
                v.say_more = w.t("пройдите шаги в окне программы", "go through the steps in its window");
                pane.text = w.t(
                    "Работает деинсталлятор программы. Когда он закончит, Sweep начнёт искать остатки сам.",
                    "The program's uninstaller is at work. When it is done, Sweep looks for leftovers by itself.",
                );
                v.acts = vec![act("uninstall-stop", w.t("Окно уже закрыто", "Its window is closed"), false)];
            } else {
                v.say_more = w.t("ничего нажимать не нужно", "nothing to press");
                pane.text = w.t(
                    "Программы удаляются по очереди. Если какая-то откроет своё окно, пройдите его шаги.",
                    "The programs go one after another. If one opens its window, go through its steps.",
                );
                v.acts = vec![act("uninstall-stop", w.t("Остановить после этой", "Stop after this one"), false)];
            }
            let force = |main| act("uninstall-end", w.t("Удалить принудительно", "Remove by force"), main);
            let skip = |main| act("uninstall-end", w.t("Пропустить эту", "Skip this one"), main);
            if flow.by_force || job.cancelled() {
                (v.say_more, v.acts) = (w.t("заканчиваю с этой программой", "finishing with this program"), Vec::new());
            } else if watch.is_stuck() {
                v.say = w.t("Деинсталлятор не отвечает", "The uninstaller does not answer");
                v.say_more = w.t("можно подождать или обойтись без него", "wait a little, or go on without it");
                pane.text = if all == 1 {
                    w.t(
                        "Принудительно: Sweep остановит деинсталлятор и саму программу вместе с её службами, найдёт её файлы и записи и уберёт то, что вы оставите отмеченным. Всё это можно вернуть.",
                        "By force: Sweep stops the uninstaller, the program and its services, finds its files and entries and removes what you leave ticked. All of it can be put back.",
                    )
                } else {
                    w.t(
                        "Пропущенную программу можно будет удалить принудительно в конце, когда закончатся остальные.",
                        "A program that is skipped can be removed by force at the end, when the others are done.",
                    )
                };
                pane.acts = std::mem::replace(&mut v.acts, vec![if all == 1 { force(true) } else { skip(true) }]);
            } else {
                pane.note = if by_launcher {
                    w.t(
                        "Передумали? Закройте окно лаунчера и не ждите.",
                        "Changed your mind? Close its window and do not wait.",
                    )
                } else {
                    w.t("Если деинсталлятор завис, ждать его не нужно.", "No need to wait for one that hangs.")
                };
                pane.acts = vec![if all == 1 { force(false) } else { skip(false) }];
            }
        }
        Step::Looking => {
            (step, share) = (2, 0.5);
            v.number = programs_number(flow);
            v.say = w.t("Ищу остатки", "Looking for leftovers");
            v.say_more = w.t("папки, реестр, ярлыки, задания, службы", "folders, registry, shortcuts, tasks, services");
            pane.title = w.t("Поиск остатков", "Leftovers");
            pane.text = w.t(
                "Sweep ищет по папке и названию программы. Это займёт несколько секунд.",
                "Sweep looks by the folder and the name of the program. This takes a few seconds.",
            );
        }
        Step::Choosing { items, ticks } => {
            choice(app, items, ticks, &mut v, &mut pane);
            (v.blocks, v.corner) = (steps(w, 3, 1.0), corner(w, 3));
            v.pane = Some(pane);
            return v;
        }
        Step::Clearing => {
            (step, share) = (4, 0.5);
            v.number = programs_number(flow);
            v.say = w.t("Убираю остатки", "Clearing the leftovers");
            v.say_more = w.t("файлы переезжают в карантин", "the files move to quarantine");
            pane.title = w.t("Уборка", "Clearing");
            pane.text = w.t(
                "Перед удалением записей реестра Sweep сохраняет их копию.",
                "Sweep saves registry entries before it removes them.",
            );
        }
        Step::Over(done) => {
            step = 5;
            v.tools = vec![list_tool()];
            result(app, flow, done, &mut v, &mut pane);
        }
    }
    (v.blocks, v.corner) = (steps(w, step, share), corner(w, step));
    v.rows = flow
        .programs
        .iter()
        .zip(state)
        .map(|(p, (state, tone))| {
            let size = if p.bytes > 0 { w.size(p.bytes) } else { String::new() };
            Row {
                cells: list(vec![cell(p.publisher.clone(), DIM), cell(size, PLAIN), cell(state, tone)]),
                ..pictured(app, &p.icon, row(p.name.clone(), -1))
            }
        })
        .collect();
    v.pane = Some(pane);
    v
}

fn corner(w: Words, step: usize) -> String {
    format!("{} {} {} 6", w.t("Шаг", "Step"), step + 1, w.t("из", "of"))
}

fn programs_number(flow: &Flow) -> String {
    flow.programs.len().to_string()
}

fn result(app: &App, flow: &Flow, done: &Cleared, v: &mut View, pane: &mut Pane) {
    let w = app.words;
    let stuck: Vec<String> = flow.programs.iter().map(|p| p.name.clone()).filter(|n| flow.stayed.contains(n)).collect();
    let ready = || act("left-done", w.t("Готово", "Done"), true);
    if done.items > 0 {
        (v.number, v.say) = if done.bytes > 0 {
            (w.size(done.bytes), w.t("в карантине", "in quarantine"))
        } else {
            let words =
                (["остаток убран", "остатка убрано", "остатков убрано"], ["leftover cleared", "leftovers cleared"]);
            (done.items.to_string(), noun(w, done.items, words.0, words.1))
        };
        v.say_more = w.t("можно вернуть 30 дней", "can be returned for 30 days");
        v.acts = vec![act("left-back", w.t("Вернуть остатки", "Put back"), false), ready()];
    } else if flow.gone.is_empty() {
        v.number = "0".into();
        v.say = w.t("Программа осталась", "The program is still here");
        v.say_more = w.t("удаление отменили или оно сломано", "its removal was cancelled or is broken");
        v.acts = vec![
            act("left-done", w.t("Оставить", "Leave it"), false),
            act("force", w.t("Удалить принудительно", "Remove by force"), true),
        ];
    } else {
        v.number = flow.gone.len().to_string();
        v.say = noun(
            w,
            flow.gone.len(),
            ["программа удалена", "программы удалены", "программ удалено"],
            ["program removed", "programs removed"],
        );
        v.say_more = w.t("больше ничего не тронуто", "nothing else was touched");
        v.acts = vec![ready()];
    }
    pane.title = w.t("Итог", "Result");
    pane.text = if flow.gone.is_empty() && done.items == 0 {
        w.t(
            "Принудительно: Sweep сам закроет программу, покажет её файлы и записи и уберёт то, что вы оставите отмеченным. Файлы попадут в карантин.",
            "By force: Sweep closes the program, shows its files and entries and removes what you leave ticked. The files go to quarantine.",
        )
    } else {
        w.t(
            "Чтобы вернуть саму программу, её придётся установить заново.",
            "To get the program itself back, install it again.",
        )
    };
    pane.pairs.push(pair(w.t("Удалено программ", "Programs removed"), flow.gone.len().to_string()));
    pane.pairs.push(pair(w.t("Убрано остатков", "Leftovers cleared"), done.items.to_string()));
    if done.after_restart > 0 {
        pane.pairs.push(pair(w.t("После перезагрузки", "After a restart"), done.after_restart.to_string()));
    }
    if done.failed > 0 {
        pane.pairs.push(pair(w.t("Не поддались", "Could not go"), done.failed.to_string()));
    }
    if !flow.gone.is_empty() && !stuck.is_empty() {
        v.remark = w.t("Остались: ", "Still here: ") + &w.list(&stuck);
        pane.acts = vec![act("force", w.t("Удалить их принудительно", "Remove them by force"), false)];
    }
}

/// What removed programs left behind.
fn choice(app: &App, items: &[Left], ticks: &[bool], v: &mut View, pane: &mut Pane) {
    let w = app.words;
    let ticked = || items.iter().zip(ticks).filter(|(_, t)| **t).map(|(l, _)| l);
    let (count, bytes) = (ticked().count(), ticked().map(|l| l.what.bytes).sum());
    let keys = ticked().filter(|l| matches!(l.what.kind, Kind::Key | Kind::Startup)).count();
    v.tools = vec![tool(
        "left-all",
        icons::CHECK_CHECK,
        if all_ticked(items, ticks) {
            w.t("Снять всё", "Select none")
        } else {
            w.t("Выбрать всё", "Select all")
        },
        true,
    )];
    v.number = if bytes > 0 { w.size(bytes) } else { count.to_string() };
    v.say = w.t("Что убрать", "What to clear");
    v.say_more = format!("{} {count} {} {}", w.t("выбрано", "chosen"), w.t("из", "of"), items.len());
    v.acts = vec![act("left-keep", w.t("Оставить", "Keep them"), false)];
    if count > 0 {
        v.acts.push(act("left-clear", w.t("Убрать выбранное", "Clear chosen"), true));
    }
    v.columns = vec![
        column(&w.t("Что это", "Kind"), 122.0, false),
        column(&w.t("Где", "Where"), 0.0, false),
        column(&w.t("Совпадение", "Match"), 90.0, true),
        column(&w.t("Размер", "Size"), 76.0, true),
    ];
    v.pictures = false;
    v.remark = w.t("Всё попадёт в карантин на 30 дней", "Everything goes to quarantine for 30 days");
    let rows = left_rows(items);
    v.rows = rows
        .iter()
        .enumerate()
        .map(|(at, n)| match n {
            None => {
                let name = rows[at + 1].map(|n| items[n].program.clone()).unwrap_or_default();
                Row { head: true, ..row(name, -1) }
            }
            Some(n) => {
                let l = &items[*n];
                let (matches, tone) = if l.what.exact {
                    (w.t("точное", "exact"), DIM)
                } else if l.what.personal {
                    (w.t("проверьте", "check it"), WARN)
                } else {
                    (w.t("похоже", "similar"), WARN)
                };
                let size = if l.what.bytes > 0 { w.size(l.what.bytes) } else { String::new() };
                let place = short_path(&l.what.path);
                Row {
                    tick: i32::from(ticks[*n]),
                    cells: list(vec![cell(place, DIM), cell(matches, tone), cell(size, PLAIN)]),
                    ..row(capital(&kind(w, l.what.kind)), -1)
                }
            }
        })
        .collect();
    let chosen = rows.get(app.chosen).copied().flatten().map(|n| &items[n]);
    pane.title = chosen.map_or_else(|| w.t("Проверьте выбор", "Check the choice"), |l| capital(&kind(w, l.what.kind)));
    pane.text = chosen.map(|l| l.what.path.clone()).unwrap_or_default();
    pane.pairs = vec![
        pair(w.t("Файлы", "Files"), w.size(bytes)),
        pair(w.t("Записи реестра", "Registry entries"), keys.to_string()),
    ];
    pane.note = if chosen.is_some_and(|l| l.what.personal) {
        w.t(
            "Здесь может быть ваше: документы, записи, закладки, сохранения, моды и настройки игр или другие игры. Поэтому галочки нет, решать вам.",
            "Something here may be yours: documents, recordings, bookmarks, saves, mods and settings of games, or other games. So it is not ticked, you decide.",
        )
    } else if chosen.is_some_and(|l| !l.what.exact) {
        w.t(
            "Название похоже, но точно не известно, что это от этой программы. Там могут быть ваши документы, поэтому галочки нет.",
            "The name is similar, but it is not certain that this belongs to the program. It may hold your documents, so it is not ticked.",
        )
    } else {
        w.t(
            "Точное совпадение: это принадлежало только этой программе.",
            "An exact match: this belonged to this program only.",
        )
    };
}

/// `папка` as `Папка`.
fn capital(s: &str) -> String {
    let mut letters = s.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The end of a path says more than its beginning.
pub fn short_path(path: &str) -> String {
    let lower = path.to_lowercase();
    for start in
        [r"\appdata\", r"\programdata\", r"\desktop\", r"\documents\", r"\program files\", r"\program files (x86)\"]
    {
        if let Some(at) = lower.find(start) {
            // lower case may be longer in some languages; then the whole path is shown
            return path.get(at + 1..).unwrap_or(path).to_string();
        }
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_keep_their_telling_end() {
        assert_eq!(short_path(r"C:\Users\User\AppData\Local\Zoom"), r"AppData\Local\Zoom");
        assert_eq!(short_path(r"HKCU\Software\Zoom"), r"HKCU\Software\Zoom");
        assert_eq!(date(Words(Lang::Ru), "2026-10-02"), "02.10.2026");
        assert_eq!(date(Words(Lang::Ru), ""), "");
    }

    #[test]
    fn the_steps_fill_up() {
        let s = steps(Words(Lang::Ru), 1, 0.5);
        assert_eq!(s.len(), 6);
        assert!(s[0].cells.iter().all(|c| *c == 2) && s[5].cells.iter().all(|c| *c == 0));
        assert_eq!(s[1].cells.iter().filter(|c| **c == 1).count(), 6);
    }
}
