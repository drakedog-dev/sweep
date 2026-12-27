//! Turns what the window knows into what each page shows.

use slint::{ComponentHandle, Model};
use sweep_core::drives::ROWS;
use sweep_core::junk::CATEGORIES;

use crate::state::{App, Busy, Outcome, TABS, Tab, list, sync};
use crate::words::{Text, Words, cell_size};
use crate::{Act, Block, Cell, Column, Main, Mark, Nav, Page, Pair, Row, Run, Section, Toggle, Tool, icons, lists};

/// The rows of the overview lead to these sections.
pub const OVERVIEW: [&str; 7] = ["junk", "drives", "registry", "startup", "privacy", "updates", "boot"];

/// Everything one page shows.
#[derive(Default)]
pub struct View {
    pub title: String,
    pub tools: Vec<Tool>,
    pub number: String,
    pub number_tail: String,
    pub say: String,
    pub say_more: String,
    pub acts: Vec<Act>,
    pub cells: Vec<i32>,
    pub columns_of_cells: usize,
    pub runs: Vec<Run>,
    /// Share of the height of the runs.
    pub average: f32,
    pub marks: Vec<Mark>,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Rows end with a switch.
    pub flips: bool,
    pub chosen: Option<usize>,
    pub empty: String,
    pub pane: Option<Pane>,
    pub facts: Vec<Pair>,
    pub remark: String,
    /// The page as text, for the clipboard.
    pub copy: String,
    /// Words at the right end of the line above.
    pub corner: String,
    pub search: Option<Search>,
    /// What stands behind the tool with an arrow.
    pub menu: Vec<Act>,
    /// The cell with a frame around it.
    pub framed: Option<usize>,
    /// Cells stand for rows and can be pressed.
    pub cells_press: bool,
    /// Groups of cells instead of one field.
    pub blocks: Vec<BlockOf>,
    pub block_columns: usize,
    pub block_lines: usize,
    pub blocks_press: bool,
    /// Rows end with a button that removes.
    pub bins: bool,
    /// Rows begin with pictures of programs.
    pub pictures: bool,
}

/// A group of cells with its name below.
#[derive(Default)]
pub struct BlockOf {
    pub label: String,
    pub strong: bool,
    pub cells: Vec<i32>,
}

pub struct Search {
    pub text: String,
    pub hint: String,
}

#[derive(Default)]
pub struct Pane {
    pub title: String,
    pub text: String,
    pub pairs: Vec<Pair>,
    pub note: String,
    pub acts: Vec<Act>,
    pub picture: Option<slint::Image>,
    pub toggles: Vec<Toggle>,
}

// Tones of a cell in the list, see `ui/page.slint`
pub const DIM: i32 = 0;
pub const PLAIN: i32 = 1;
pub const WARN: i32 = 2;
pub const LINK: i32 = 3;
pub const GOOD: i32 = 4;

pub fn show(app: &App, ui: &Main) {
    menu(app, ui);
    let v = match app.tab {
        Tab::Overview => overview(app),
        Tab::Junk => junk(app),
        Tab::Drives => drives(app),
        _ => lists::view(app),
    };
    let page = ui.global::<Page>();
    page.set_title(v.title.into());
    sync(&app.shown.tools, v.tools);
    page.set_number_tail(v.number_tail.into());
    page.set_say(v.say.into());
    page.set_say_more(v.say_more.into());
    sync(&app.shown.acts, v.acts);
    sync(&app.shown.marks, v.marks);
    sync(&app.shown.runs, v.runs);
    page.set_average(v.average);
    page.set_marks_room(
        !v.blocks.is_empty() || matches!(app.tab, Tab::Overview | Tab::Privacy | Tab::Boot | Tab::Programs),
    );
    page.set_block_columns(v.block_columns.max(1) as i32);
    page.set_block_lines(v.block_lines.max(1) as i32);
    page.set_blocks_press(v.blocks_press);
    let block = |b: BlockOf| Block { label: b.label.into(), strong: b.strong, cells: list(b.cells) };
    sync(&app.shown.blocks, v.blocks.into_iter().map(block).collect());
    page.set_framed(v.framed.map_or(-1, |n| n as i32));
    page.set_cells_press(v.cells_press);
    page.set_corner(v.corner.into());
    sync(&app.shown.menu, v.menu);
    page.set_has_search(v.search.is_some());
    if let Some(search) = v.search {
        page.set_search_hint(search.hint.into());
        // Only what differs: the cursor must not jump while the user types
        if page.get_search() != search.text.as_str() {
            page.set_search(search.text.into());
        }
    }
    page.set_has_bins(v.bins);
    page.set_pictures(v.pictures);
    // While the eraser is on this page, the number and the cells are its own
    let wiping = matches!(&app.busy, Some(Busy::Cleaning { tab, .. }) if *tab == app.tab);
    if let (true, Some(Busy::Cleaning { cells, columns, .. })) = (wiping, &app.busy) {
        if app.cells.row_count() != cells.len() {
            app.cells.set_vec(cells.clone());
        }
        page.set_cell_columns(*columns as i32);
    } else {
        page.set_eraser(false);
        page.set_number(v.number.into());
        page.set_cell_columns(v.columns_of_cells.max(1) as i32);
        sync(&app.cells, v.cells);
    }
    sync(&app.shown.columns, v.columns);
    page.set_has_flips(v.flips);
    sync(&app.shown.rows, v.rows);
    page.set_chosen_row(v.chosen.map_or(-1, |n| n as i32));
    page.set_empty(v.empty.into());
    page.set_has_pane(v.pane.is_some());
    let pane = v.pane.unwrap_or_default();
    page.set_pane_pictured(pane.picture.is_some());
    page.set_pane_picture(pane.picture.unwrap_or_default());
    sync(&app.shown.toggles, pane.toggles);
    page.set_pane_title(pane.title.into());
    page.set_pane_text(pane.text.into());
    sync(&app.shown.pairs, pane.pairs);
    page.set_pane_note(pane.note.into());
    sync(&app.shown.pane_acts, pane.acts);
    sync(&app.shown.facts, v.facts);
    page.set_remark(v.remark.into());
}

/// The words of the window itself; they change only with the language.
pub fn frame(words: Words, ui: &Main) {
    ui.set_name_theme(words.t("Тёмное или светлое стекло", "Dark or light glass").into());
    ui.set_name_minimise(words.t("Свернуть", "Minimise").into());
    ui.set_name_maximise(words.t("Развернуть", "Maximise").into());
    ui.set_name_close(words.t("Закрыть", "Close").into());
}

fn menu(app: &App, ui: &Main) {
    let w = app.words;
    let head = |ru, en| Section { text: w.t(ru, en).into(), ..Section::default() };
    let item = |id: &str, icon: &str, ru, en, count: String| Section {
        id: id.into(),
        icon: icon.into(),
        text: w.t(ru, en).into(),
        count: count.into(),
        ready: TABS.iter().any(|(_, name)| *name == id),
    };
    let size = |bytes: u64| if bytes > 0 { w.size(bytes) } else { String::new() };
    let number = |n: Option<usize>| n.filter(|n| *n > 0).map(|n| w.number(n as u64)).unwrap_or_default();
    let none = String::new;
    let boot = app.overall.boot.map(|(last, _)| format!("{}\u{a0}{}", last.round(), w.t("с", "s"))).unwrap_or_default();
    let allowed = app.overall.privacy.map(|(off, all)| all - off);
    let updates = app.market.count(true).unwrap_or_else(|| number(app.market.updates_found()));
    let sections = vec![
        item("overview", icons::LAYOUT_GRID, "Обзор", "Overview", none()),
        head("Очистка", "Clean-up"),
        item("junk", icons::TRASH_2, "Мусор", "Junk", size(app.junk_bytes())),
        item("drives", icons::HARD_DRIVE, "Диски", "Drives", size(app.drive_bytes(false))),
        item("registry", icons::DATABASE, "Реестр", "Registry", number(app.overall.registry)),
        item("gone", icons::FOLDER_X, "Остатки программ", "Traces of programs", none()),
        head("Программы", "Programs"),
        item("programs", icons::BOX, "Установленные", "Installed", number(app.installed.count())),
        item("updates", icons::CIRCLE_ARROW_UP, "Обновления", "Updates", updates),
        item("install", icons::DOWNLOAD, "Установка", "Install", app.market.count(false).unwrap_or_default()),
        item("builtin", icons::BLOCKS, "Встроенные", "Built-in", none()),
        head("Windows", "Windows"),
        item("startup", icons::POWER, "Автозагрузка", "Startup", number(app.overall.startup)),
        item("boot", icons::TIMER, "Запуск Windows", "Windows start", boot),
        item("privacy", icons::EYE_OFF, "Слежка и реклама", "Tracking and ads", number(allowed)),
        item("guard", icons::RADAR, "Страж", "Guard", number(app.watch.as_ref().map(|g| g.back.count()))),
        item("services", icons::COG, "Службы", "Services", none()),
        item("speed", icons::SLIDERS_HORIZONTAL, "Скорость", "Speed", none()),
        item("system", icons::CPU, "Система", "System", none()),
    ];
    let nav = ui.global::<Nav>();
    sync(&app.shown.sections, sections);
    let mut below = Vec::new();
    if let Some(new) = app.own.new_version() {
        below.push(Section {
            id: "new-version".into(),
            icon: icons::CIRCLE_ARROW_UP.into(),
            text: format!("Sweep {}", new.version).into(),
            count: w.t("новая", "new").into(),
            ready: true,
        });
    }
    below.extend([
        item("history", icons::HISTORY, "История", "History", none()),
        item("quarantine", icons::ARCHIVE, "Карантин", "Quarantine", none()),
        item("backups", icons::ARCHIVE_RESTORE, "Копии реестра", "Registry backups", none()),
        item("settings", icons::SETTINGS, "Настройки", "Settings", none()),
    ]);
    sync(&app.shown.below, below);
    let current = TABS.iter().find(|(tab, _)| *tab == app.tab).map_or("", |(_, name)| name);
    nav.set_current(current.into());
}

// ---- the big number and what stands next to it ----

/// `size` bytes of one kind of cell, see `ui/page.slint`.
type Share = (u64, i32);

/// Lays the shares out column after column, so each of them is one block. Returns the cells row after row, the size of
/// one cell, and the column in which every share begins.
pub fn field(shares: &[Share], columns: usize, lines: usize) -> (Vec<i32>, u64, Vec<usize>) {
    let sizes: Vec<u64> = shares.iter().map(|s| s.0).collect();
    let one = cell_size(&sizes, columns * lines);
    let mut cells = vec![0; columns * lines];
    let (mut n, mut starts) = (0, Vec::new());
    for (bytes, kind) in shares {
        starts.push(n / lines);
        for _ in 0..bytes.div_ceil(one) {
            if let Some(c) = cells.get_mut((n % lines) * columns + n / lines) {
                *c = *kind;
            }
            n += 1;
        }
    }
    (cells, one, starts)
}

pub fn act(id: &str, label: String, main: bool) -> Act {
    Act { id: id.into(), text: label.into(), main }
}

pub fn tool(id: &str, icon: &str, label: String, enabled: bool) -> Tool {
    Tool { id: id.into(), icon: icon.into(), text: label.into(), enabled, menu: false }
}

/// Ticks everything, and once everything is ticked, nothing.
fn select_all(app: &App, enabled: bool) -> Tool {
    let w = app.words;
    let label = if app.all_ticked() {
        w.t("Снять всё", "Select none")
    } else {
        w.t("Выбрать всё", "Select all")
    };
    tool("all", icons::CHECK_CHECK, label, enabled)
}

/// The number, the words and the buttons: they depend on what is going on, not on the page.
fn hero(app: &App, v: &mut View, found: u64, what: String, more: String) {
    let w = app.words;
    v.number = w.size(found);
    (v.say, v.say_more) = (what, more);
    match &app.busy {
        Some(Busy::Looking { at, .. }) => {
            v.say = w.t("проверяю", "looking");
            v.say_more = at.clone();
            v.acts = vec![act("stop", w.t("Остановить", "Stop"), false)];
            if app.can_clean() {
                v.acts.push(act("clean", w.t("Очистить", "Clean"), true));
            }
            return;
        }
        Some(Busy::Cleaning { job, tab, .. }) if *tab == app.tab => {
            v.say = w.t("осталось перенести", "left to move");
            v.say_more = w.t("в карантин", "to quarantine");
            if !job.cancelled() {
                v.acts = vec![act("stop", w.t("Остановить", "Stop"), false)];
            }
            return;
        }
        Some(Busy::Finishing(ru, en)) => {
            if let Some((_, Outcome::Stored { done })) = &app.outcome {
                v.number = w.size(done.moved.bytes);
            }
            v.say = w.t(ru, en);
            v.say_more = String::new();
            return;
        }
        _ => {}
    }
    match app.outcome.as_ref().filter(|(tab, _)| *tab == app.tab).map(|(_, o)| o) {
        Some(Outcome::Stored { done }) => {
            v.number = w.size(done.moved.bytes + done.emptied);
            if done.moved.bytes == 0 {
                v.say = w.t("освобождено", "freed");
                v.say_more = w.t("корзина пуста", "the Recycle Bin is empty");
            } else {
                v.number = w.size(done.moved.bytes);
                v.say = w.t("в карантине", "in quarantine");
                v.say_more = w.t("место освободится через 30 дней", "the space will be free in 30 days");
                v.acts = vec![
                    act("back", w.t("Вернуть", "Put back"), false),
                    act("free", w.t("Освободить сейчас", "Free it now"), true),
                ];
            }
            if done.moved.skipped > 0 {
                let files = w.count(
                    done.moved.skipped,
                    ["файл занят", "файла заняты", "файлов заняты"],
                    ["file is", "files are"],
                );
                v.remark = files + &w.t(" другими программами и остались", " in use by other programs and stayed");
            } else if done.emptied > 0 && done.moved.bytes > 0 {
                v.remark =
                    w.t("Корзина очищена, освободилось ", "The Recycle Bin is empty, freed ") + &w.size(done.emptied);
            }
            return;
        }
        Some(Outcome::Freed { bytes }) => {
            v.number = format!("+{}", w.size(*bytes));
            v.say = w.t("свободного места", "of free space");
            let free = |d: &crate::state::Drive| format!("{}: {}", d.volume.letter, w.size(d.volume.free));
            let drives: Vec<String> = app.drives.iter().map(free).collect();
            v.say_more = w.t("теперь свободно ", "free now ") + &drives.join(", ");
            return;
        }
        Some(Outcome::Returned { items, kept }) => {
            let n = w.count(*items, ["файл", "файла", "файлов"], ["file", "files"]);
            v.remark = w.t("Возвращено на место: ", "Returned: ") + &n;
            if *kept > 0 {
                let kept = w.number(*kept as u64);
                v.remark += &(w.t(", осталось в карантине: ", ", left in quarantine: ") + &kept);
            }
        }
        Some(Outcome::Failed(why)) => {
            v.remark = w.t("Не получилось: ", "It did not work: ") + why;
        }
        None => {}
    }
    if found > 0 {
        let mut clean = act("clean", w.t("Очистить", "Clean"), true);
        clean.main = app.busy.is_none();
        v.acts = vec![clean];
    }
}

fn is_looking(app: &App) -> bool {
    matches!(app.busy, Some(Busy::Looking { .. }))
}

/// A share turns pale once it lies in quarantine, and disappears when the space is free.
fn after(app: &App, shares: &mut Vec<Share>) {
    match app.outcome.as_ref().filter(|(tab, _)| *tab == app.tab) {
        Some((_, Outcome::Stored { done })) if !is_looking(app) => *shares = vec![(done.moved.bytes, 3)],
        _ => {}
    }
}

// ---- pages ----

fn overview(app: &App) -> View {
    let w = app.words;
    let (junk, drives) = (app.junk_bytes(), app.drive_bytes(true));
    let mut shares = vec![(junk, 1), (drives, 2)];
    after(app, &mut shares);
    let columns = (app.field / 34.0).round().clamp(12.0, 80.0) as usize;
    let (cells, one, starts) = field(&shares, columns, 3);
    let mut v = View {
        title: w.t("Обзор", "Overview"),
        tools: vec![tool("look", icons::REFRESH_CW, w.t("Проверить снова", "Check again"), app.busy.is_none())],
        cells,
        columns_of_cells: columns,
        columns: vec![column("", 230.0, false), column("", 0.0, false), column("", 150.0, true)],
        facts: Vec::new(),
        remark: if app.checked_at.is_empty() {
            String::new()
        } else {
            w.t("Проверено в ", "Checked at ") + &app.checked_at
        },
        ..View::default()
    };
    let found = junk + drives;
    let clean = found == 0 && !app.checked_at.is_empty();
    let what = if clean {
        w.t("мусора нет", "no junk")
    } else {
        w.t("можно освободить", "can be freed")
    };
    let more = if found > 0 {
        w.t("одна ячейка ", "one cell is ") + &w.size(one)
    } else if clean {
        w.t("всё чисто", "all clean")
    } else {
        w.t("ещё не проверено", "not checked yet")
    };
    hero(app, &mut v, found, what, more);
    if shares.len() == 2 && shares.iter().any(|s| s.0 > 0) {
        let names = [w.t("мусор", "junk"), w.t("на дисках", "on the drives")];
        for ((share, start), name) in shares.iter().zip(starts).zip(names).filter(|((s, _), _)| s.0 > 0) {
            // A short share leaves no room for the words of the next one
            let at =
                if v.marks.is_empty() { start as f32 } else { (start as f32).max(170.0 / app.field * columns as f32) };
            v.marks.push(Mark {
                text: w.size(share.0).into(),
                note: name.into(),
                at: at / columns as f32,
                ..Mark::default()
            });
        }
    }
    let o = &app.overall;
    let wait = || (w.t("ещё не проверено", "not checked yet"), DIM);
    let value = |s: Option<String>| s.map_or_else(wait, |s| (s, PLAIN));
    let known = |bytes: u64, done: bool| if done { amount(w, bytes) } else { wait() };
    let programs = |n| w.count(n, ["программа", "программы", "программ"], ["program", "programs"]);
    let letters: Vec<String> = app.drives.iter().map(|d| format!("{}:", d.volume.letter)).collect();
    let rows = [
        (
            icons::TRASH_2,
            w.t("Мусор", "Junk"),
            w.t("временные файлы, кэш, журналы", "temporary files, caches, logs"),
            known(junk, app.junk.iter().all(Option::is_some)),
        ),
        (
            icons::HARD_DRIVE,
            w.t("Диски", "Drives"),
            w.t("забытые файлы на ", "forgotten files on ") + &w.list(&letters),
            known(drives, !app.drives.is_empty() && app.drives.iter().all(|d| d.junk.is_some())),
        ),
        (
            icons::DATABASE,
            w.t("Реестр", "Registry"),
            w.t("записи удалённых программ", "entries of removed programs"),
            match o.registry {
                Some(0) => (w.t("чисто", "clean"), DIM),
                n => value(n.map(|n| w.number(n as u64))),
            },
        ),
        (
            icons::POWER,
            w.t("Автозагрузка", "Startup"),
            w.t("запускаются вместе с Windows", "start together with Windows"),
            value(o.startup.map(programs)),
        ),
        (
            icons::EYE_OFF,
            w.t("Слежка и реклама", "Tracking and ads"),
            w.t("Windows отправляет данные", "Windows sends data"),
            value(
                o.privacy
                    .map(|(off, all)| format!("{} {} {} {}", all - off, w.t("из", "of"), all, w.t("включено", "on"))),
            ),
        ),
        (
            icons::CIRCLE_ARROW_UP,
            w.t("Обновления", "Updates"),
            w.t("новые версии программ", "newer versions of programs"),
            match app.market.updates_found() {
                Some(0) => (w.t("всё обновлено", "up to date"), DIM),
                None => (w.t("проверить", "check"), LINK),
                n => value(n.map(programs)),
            },
        ),
        (
            icons::TIMER,
            w.t("Запуск Windows", "Windows start"),
            o.boot
                .map(|(_, usual)| format!("{} {}\u{a0}{}", w.t("обычно", "usually"), usual.round(), w.t("с", "s")))
                .unwrap_or_else(|| w.t("как быстро включается ПК", "how fast the PC starts")),
            match o.boot {
                // Everything else is known, so Windows has simply not measured a start yet
                None if o.registry.is_some() => (w.t("нет данных", "no data"), DIM),
                boot => value(boot.map(|(last, _)| format!("{}\u{a0}{}", w.decimal(last, 1), w.t("с", "s")))),
            },
        ),
    ];
    v.rows = rows
        .into_iter()
        .map(|(icon, name, note, (value, tone))| Row {
            tick: -1,
            flip: -1,
            leads: true,
            icon: icon.into(),
            name: name.into(),
            cells: list(vec![cell(note, DIM), cell(value, tone)]),
            ..Row::default()
        })
        .collect();
    v.facts = overview_facts(app);
    v
}

pub fn overview_facts(app: &App) -> Vec<Pair> {
    let w = app.words;
    let l = &app.load;
    let mut facts = Vec::new();
    if l.memory.total > 0 {
        let used = l.memory.total.saturating_sub(l.memory.free);
        let of = if w.0 == sweep_core::Lang::Ru { "из" } else { "of" };
        facts.push(pair(w.t("Процессор", "Processor"), format!("{}\u{a0}%", l.processor.round())));
        facts.push(pair(
            w.t("Память", "Memory"),
            format!("{} {of} {}", w.decimal(used as f64 / (1u64 << 30) as f64, 1), w.size(l.memory.total)),
        ));
    }
    if let Some(d) = app.drives.first() {
        facts.push(pair(
            format!("{} {}:", w.t("Диск", "Drive"), d.volume.letter),
            w.t("свободно ", "free ") + &w.size(d.volume.free),
        ));
    }
    facts
}

fn junk(app: &App) -> View {
    let w = app.words;
    let ticked = app.junk_bytes();
    let mut shares: Vec<Share> = Vec::new();
    for on in [true, false] {
        for (n, look) in app.junk.iter().enumerate().filter(|(n, _)| app.ticks[*n] == on) {
            let kind = match (on, n == app.chosen) {
                (true, false) => 1,
                (true, true) => 2,
                (false, false) => 5,
                (false, true) => 6,
            };
            shares.push((look.as_ref().map_or(0, |l| l.bytes), kind));
        }
    }
    after(app, &mut shares);
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let (cells, _, _) = field(&shares, columns, 2);
    let free = !matches!(app.busy, Some(Busy::Cleaning { .. }));
    let count = app.ticks.iter().filter(|t| **t).count();
    let mut v = View {
        title: w.t("Мусор", "Junk"),
        tools: vec![
            tool("look", icons::REFRESH_CW, w.t("Проверить снова", "Check again"), app.busy.is_none()),
            select_all(app, free),
        ],
        cells,
        columns_of_cells: columns,
        columns: vec![
            column(&w.t("Что", "What"), 232.0, false),
            column(&w.t("Пояснение", "About"), 0.0, false),
            column(&w.t("Файлов", "Files"), 70.0, true),
            column(&w.t("Размер", "Size"), 84.0, true),
        ],
        chosen: Some(app.chosen),
        remark: w.t("Файлы 30 дней лежат в карантине", "Files stay in quarantine for 30 days"),
        ..View::default()
    };
    v.facts = free_space(app);
    let more = format!("{count} {} {} {}", w.t("из", "of"), CATEGORIES.len(), w.t("видов мусора", "kinds of junk"));
    let what = if ticked == 0 && !is_looking(app) && !app.checked_at.is_empty() {
        w.t("чистить нечего", "nothing to clean")
    } else {
        w.t("выбрано", "selected")
    };
    hero(app, &mut v, ticked, what, more);
    v.rows = CATEGORIES
        .iter()
        .enumerate()
        .map(|(n, c)| {
            let look = app.junk[n].as_ref();
            let (note, tone) = short_note(c.id);
            Row {
                tick: i32::from(app.ticks[n]),
                flip: -1,
                name: w.of(&c.name).into(),
                cells: list(vec![
                    cell(w.of(&note).to_string(), tone),
                    cell(look.filter(|l| l.files > 0).map(|l| w.number(l.files)).unwrap_or_default(), DIM),
                    look.map(|l| amount(w, l.bytes)).map(|(s, tone)| cell(s, tone)).unwrap_or_default(),
                ]),
                ..Default::default()
            }
        })
        .collect();
    if let Some(c) = CATEGORIES.get(app.chosen) {
        let parts = app.junk[app.chosen].as_ref().map(|l| l.parts.clone()).unwrap_or_default();
        v.pane = Some(Pane {
            title: w.of(&c.name).into(),
            text: w.of(&c.hint).into(),
            pairs: parts.iter().map(|(name, bytes)| pair(w.of(name).into(), w.size(*bytes))).collect(),
            note: app
                .last_cleaning
                .as_ref()
                .and_then(|t| day(w, t))
                .map(|d| w.t("Последняя очистка ", "Last cleaned on ") + &d)
                .unwrap_or_default(),
            ..Default::default()
        });
    }
    v
}

/// A few words for the list; the whole explanation stands in the pane.
fn short_note(id: &str) -> (Text, i32) {
    match id {
        "temp" => (Text::new("из Temp, старше суток", "from Temp, older than a day"), DIM),
        "bin" => (Text::new("удаляется навсегда", "deleted for good"), WARN),
        "thumbs" => (Text::new("Windows создаст их заново", "Windows makes them again"), DIM),
        "wu" => (Text::new("обновления уже стоят", "installers already applied"), DIM),
        "dumps" => (Text::new("сведения о сбоях программ", "details of program crashes"), DIM),
        "logs" => (Text::new("старше 30 дней", "older than 30 days"), DIM),
        "cache" => (Text::new("сначала закройте браузеры", "close the browsers first"), DIM),
        "history" => (Text::new("сайты и список загрузок", "sites and the download list"), DIM),
        _ => (Text::new("вы выйдете со всех сайтов", "you will be signed out of all sites"), WARN),
    }
}

fn drives(app: &App) -> View {
    let w = app.words;
    let at = app.drive_rows();
    let pile =
        |d: usize, n: usize| app.drives[d].junk.as_ref().map(|j| j.pile(ROWS[n].kind)).cloned().unwrap_or_default();
    let mut shares: Vec<Share> = Vec::new();
    for on in [true, false] {
        for (row, (d, n)) in at.iter().enumerate().filter(|(_, (d, n))| app.drives[*d].ticks[*n] == on) {
            let kind = if on { 1 } else { 5 } + i32::from(row == app.chosen);
            shares.push((pile(*d, *n).bytes, kind));
        }
    }
    after(app, &mut shares);
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let (cells, _, _) = field(&shares, columns, 2);
    let free = !matches!(app.busy, Some(Busy::Cleaning { .. }));
    let mut v = View {
        title: w.t("Диски", "Drives"),
        tools: vec![
            tool("look", icons::REFRESH_CW, w.t("Проверить снова", "Check again"), app.busy.is_none()),
            select_all(app, free),
        ],
        cells,
        columns_of_cells: columns,
        columns: vec![
            column(&w.t("Что", "What"), 0.0, false),
            column(&w.t("Диск", "Drive"), 136.0, false),
            column(&w.t("Файлов", "Files"), 70.0, true),
            column(&w.t("Размер", "Size"), 84.0, true),
        ],
        chosen: Some(app.chosen),
        empty: if is_looking(app) {
            String::new()
        } else {
            w.t("Забытых файлов нет", "No forgotten files")
        },
        remark: w.t("Файлы 30 дней лежат в карантине", "Files stay in quarantine for 30 days"),
        ..View::default()
    };
    v.facts = free_space(app);
    let ticked = app.drive_bytes(false);
    let what = if at.is_empty() && !is_looking(app) {
        w.t("мусора нет", "no junk")
    } else {
        w.t("выбрано", "selected")
    };
    let letters: Vec<String> = app.drives.iter().map(|d| format!("{}:", d.volume.letter)).collect();
    hero(app, &mut v, ticked, what, w.t("забытые файлы на ", "forgotten files on ") + &w.list(&letters));
    v.rows = at
        .iter()
        .map(|(d, n)| {
            let (drive, p) = (&app.drives[*d], pile(*d, *n));
            let title = if drive.volume.label.is_empty() {
                format!("{}:", drive.volume.letter)
            } else {
                format!("{}: {}", drive.volume.letter, drive.volume.label)
            };
            Row {
                tick: i32::from(drive.ticks[*n]),
                flip: -1,
                name: w.of(&ROWS[*n].name).into(),
                cells: list(vec![cell(title, DIM), cell(w.number(p.items), DIM), cell(w.size(p.bytes), PLAIN)]),
                ..Default::default()
            }
        })
        .collect();
    if let Some((d, n)) = at.get(app.chosen) {
        let volume = &app.drives[*d].volume;
        v.pane = Some(Pane {
            title: w.of(&ROWS[*n].name).into(),
            text: w.of(&ROWS[*n].hint).into(),
            pairs: vec![
                pair(w.t("Диск", "Drive"), format!("{}:", volume.letter)),
                pair(w.t("Всего", "Size"), w.size(volume.total)),
                pair(w.t("Свободно", "Free"), w.size(volume.free)),
            ],
            note: String::new(),
            ..Default::default()
        });
    }
    v
}

// ---- small things ----

/// `share` of `cells` cells of one kind, the rest empty.
pub fn filled(cells: usize, share: f32, kind: i32) -> Vec<i32> {
    let full = (share.clamp(0.0, 1.0) * cells as f32).round() as usize;
    (0..cells).map(|n| if n < full { kind } else { 0 }).collect()
}

/// What the colours of the cells mean: kind, number, words, one next to the other.
pub fn legend(app: &App, of: Vec<(i32, String, String)>) -> Vec<Mark> {
    let mut at = 0.0;
    of.into_iter()
        .map(|(kind, text, note)| {
            let mark = Mark { text: text.into(), note: note.into(), at: at / app.field, kind };
            at += 158.0;
            mark
        })
        .collect()
}

/// How much is free on every drive, for the line below.
pub fn free_space(app: &App) -> Vec<Pair> {
    let w = app.words;
    let one = |d: &crate::state::Drive| {
        pair(
            format!("{} {}:", w.t("Диск", "Drive"), d.volume.letter),
            w.t("свободно ", "free ") + &w.size(d.volume.free),
        )
    };
    app.drives.iter().take(3).map(one).collect()
}

/// A size for the list; nothing is said to be clean, not "0 B".
pub fn amount(w: Words, bytes: u64) -> (String, i32) {
    if bytes == 0 { (w.t("чисто", "clean"), DIM) } else { (w.size(bytes), PLAIN) }
}

pub fn column(title: &str, width: f32, right: bool) -> Column {
    Column { title: title.into(), width, right, sort: 0 }
}

pub fn cell(s: String, tone: i32) -> Cell {
    Cell { text: s.into(), tone }
}

pub fn pair(name: String, value: String) -> Pair {
    Pair { name: name.into(), value: value.into() }
}

/// `2026-12-03T14:05:09` as `3 декабря`.
pub fn day(w: Words, time: &str) -> Option<String> {
    use chrono::Datelike;
    let t = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S").ok()?;
    const MONTHS: [Text; 12] = [
        Text::new("января", "January"),
        Text::new("февраля", "February"),
        Text::new("марта", "March"),
        Text::new("апреля", "April"),
        Text::new("мая", "May"),
        Text::new("июня", "June"),
        Text::new("июля", "July"),
        Text::new("августа", "August"),
        Text::new("сентября", "September"),
        Text::new("октября", "October"),
        Text::new("ноября", "November"),
        Text::new("декабря", "December"),
    ];
    Some(format!("{}\u{a0}{}", t.day(), w.of(&MONTHS[t.month0() as usize])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweep_core::Lang;

    #[test]
    fn shares_stand_next_to_each_other() {
        const MIB: u64 = 1 << 20;
        let (cells, one, starts) = field(&[(4 * MIB, 1), (2 * MIB, 2)], 3, 2);
        assert_eq!((one, starts), (MIB, vec![0, 2]));
        assert_eq!(cells, [1, 1, 2, 1, 1, 2], "column after column");
        assert_eq!(field(&[(0, 1)], 4, 1).0, [0; 4]);
    }

    #[test]
    fn dates() {
        assert_eq!(day(Words(Lang::Ru), "2026-12-03T14:05:09").unwrap(), "3\u{a0}декабря");
        assert!(day(Words(Lang::En), "yesterday").is_none());
    }
}
