//! The overview: one number, the map of what it is made of, and a line about every other part of the PC.

use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use sweep_core::drives::{Kind as Pile, ROWS};
use sweep_core::junk::{CATEGORIES, Kind as Junk};

use crate::pages::{act, quiet};
use crate::pc::Pc;
use crate::relief::{BLOCKS, Bodies, Look, NOTHING, PALETTES, Relief};
use crate::state::{App, Busy, Outcome, Tab, later, list, sync, with};
use crate::words::{Lang, Text, Words, cell_size};
use crate::{Act, Fact, Main, Note, Overview, Page, Share, Theme, icons};

/// What the files are, in the order in which equal shares stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Drives,
    Temporary,
    Browsers,
    Updates,
    Reports,
    /// Only there when the user has ticked something of it on the Junk page: it cannot be returned or signs out of sites.
    Rest,
}

const KINDS: [(Kind, Text, &[Junk]); 6] = [
    (Kind::Drives, Text::new("Файлы на дисках", "Files on drives"), &[]),
    (Kind::Temporary, Text::new("Временные файлы", "Temporary files"), &[Junk::Temp, Junk::Thumbs]),
    (Kind::Browsers, Text::new("Кэш браузеров", "Browser caches"), &[Junk::Cache]),
    (Kind::Updates, Text::new("Кэш обновлений", "Update cache"), &[Junk::WindowsUpdate]),
    (Kind::Reports, Text::new("Журналы и отчёты", "Logs and reports"), &[Junk::Logs, Junk::Dumps]),
    (Kind::Rest, Text::new("Корзина и браузеры", "Bin and browsers"), &[Junk::Bin, Junk::History, Junk::Cookies]),
];

/// One share of everything that was found.
#[derive(Clone, Debug)]
pub struct Part {
    kind: Kind,
    name: Text,
    found: u64,
    ticked: u64,
}

/// The map and what moves it.
pub struct Map {
    relief: Relief,
    timer: slint::Timer,
    resized: slint::Timer,
    clock: Instant,
    /// The time blocks take to get where they belong, in seconds.
    slow: f32,
    /// The room for the map in logical pixels.
    room: (f32, f32),
    pub flat: bool,
    pointed: i32,
    /// The pointer is on the map itself and not on the list below.
    on_map: bool,
    /// What a cleaning has taken: the files are gone from the lists, but the map still shows them.
    kept: Vec<Part>,
}

impl Map {
    pub fn new(flat: bool, light: bool) -> Self {
        Self {
            relief: Relief::new(PALETTES[usize::from(light)]),
            timer: slint::Timer::default(),
            resized: slint::Timer::default(),
            clock: Instant::now(),
            slow: 0.05,
            room: (0.0, 0.0),
            flat,
            pointed: -1,
            on_map: false,
            kept: Vec::new(),
        }
    }
}

/// How far the files on the map have come.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Found,
    Moving,
    Stored,
    Freed,
}

/// `drives` of the row `n` may go without a question.
fn is_safe(n: usize) -> bool {
    !matches!(ROWS[n].kind, Pile::Bin | Pile::OldWindows)
}

// ---- what is on the page ----

pub fn show(app: &mut App, ui: &Main) {
    let w = app.words;
    let page = ui.global::<Page>();
    let view = ui.global::<Overview>();
    let stage = stage(app);
    let parts = parts(app, stage);

    let head = head(app, stage, &parts);
    view.set_question(head.question.into());
    if stage != Stage::Moving {
        set_number(w, ui, head.bytes);
    }
    view.set_caption(head.caption.into());
    view.set_caption_warns(head.warns);
    view.set_caption_icon(head.icon.into());
    sync(&app.shown.acts, head.acts);
    page.set_stamp(
        match &app.busy {
            Some(Busy::Looking { .. }) => w.t("Идёт проверка", "Looking"),
            Some(Busy::Cleaning { .. }) => w.t("Идёт очистка", "Cleaning"),
            _ if app.checked_at.is_empty() => String::new(),
            _ => w.t("Проверено в ", "Checked at ") + &app.checked_at,
        }
        .into(),
    );

    // When only some drives are looked through, the share says which
    let on: Vec<String> = app.drives.iter().filter(|d| d.on).map(|d| format!("{}:", d.volume.letter)).collect();
    let some = (on.len() < app.drives.len()).then(|| w.list(&on));
    let largest = parts.iter().map(|p| p.found).max().unwrap_or(1).max(1);
    let shares = parts.iter().enumerate().map(|(n, p)| {
        let bytes = if p.ticked > 0 { p.ticked } else { p.found };
        Share {
            tick: match stage {
                Stage::Found | Stage::Moving if p.ticked == 0 => 0,
                Stage::Found | Stage::Moving => 1 + i32::from(p.ticked < p.found),
                Stage::Stored => 3,
                Stage::Freed => 4,
            },
            name: match &some {
                Some(letters) if p.kind == Kind::Drives => w.t("Файлы на ", "Files on ") + letters,
                _ => w.of(&p.name).to_string(),
            }
            .into(),
            tone: n.min(4) as i32,
            part: (bytes as f64 / largest as f64) as f32,
            size: w.size(bytes).into(),
        }
    });
    sync(&app.shown.shares, shares.collect());
    let all = parts.iter().all(|p| p.ticked >= p.found);
    let (title, press) = match stage {
        Stage::Found | Stage::Moving => (
            w.t("К очистке", "To clean"),
            if all { w.t("Снять выбор", "Select none") } else { w.t("Выбрать всё", "Select all") },
        ),
        Stage::Stored => (w.t("Файлы в карантине", "Files in quarantine"), w.t("К карантину", "Open quarantine")),
        Stage::Freed => (w.t("Место освобождено", "Freed space"), w.t("В историю", "Open history")),
    };
    view.set_shares_title(title.into());
    view.set_shares_act(if parts.is_empty() { String::new() } else { press }.into());
    view.set_notes_title(w.t("Состояние системы", "The rest of the PC").into());
    sync(&app.shown.notes, notes(app));
    sync(&app.shown.pc_facts, facts(app));
    view.set_flat(app.map.flat);
    let light = ui.global::<Theme>().get_light();
    app.map.relief.set_palette(PALETTES[usize::from(light)]);
    if app.is_still() {
        app.map_bodies();
    }
    app.map_moves(if stage == Stage::Moving { 0.03 } else { 0.11 });
}

/// `7,8` large and `ГБ` next to it.
fn set_number(w: Words, ui: &Main, bytes: u64) {
    let size = w.size(bytes);
    let (number, unit) = size.split_once('\u{a0}').unwrap_or((&size, ""));
    let view = ui.global::<Overview>();
    view.set_number(number.into());
    view.set_unit(unit.into());
}

fn stage(app: &App) -> Stage {
    match (&app.busy, &app.outcome) {
        (Some(Busy::Cleaning { tab: Tab::Overview, .. }), _) => Stage::Moving,
        (Some(Busy::Looking { .. }), _) => Stage::Found,
        (_, Some((Tab::Overview, Outcome::Stored { done }))) if done.moved.items > 0 => Stage::Stored,
        (_, Some((Tab::Overview, Outcome::Stored { .. } | Outcome::Freed { .. }))) => Stage::Freed,
        _ => Stage::Found,
    }
}

/// The shares, the largest first.
fn parts(app: &App, stage: Stage) -> Vec<Part> {
    if stage != Stage::Found {
        return app.map.kept.clone();
    }
    let mut all: Vec<Part> = KINDS
        .iter()
        .map(|(kind, name, junk)| {
            let mut part = Part { kind: *kind, name: *name, found: 0, ticked: 0 };
            let mut add = |bytes: u64, ticked: bool, safe: bool| {
                part.ticked += if ticked { bytes } else { 0 };
                part.found += if ticked || safe { bytes } else { 0 };
            };
            if *kind == Kind::Drives {
                for d in app.drives.iter().filter(|d| d.on) {
                    let Some(junk) = &d.junk else { continue };
                    for (n, row) in ROWS.iter().enumerate() {
                        add(junk.pile(row.kind).bytes, app.drive_row_counts(d, n, true), is_safe(n));
                    }
                }
            } else {
                for (n, c) in CATEGORIES.iter().enumerate().filter(|(_, c)| junk.contains(&c.kind)) {
                    add(app.junk[n].as_ref().map_or(0, |l| l.bytes), app.ticks[n], c.ticked);
                }
            }
            part
        })
        .filter(|p| p.found > 0)
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.found));
    all
}

struct Head {
    question: String,
    bytes: u64,
    caption: String,
    warns: bool,
    icon: &'static str,
    acts: Vec<Act>,
}

/// The number, what it is, what can be done with it and what happens then.
fn head(app: &App, stage: Stage, parts: &[Part]) -> Head {
    let w = app.words;
    let ticked: u64 = parts.iter().map(|p| p.ticked).sum();
    let again = || {
        let first = app.checked_at.is_empty();
        let name = if first {
            w.t("Проверить", "Check")
        } else {
            w.t("Проверить снова", "Check again")
        };
        quiet("look", name, icons::REFRESH_CW)
    };
    let clean = || Act { icon: icons::ERASER.into(), ..act("clean", w.t("Очистить", "Clean"), true) };
    let stop = || act("stop", w.t("Остановить", "Stop"), false);
    let mut h = Head {
        question: w.t("Можно освободить", "Can be freed"),
        bytes: ticked,
        caption: w.t("Файлы уйдут в карантин на 30 дней", "Files stay in quarantine for 30 days"),
        warns: false,
        icon: icons::HISTORY,
        acts: Vec::new(),
    };
    match &app.busy {
        Some(Busy::Looking { at, .. }) => {
            h.question = w.t("Проверяю файлы", "Looking through files");
            h.caption = at.clone();
            h.icon = icons::SEARCH;
            h.acts = if app.can_clean() { vec![clean(), stop()] } else { vec![stop()] };
            return h;
        }
        Some(Busy::Cleaning { job, tab: Tab::Overview, .. }) => {
            h.question = w.t("Осталось перенести", "Left to move");
            h.caption = w.t("Переношу файлы в карантин", "Moving files to quarantine");
            h.acts = if job.cancelled() { Vec::new() } else { vec![stop()] };
            return h;
        }
        Some(Busy::Finishing(ru, en)) => {
            if let Some((_, Outcome::Stored { done })) = &app.outcome {
                h.bytes = done.moved.bytes;
            }
            h.question = w.t(ru, en);
            h.caption = String::new();
            return h;
        }
        _ => {}
    }
    match app.outcome.as_ref().filter(|(tab, _)| *tab == Tab::Overview).map(|(_, o)| o) {
        Some(Outcome::Stored { done }) => {
            let emptied =
                || w.t("Корзина очищена, освободилось ", "The Recycle Bin is empty, freed ") + &w.size(done.emptied);
            if stage == Stage::Freed {
                (h.question, h.bytes) = (w.t("Освобождено", "Freed"), done.emptied);
                (h.caption, h.icon) = (w.t("Корзина пуста", "The Recycle Bin is empty"), icons::CIRCLE_CHECK);
                h.acts = vec![again()];
                return h;
            }
            (h.question, h.bytes) = (w.t("В карантине", "In quarantine"), done.moved.bytes);
            h.caption = if let Some(why) = crate::pages::stayed(w, &done.moved) {
                why
            } else if done.emptied > 0 {
                emptied()
            } else {
                w.t(
                    "Место освободится через 30 дней или сейчас, если всё работает",
                    "The space becomes free in 30 days, or now if everything works",
                )
            };
            h.acts = vec![
                act("free", w.t("Освободить сейчас", "Free it now"), true),
                quiet("back", w.t("Вернуть", "Put back"), icons::UNDO_2),
            ];
            return h;
        }
        Some(Outcome::Freed { bytes }) => {
            let free = |d: &crate::state::Drive| format!("{}: {}", d.volume.letter, w.size(d.volume.free));
            let drives: Vec<String> = app.drives.iter().map(free).collect();
            (h.question, h.bytes) = (w.t("Освобождено", "Freed"), *bytes);
            h.caption = w.t("Теперь свободно ", "Free now ") + &drives.join(", ");
            h.icon = icons::CIRCLE_CHECK;
            h.acts = vec![again()];
            return h;
        }
        Some(Outcome::Returned { items, kept }) => {
            let n = w.count(*items, ["файл", "файла", "файлов"], ["file", "files"]);
            h.caption = w.t("Возвращено на место: ", "Returned: ") + &n;
            if *kept > 0 {
                h.caption += &(w.t(", осталось в карантине: ", ", left in quarantine: ") + &w.number(*kept as u64));
            }
            h.icon = icons::UNDO_2;
        }
        Some(Outcome::Failed(why)) => {
            h.caption = w.t("Не получилось: ", "It did not work: ") + why;
            (h.warns, h.icon) = (true, icons::TRIANGLE_ALERT);
        }
        None if app.checked_at.is_empty() => h.caption = w.t("Ещё не проверено", "Not checked yet"),
        None if parts.is_empty() => {
            h.question = w.t("Всё чисто", "All clean");
            h.caption = w.t("Новых файлов для очистки нет", "There is nothing new to clean");
            h.icon = icons::CIRCLE_CHECK;
        }
        None if ticked == 0 => h.caption = w.t("Отметьте ниже, что очистить", "Tick below what to clean"),
        None => {}
    }
    h.acts = if ticked > 0 { vec![clean(), again()] } else { vec![again()] };
    h
}

fn notes(app: &App) -> Vec<Note> {
    let w = app.words;
    let o = &app.overall;
    let wait = || w.t("Ещё не проверено", "Not checked yet");
    let note = |id: &str, name: String, text: String| Note {
        id: id.into(),
        name: name.into(),
        text: text.into(),
        ..Note::default()
    };
    let mut all = Vec::new();
    if let Some(back) = app.watch.as_ref().map(|g| g.back.count()).filter(|n| *n > 0) {
        let n = w.count(back, ["настройку", "настройки", "настроек"], ["setting", "settings"]);
        let text = w.t("Windows вернула ", "Windows brought back ") + &n;
        all.push(Note { warns: true, ..note("guard", w.t("Страж", "Guard"), text) });
    }
    let found = app.market.updates_found();
    let waiting = match found {
        None => w.t("Проверить новые версии программ", "Check for newer versions"),
        Some(0) => w.t("Все программы обновлены", "Every program is up to date"),
        Some(n) => {
            let programs = w.count(n, ["программы", "программ", "программ"], ["program", "programs"]);
            w.t("Есть для ", "Ready for ") + &programs
        }
    };
    all.push(Note {
        pictures: list(app.market.first_pictures(&app.pictures, 3)),
        ..note("updates", w.t("Обновления", "Updates"), waiting)
    });
    let start = match o.boot {
        Some((last, usual)) => {
            let s = w.t("с", "s");
            format!("{}\u{a0}{s}, {} {}\u{a0}{s}", w.decimal(last, 1), w.t("обычно", "usually"), usual.round())
        }
        // Everything else is known, so Windows has simply not measured a start yet
        None if o.registry.is_some() => w.t("Windows ещё не измерила запуск", "Windows has not measured a start yet"),
        None => wait(),
    };
    let highest = o.boots.iter().copied().fold(1.0, f64::max);
    all.push(Note {
        bars: list(o.boots.iter().map(|b| (b / highest) as f32).collect()),
        ..note("boot", w.t("Запуск Windows", "Windows start"), start)
    });
    let (off, of) = o.privacy.unwrap_or_default();
    let tracking = match o.privacy {
        None => wait(),
        Some((off, all)) if off == all => w.t("Всё отключено", "Everything is off"),
        Some((off, all)) if w.0 == Lang::Ru => format!("Включено {} из {all}", all - off),
        Some((off, all)) => format!("{} of {all} still on", all - off),
    };
    all.push(Note {
        lit: (of - off) as i32,
        all: of as i32,
        ..note("privacy", w.t("Слежка и реклама", "Tracking and ads"), tracking)
    });
    all
}

/// The PC in one line. Measured again every two seconds.
pub fn facts(app: &App) -> Vec<Fact> {
    let w = app.words;
    let l = &app.load;
    let fact =
        |icon: &str, name: String, value: String| Fact { icon: icon.into(), name: name.into(), value: value.into() };
    let mut facts = Vec::new();
    if !app.overall.windows.is_empty() {
        facts.push(fact(icons::MONITOR, app.overall.windows.clone(), String::new()));
    }
    if l.memory.total > 0 {
        let used = l.memory.total.saturating_sub(l.memory.free) as f64 / (1u64 << 30) as f64;
        facts.push(fact(icons::CPU, w.t("Процессор", "Processor"), format!("{}\u{a0}%", l.processor.round())));
        let memory = format!("{} {} {}", w.decimal(used, 1), w.t("из", "of"), w.size(l.memory.total));
        facts.push(fact(icons::MEMORY_STICK, w.t("Память", "Memory"), memory));
    }
    if let Some(d) = app.drives.first() {
        let name = format!("{} {}:", w.t("Диск", "Drive"), d.volume.letter);
        facts.push(fact(icons::HARD_DRIVE, name, w.t("свободно ", "free ") + &w.size(d.volume.free)));
    }
    facts
}

// ---- the map ----

impl App {
    /// The files of this cleaning stay on the map until the next look.
    pub fn keep_parts(&mut self) {
        self.map.kept = parts(self, Stage::Found).into_iter().filter(|p| p.ticked > 0).collect();
        for p in &mut self.map.kept {
            p.found = p.ticked;
        }
        self.map.pointed = -1;
    }

    /// Everything is where it belongs at once: pictures for the README, and a PC that is made up for them.
    fn is_still(&self) -> bool {
        matches!(self.pc, Pc::Demo { slow: false })
    }

    /// The room for the map has changed.
    pub fn map_room(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let view = ui.global::<Overview>();
        let (w, h) = (view.get_room_width(), view.get_room_height());
        if w < 60.0 || h < 40.0 || self.map.room == (w, h) {
            return;
        }
        let first = self.map.room == (0.0, 0.0);
        self.map.room = (w, h);
        if self.is_still() {
            self.map_bodies();
            return;
        }
        // While the window is being resized the picture before stays; the new one is made once the size stands
        let wait = Duration::from_millis(if first { 0 } else { 130 });
        self.map.resized.start(slint::TimerMode::SingleShot, wait, || {
            with(Self::map_bodies);
        });
    }

    /// The scale of Windows is another one now, or the room is.
    fn map_bodies(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let k = ui.window().scale_factor();
        if self.is_still() {
            let view = ui.global::<Overview>();
            self.map.room = (view.get_room_width(), view.get_room_height());
        }
        let size = ((self.map.room.0 * k) as usize, (self.map.room.1 * k) as usize);
        if size.0 < 60 || size.1 < 40 || self.map.relief.is_ready() && self.map.relief.size() == size {
            return;
        }
        let unit = Relief::unit(size.0, size.1);
        if self.is_still() {
            self.map.relief.set_bodies(size, Arc::new(Bodies::new(unit)));
            return self.map_moves(0.0);
        }
        std::thread::spawn(move || {
            let bodies = Arc::new(Bodies::new(unit));
            later(move |a| {
                a.map.relief.set_bodies(size, bodies);
                a.map_draw();
                a.map_moves(0.16);
            });
        });
    }

    /// Tells every block where it belongs; it gets there by itself, in about three times `slow` seconds.
    pub fn map_moves(&mut self, slow: f32) {
        let stage = stage(self);
        let parts = parts(self, stage);
        let sizes: Vec<u64> = parts.iter().map(|p| p.found).collect();
        let one = cell_size(&sizes, BLOCKS);
        let mut ends = Vec::new();
        for bytes in &sizes {
            ends.push(ends.last().copied().unwrap_or(0) + bytes.div_ceil(one) as usize);
        }
        let pointed = if stage == Stage::Moving { -1 } else { self.map.pointed };
        // The others step back only when the chosen share has something to show
        let lit = usize::try_from(pointed).ok().and_then(|n| parts.get(n)).is_some_and(|p| p.ticked > 0);
        let wipe = match &self.busy {
            Some(Busy::Cleaning { wipe, tab: Tab::Overview, .. }) => Some(wipe),
            _ => None,
        };
        self.map.relief.set(|rank, x| {
            let Some(n) = ends.iter().position(|end| rank < *end) else { return NOTHING };
            let share = n as i32;
            let (chosen, back) = (pointed == share, lit && pointed != share);
            let flat = |stuff, opacity| Look {
                stuff,
                share,
                up: 0.0,
                more: if chosen { 0.8 } else { 0.0 },
                opacity: if back { opacity * 0.5 } else { opacity },
                back: false,
            };
            let full =
                Look { stuff: n.min(4), share, up: 1.0, more: if chosen { 1.75 } else { 0.0 }, opacity: 1.0, back };
            match (stage, wipe) {
                (Stage::Moving, Some(wipe)) => match wipe.over(x) {
                    f if f >= 0.74 => flat(5, 0.8),
                    f => Look { up: 1.0 - f, ..full },
                },
                (Stage::Stored, _) => flat(5, 0.8),
                (Stage::Freed, _) => flat(6, 0.55),
                _ if parts[n].ticked == 0 => flat(6, 0.9),
                _ => full,
            }
        });
        let w = self.words;
        let legend = match usize::try_from(pointed).ok().and_then(|n| parts.get(n)) {
            Some(p) => format!("{}, {}", w.of(&p.name), w.size(if p.ticked > 0 { p.ticked } else { p.found })),
            None if parts.is_empty() => String::new(),
            None => w.t("Одна ячейка ", "One block is ") + &w.size(one),
        };
        if let Some(ui) = self.ui.upgrade() {
            let view = ui.global::<Overview>();
            view.set_legend(legend.into());
            view.set_pointed(pointed);
        }
        self.map.slow = slow;
        if self.is_still() || slow == 0.0 {
            self.map.relief.step(1000.0, 0.01);
            self.map.relief.step(1000.0, 0.01);
            self.map_draw();
        } else if stage != Stage::Moving && !self.map.timer.running() {
            self.map.clock = Instant::now();
            // More often than any screen shows pictures: Slint draws only as many as the screen can show
            self.map.timer.start(slint::TimerMode::Repeated, Duration::from_millis(8), || {
                with(Self::map_frame);
            });
        }
    }

    /// One frame of the blocks.
    pub fn map_frame(&mut self) {
        let seconds = self.map.clock.elapsed().as_secs_f32().min(0.05);
        self.map.clock = Instant::now();
        let there = self.map.relief.step(seconds, self.map.slow);
        self.map_draw();
        if there {
            self.map.timer.stop();
        }
    }

    pub fn map_draw(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.tab != Tab::Overview || !self.map.relief.is_ready() {
            self.map.timer.stop();
            return;
        }
        let (w, h) = self.map.relief.size();
        let mut picture = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        let pixels = picture.make_mut_bytes().as_chunks_mut::<4>().0;
        if self.map.flat {
            self.map.relief.draw_flat(pixels);
        } else {
            self.map.relief.draw(pixels);
        }
        ui.global::<Overview>().set_map(slint::Image::from_rgba8_premultiplied(picture));
    }

    /// One frame of a cleaning that was started here.
    pub fn map_cleans(&mut self, seconds: f32) {
        let Some(Busy::Cleaning { wipe, bytes, .. }) = &self.busy else { return };
        let left = (*bytes as f64 * f64::from(1.0 - wipe.way())) as u64;
        if let Some(ui) = self.ui.upgrade() {
            set_number(self.words, &ui, left);
        }
        self.map_moves(0.03);
        self.map.relief.step(seconds, 0.03);
        self.map_draw();
    }

    /// The pointer leaves the map (`None`) or a line of the list. Whoever has it now may have said so already.
    pub fn map_unpoint(&mut self, line: Option<i32>) {
        if line.map_or(self.map.on_map, |n| !self.map.on_map && n == self.map.pointed) {
            self.map_point(-1, false);
        }
    }

    pub fn map_point(&mut self, share: i32, on_map: bool) {
        self.map.on_map = on_map;
        if self.map.pointed != share && !matches!(self.busy, Some(Busy::Cleaning { .. })) {
            self.map.pointed = share;
            self.map_moves(0.045);
        }
    }

    /// The share under a point of the map, in logical pixels.
    pub fn map_under(&self, x: f32, y: f32) -> i32 {
        let k = self.ui.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
        let relief = &self.map.relief;
        if self.map.flat { relief.at_flat(x * k, y * k) } else { relief.at(x * k, y * k) }
    }

    /// Raised blocks or a plain grid.
    pub fn set_map(&mut self, flat: bool) {
        self.map.flat = flat;
        self.settings.other.insert("map".into(), if flat { "flat" } else { "raised" }.into());
        self.pc.save(&self.settings);
        self.show();
        self.map_draw();
    }

    // ---- presses ----

    /// Ticks everything of a share that may go without a question, and once something is ticked, takes all ticks away.
    pub fn tick_share(&mut self, n: usize) {
        let stage = stage(self);
        let Some(part) = parts(self, stage).get(n).cloned() else { return };
        if stage != Stage::Found {
            return self.open_share(n);
        }
        self.set_share(part.kind, part.ticked == 0);
        self.pc.save(&self.settings);
        self.outcome = None;
        self.show();
    }

    fn set_share(&mut self, kind: Kind, on: bool) {
        if kind == Kind::Drives {
            for d in &mut self.drives {
                d.ticks.iter_mut().enumerate().for_each(|(n, t)| *t = on && is_safe(n));
            }
            return;
        }
        let Some((_, _, junk)) = KINDS.iter().find(|(k, ..)| *k == kind) else { return };
        for (n, c) in CATEGORIES.iter().enumerate().filter(|(_, c)| junk.contains(&c.kind)) {
            self.ticks[n] = on && c.ticked;
            self.settings.junk.insert(c.id.into(), self.ticks[n]);
        }
    }

    /// The quiet words above the shares.
    pub fn every_share(&mut self) {
        match stage(self) {
            Stage::Stored => return self.go("quarantine"),
            Stage::Freed => return self.go("history"),
            Stage::Moving => return,
            Stage::Found => {}
        }
        let parts = parts(self, Stage::Found);
        let on = !parts.iter().all(|p| p.ticked >= p.found);
        parts.iter().for_each(|p| self.set_share(p.kind, on));
        self.pc.save(&self.settings);
        self.outcome = None;
        self.show();
    }

    /// The page where the files of a share are listed.
    pub fn open_share(&mut self, n: usize) {
        let stage = stage(self);
        let Some(part) = parts(self, stage).get(n).cloned() else { return };
        match stage {
            Stage::Moving => {}
            Stage::Stored => self.go("quarantine"),
            Stage::Freed => self.go("history"),
            Stage::Found if part.kind == Kind::Drives => self.go("drives"),
            Stage::Found => {
                let junk = KINDS.iter().find(|(k, ..)| *k == part.kind).map_or(&[][..], |(.., junk)| *junk);
                let row = CATEGORIES.iter().position(|c| Some(&c.kind) == junk.first()).unwrap_or(0);
                self.go("junk");
                self.pick(row);
            }
        }
    }

    /// Arrows, the space bar and Enter on the overview.
    pub fn overview_key(&mut self, key: &str) {
        let count = parts(self, stage(self)).len() as i32;
        let at = self.map.pointed;
        match key {
            "down" if count > 0 => self.map_point((at + 1).min(count - 1), false),
            "up" if count > 0 => self.map_point((at - 1).max(0), false),
            "space" if at >= 0 => self.tick_share(at as usize),
            "enter" if at >= 0 => self.open_share(at as usize),
            "refresh" => self.look(),
            _ => {}
        }
    }
}
