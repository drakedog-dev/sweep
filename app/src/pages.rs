//! Turns what the window knows into what each page shows.

use slint::{ComponentHandle, Model};
use sweep_core::drives::{Kind, ROWS};
use sweep_core::junk::CATEGORIES;
use sweep_core::quarantine::Moved;

use crate::state::{App, Busy, Outcome, TABS, Tab, list, sync};
use crate::words::{Text, Words, cell_size, narrow};
use crate::{
    Act, Block, Cell, Column, DriveBox, Finder, Main, Mark, Nav, Page, Pair, Row, Run, Section, Tile, Toggle, Tool,
    icons, lists, overview,
};

/// Pages that belong together stand under one name in the menu and next to each other above the page. The first one opens.
pub const FAMILIES: [&[(Tab, Text)]; 5] = [
    &[
        (Tab::Registry, Text::new("Реестр", "Registry")),
        (Tab::Gone, Text::new("Удалённые программы", "Removed programs")),
    ],
    &[
        (Tab::Programs, Text::new("Программы", "Programs")),
        (Tab::Builtin, Text::new("Встроенные в Windows", "Built into Windows")),
    ],
    &[
        (Tab::Boot, Text::new("Скорость запуска", "How fast")),
        (Tab::Startup, Text::new("Автозагрузка", "Startup programs")),
    ],
    &[
        (Tab::Speed, Text::new("Скорость", "Speed")),
        (Tab::Services, Text::new("Службы", "Services")),
        (Tab::System, Text::new("О компьютере", "About this PC")),
    ],
    &[
        (Tab::Quarantine, Text::new("Файлы", "Files")),
        (Tab::Backups, Text::new("Копии реестра", "Registry backups")),
        (Tab::History, Text::new("История", "History")),
    ],
];

/// The page that stands for this one in the menu.
fn first_of(tab: Tab) -> Tab {
    FAMILIES.iter().find(|f| f.iter().any(|(t, _)| *t == tab)).map_or(tab, |f| f[0].0)
}

pub fn name_of(tab: Tab) -> &'static str {
    TABS.iter().find(|(t, _)| *t == tab).map_or("", |(_, name)| name)
}

/// Everything one page shows.
#[derive(Default)]
pub struct View {
    /// Only when it is not the name in the menu: a page on top of a page.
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
    /// Drives to choose from, and the words in front of them.
    pub drives: Vec<DriveBox>,
    pub drives_title: String,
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
    /// A drive as a map, instead of the field of cells.
    pub tiles: Vec<Tile>,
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
    /// Short ones next to each other, above the others.
    pub twins: Vec<Act>,
    pub picture: Option<slint::Image>,
    pub toggles: Vec<Toggle>,
}

// Tones of a cell in the list, see `ui/page.slint`
pub const DIM: i32 = 0;
pub const PLAIN: i32 = 1;
pub const WARN: i32 = 2;
pub const LINK: i32 = 3;
pub const GOOD: i32 = 4;

pub fn show(app: &mut App, ui: &Main) {
    let page = ui.global::<Page>();
    page.set_title(menu(app, ui).into());
    ui.global::<Nav>().set_overview(app.tab == Tab::Overview);
    if app.tab == Tab::Overview {
        tabs(app, true);
        if !matches!(&app.busy, Some(Busy::Cleaning { tab: Tab::Overview, .. })) {
            page.set_eraser(false);
        }
        return overview::show(app, ui);
    }
    page.set_stamp(Default::default());
    let app = &*app;
    let v = match app.tab {
        _ if app.peek.is_some() => app.peek.as_ref().map(|p| crate::peek::page(app, p)).unwrap_or_default(),
        Tab::Junk => junk(app),
        Tab::Drives => drives(app),
        Tab::Space => crate::space::page(app),
        _ => lists::view(app),
    };
    tabs(app, v.title.is_empty());
    if app.tab == Tab::Space {
        sync(&app.shown.tabs, crate::space::drives(app));
    }
    if !v.title.is_empty() {
        page.set_title(v.title.into());
    }
    sync(&app.shown.tools, v.tools);
    sync(&app.shown.drives, v.drives);
    page.set_drives_title(v.drives_title.into());
    page.set_number_tail(v.number_tail.into());
    page.set_say(v.say.into());
    page.set_say_more(v.say_more.into());
    sync(&app.shown.acts, v.acts);
    sync(&app.shown.marks, v.marks);
    sync(&app.shown.runs, v.runs);
    sync(&app.shown.tiles, v.tiles);
    page.set_average(v.average);
    page.set_marks_room(!v.blocks.is_empty() || matches!(app.tab, Tab::Privacy | Tab::Boot | Tab::Programs));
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
    page.set_has_leads(v.rows.iter().any(|r| r.leads));
    sync(&app.shown.rows, v.rows);
    page.set_chosen_row(v.chosen.map_or(-1, |n| n as i32));
    page.set_empty(v.empty.into());
    page.set_has_pane(v.pane.is_some());
    let pane = v.pane.unwrap_or_default();
    page.set_pane_pictured(pane.picture.is_some());
    page.set_pane_picture(pane.picture.unwrap_or_default());
    sync(&app.shown.toggles, pane.toggles);
    page.set_pane_title(pane.title.into());
    page.set_pane_text(narrow(&pane.text).into());
    sync(&app.shown.pairs, pane.pairs);
    page.set_pane_note(narrow(&pane.note).into());
    sync(&app.shown.pane_acts, pane.acts);
    sync(&app.shown.twins, pane.twins);
    sync(&app.shown.facts, v.facts);
    page.set_remark(v.remark.into());
}

/// The words of the window itself; they change only with the language.
pub fn frame(words: Words, ui: &Main) {
    ui.set_name_theme(words.t("Чёрное или белое оформление", "Black or white look").into());
    ui.set_name_minimise(words.t("Свернуть", "Minimise").into());
    ui.set_name_maximise(words.t("Развернуть", "Maximise").into());
    ui.set_name_close(words.t("Закрыть", "Close").into());
    let nav = ui.global::<Nav>();
    nav.set_name_find(words.t("Поиск", "Search").into());
    nav.set_name_fold(words.t("Свернуть меню", "Fold the menu").into());
    let finder = ui.global::<Finder>();
    finder.set_hint(words.t("Название раздела или действие", "A page or an action").into());
    finder.set_nothing(words.t("Такого раздела нет. Попробуйте другое слово", "No such page. Try another word").into());
}

/// The pages that share a section of the menu with this one.
fn tabs(app: &App, shown: bool) {
    let w = app.words;
    let family =
        FAMILIES.iter().filter(|_| shown).find(|f| f.iter().any(|(t, _)| *t == app.tab)).copied().unwrap_or_default();
    let count = |tab| match tab {
        Tab::Registry => app.overall.registry,
        Tab::Startup => app.overall.startup,
        _ => None,
    };
    let tabs = family.iter().map(|(tab, text)| crate::Tab {
        id: name_of(*tab).into(),
        text: w.of(text).into(),
        count: count(*tab).filter(|n| *n > 0).map(|n| w.number(n as u64)).unwrap_or_default().into(),
        on: *tab == app.tab,
    });
    sync(&app.shown.tabs, tabs.collect());
}

/// Fills the menu and returns the name of the chosen section.
fn menu(app: &App, ui: &Main) -> String {
    let w = app.words;
    let head = |ru, en| Section { text: w.t(ru, en).into(), ..Section::default() };
    let item = |tab: Tab, icon: &str, ru, en, count: String| Section {
        id: name_of(tab).into(),
        icon: icon.into(),
        text: w.t(ru, en).into(),
        count: count.into(),
        dot: false,
    };
    let size = |bytes: u64| if bytes > 0 { w.size(bytes) } else { String::new() };
    let number = |n: Option<usize>| n.filter(|n| *n > 0).map(|n| w.number(n as u64)).unwrap_or_default();
    let none = String::new;
    let updates = app.market.count(true).unwrap_or_else(|| number(app.market.updates_found()));
    let back = app.watch.as_ref().map_or(0, |g| g.back.count());
    let sections = vec![
        item(Tab::Overview, icons::LAYOUT_GRID, "Обзор", "Overview", none()),
        head("Очистка", "Clean-up"),
        item(Tab::Junk, icons::TRASH_2, "Мусор", "Junk", size(app.junk_bytes())),
        item(Tab::Drives, icons::HARD_DRIVE, "Диски", "Drives", size(app.drive_bytes(false))),
        item(Tab::Space, icons::LAYOUT_PANEL_LEFT, "Место", "Space", none()),
        item(Tab::Registry, icons::FOLDER_X, "Остатки", "Leftovers", number(app.overall.registry)),
        head("Программы", "Programs"),
        item(Tab::Programs, icons::BOX, "Установленные", "Installed", number(app.installed.count())),
        item(Tab::Updates, icons::CIRCLE_ARROW_UP, "Обновления", "Updates", updates),
        item(Tab::Install, icons::DOWNLOAD, "Установка", "Install", app.market.count(false).unwrap_or_default()),
        head("Windows", "Windows"),
        item(Tab::Boot, icons::TIMER, "Запуск Windows", "Windows start", none()),
        item(Tab::Privacy, icons::EYE_OFF, "Слежка и реклама", "Tracking and ads", none()),
        Section { dot: back > 0, ..item(Tab::Guard, icons::RADAR, "Страж", "Guard", number(Some(back))) },
        item(Tab::Speed, icons::SLIDERS_HORIZONTAL, "Система", "System", none()),
    ];
    let mut below = Vec::new();
    if app.own.new_version().is_some() {
        below.push(Section {
            id: "new-version".into(),
            icon: icons::CIRCLE_ARROW_UP.into(),
            text: w.t("Новая версия", "New version").into(),
            count: String::new().into(),
            dot: true,
        });
    }
    below.extend([
        item(Tab::Quarantine, icons::ARCHIVE, "Карантин", "Quarantine", none()),
        item(Tab::Settings, icons::SETTINGS, "Настройки", "Settings", none()),
    ]);
    let current = name_of(first_of(app.tab));
    let name = sections.iter().chain(&below).find(|s| s.id == current).map(|s| s.text.to_string()).unwrap_or_default();
    sync(&app.shown.sections, sections);
    sync(&app.shown.below, below);
    ui.global::<Nav>().set_current(current.into());
    name
}

/// Every page and what people may call it, for the search.
const PLACES: [(Tab, &str, Text, &str); 21] = [
    (
        Tab::Overview,
        icons::LAYOUT_GRID,
        Text::new("Обзор", "Overview"),
        "главная место анализ проверить home space scan check",
    ),
    (
        Tab::Junk,
        icons::TRASH_2,
        Text::new("Мусор", "Junk"),
        "очистить кэш временные браузер корзина куки clean cache temp browser cookies bin",
    ),
    (
        Tab::Drives,
        icons::HARD_DRIVE,
        Text::new("Диски", "Drives"),
        "место старые файлы выбрать диск windows.old disk space old files choose drive",
    ),
    (
        Tab::Space,
        icons::LAYOUT_PANEL_LEFT,
        Text::new("Место на диске", "Disk space"),
        "папки большие файлы размер карта что занимает folders large files size map what takes room",
    ),
    (Tab::Registry, icons::DATABASE, Text::new("Реестр", "Registry"), "остатки ошибки записи leftovers entries errors"),
    (
        Tab::Gone,
        icons::FOLDER_X,
        Text::new("Остатки удалённых программ", "Traces of removed programs"),
        "папки следы leftovers folders",
    ),
    (
        Tab::Programs,
        icons::BOX,
        Text::new("Установленные программы", "Installed programs"),
        "удалить удаление деинсталляция игры uninstall remove games",
    ),
    (
        Tab::Builtin,
        icons::BLOCKS,
        Text::new("Встроенные в Windows", "Built into Windows"),
        "xbox удалить приложения стандартные apps bloatware remove",
    ),
    (
        Tab::Updates,
        icons::CIRCLE_ARROW_UP,
        Text::new("Обновления программ", "Program updates"),
        "обновить версии winget update upgrade versions",
    ),
    (
        Tab::Install,
        icons::DOWNLOAD,
        Text::new("Установка программ", "Install programs"),
        "скачать поставить каталог winget download catalogue",
    ),
    (
        Tab::Boot,
        icons::TIMER,
        Text::new("Скорость запуска Windows", "How fast Windows starts"),
        "загрузка долго включается ускорить boot slow",
    ),
    (
        Tab::Startup,
        icons::POWER,
        Text::new("Автозагрузка", "Startup programs"),
        "запуск вместе с windows отключить autostart disable",
    ),
    (
        Tab::Privacy,
        icons::EYE_OFF,
        Text::new("Слежка и реклама", "Tracking and ads"),
        "телеметрия приватность privacy telemetry copilot",
    ),
    (Tab::Guard, icons::RADAR, Text::new("Страж", "Guard"), "защита вернула изменения watch changes"),
    (
        Tab::Speed,
        icons::SLIDERS_HORIZONTAL,
        Text::new("Скорость", "Speed"),
        "питание анимация производительность ускорить power animation performance faster",
    ),
    (
        Tab::Services,
        icons::COG,
        Text::new("Службы Windows", "Windows services"),
        "отключить xbox геймпад disable controller",
    ),
    (
        Tab::System,
        icons::CPU,
        Text::new("О компьютере", "About this PC"),
        "система железо память system memory процессор видеокарта сведения hardware processor graphics",
    ),
    (Tab::History, icons::HISTORY, Text::new("История", "History"), "журнал что сделано log undo"),
    (
        Tab::Quarantine,
        icons::ARCHIVE,
        Text::new("Карантин", "Quarantine"),
        "вернуть восстановить файлы restore return files",
    ),
    (
        Tab::Backups,
        icons::ARCHIVE_RESTORE,
        Text::new("Копии реестра", "Registry backups"),
        "вернуть восстановить restore reg",
    ),
    (
        Tab::Settings,
        icons::SETTINGS,
        Text::new("Настройки", "Settings"),
        "обои версия расписание трей закрыть крестик schedule version about tray close",
    ),
];

/// What fits the letters, the best first: pages, and two actions that people look for among them.
pub fn find(w: Words, text: &str) -> Vec<Section> {
    let text = text.trim().to_lowercase();
    let found = hits(w, &text);
    if found.is_empty() { hits(w, &other_layout(&text)) } else { found }
}

fn hits(w: Words, text: &str) -> Vec<Section> {
    let look = Text::new("Чёрное или белое оформление", "Black or white look");
    let actions = [
        ("theme", icons::SUN_MOON, look, "тема стиль светлая тёмная theme dark light"),
        ("language", icons::LANGUAGES, Text::same("English / Русский"), "язык language английский русский"),
    ];
    let places = PLACES.iter().map(|(tab, icon, name, words)| (name_of(*tab), *icon, *name, *words));
    let mut hits: Vec<(usize, Section)> = places
        .chain(actions)
        .filter_map(|(id, icon, name, words)| {
            let begins = |words: &str| words.to_lowercase().split(' ').any(|word| word.starts_with(text));
            let (shown, low) = (w.of(&name), w.of(&name).to_lowercase());
            let rank = if low.starts_with(text) {
                0
            } else if low.contains(text) {
                1
            } else if begins(words) || begins(name.ru) || begins(name.en) {
                2
            } else {
                return None;
            };
            Some((rank, Section { id: id.into(), icon: icon.into(), text: shown.into(), ..Section::default() }))
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).take(8).collect()
}

/// The same keys with the other layout of the keyboard: `ghjuhfvvs` is `программы`, `вшыл` is `disk`.
fn other_layout(text: &str) -> String {
    const LATIN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    const RUSSIAN: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
    let other = |c: char| {
        let find = |from: &str, to: &str| from.chars().position(|x| x == c).and_then(|n| to.chars().nth(n));
        find(LATIN, RUSSIAN).or_else(|| find(RUSSIAN, LATIN)).unwrap_or(c)
    };
    text.chars().map(other).collect()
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

/// The kind of cell for a share: the chosen row is the brightest one, what is not ticked is only found.
pub fn tone(ticked: bool, chosen: bool) -> i32 {
    match (ticked, chosen) {
        (true, true) => 1,
        (true, false) => 8,
        (false, chosen) => 5 + i32::from(chosen),
    }
}

pub fn act(id: &str, label: String, main: bool) -> Act {
    Act { id: id.into(), text: label.into(), main, ..Act::default() }
}

/// A button without a frame, for what is less important than the one next to it.
pub fn quiet(id: &str, label: String, icon: &str) -> Act {
    Act { id: id.into(), text: label.into(), icon: icon.into(), quiet: true, ..Act::default() }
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
            if let Some(why) = stayed(w, &done.moved) {
                v.remark = why;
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

fn junk(app: &App) -> View {
    let w = app.words;
    let ticked = app.junk_bytes();
    let mut shares: Vec<Share> = Vec::new();
    for on in [true, false] {
        for (n, look) in app.junk.iter().enumerate().filter(|(n, _)| app.ticks[*n] == on) {
            shares.push((look.as_ref().map_or(0, |l| l.bytes), tone(on, n == app.chosen)));
        }
    }
    after(app, &mut shares);
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let (cells, _, _) = field(&shares, columns, 2);
    let free = !matches!(app.busy, Some(Busy::Cleaning { .. }));
    let count = app.ticks.iter().filter(|t| **t).count();
    let mut v = View {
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
            acts: if free && app.junk[app.chosen].as_ref().is_some_and(|l| l.files > 0) {
                vec![look_inside(app, c.for_good)]
            } else {
                Vec::new()
            },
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
    let none = !app.drives.is_empty() && app.drives.iter().all(|d| !d.on);
    let at = app.drive_rows();
    let pile =
        |d: usize, n: usize| app.drives[d].junk.as_ref().map(|j| j.pile(ROWS[n].kind)).cloned().unwrap_or_default();
    let mut shares: Vec<Share> = Vec::new();
    for on in [true, false] {
        for (row, (d, n)) in at.iter().enumerate().filter(|(_, (d, n))| app.drives[*d].ticks[*n] == on) {
            shares.push((pile(*d, *n).bytes, tone(on, row == app.chosen)));
        }
    }
    after(app, &mut shares);
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let (cells, _, _) = field(&shares, columns, 2);
    let free = !matches!(app.busy, Some(Busy::Cleaning { .. }));
    let mut v = View {
        tools: vec![
            tool("look", icons::REFRESH_CW, w.t("Проверить снова", "Check again"), app.busy.is_none() && !none),
            select_all(app, free && !at.is_empty()),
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
        drives: app
            .drives
            .iter()
            .map(|d| DriveBox {
                id: d.volume.letter.to_string().into(),
                name: d.volume.label.as_str().into(),
                on: d.on,
            })
            .collect(),
        drives_title: w.t("Искать на", "Look at"),
        empty: if none {
            w.t(
                "Отметьте выше диск, на котором искать забытые файлы",
                "Tick a drive above to look for forgotten files on it",
            )
        } else if is_looking(app) {
            String::new()
        } else {
            w.t("Забытых файлов нет", "No forgotten files")
        },
        remark: w.t("Файлы 30 дней лежат в карантине", "Files stay in quarantine for 30 days"),
        ..View::default()
    };
    v.facts = free_space(app);
    let ticked = app.drive_bytes(false);
    let what = if none {
        w.t("диски не выбраны", "no drives chosen")
    } else if at.is_empty() && !is_looking(app) {
        w.t("мусора нет", "no junk")
    } else {
        w.t("выбрано", "selected")
    };
    let letters: Vec<String> = app.drives.iter().filter(|d| d.on).map(|d| format!("{}:", d.volume.letter)).collect();
    let more = if none {
        String::new()
    } else {
        w.t("забытые файлы на ", "forgotten files on ") + &w.list(&letters)
    };
    hero(app, &mut v, ticked, what, more);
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
            acts: if free { vec![look_inside(app, ROWS[*n].kind == Kind::Bin)] } else { Vec::new() },
            ..Default::default()
        });
    }
    v
}

/// The way to the files themselves; those in the Recycle Bin are shown by Windows.
fn look_inside(app: &App, bin: bool) -> Act {
    let w = app.words;
    if bin {
        act("open-bin", w.t("Открыть корзину", "Open the Recycle Bin"), false)
    } else {
        act("peek", w.t("Показать файлы", "Show the files"), false)
    }
}

// ---- small things ----

/// What a cleaning had to leave where it was, and why.
pub fn stayed(w: Words, moved: &Moved) -> Option<String> {
    if moved.no_room > 0 {
        let files = w.count(
            moved.no_room,
            ["файл не поместился", "файла не поместились", "файлов не поместились"],
            ["file", "files"],
        );
        return Some(
            files
                + &w.t(
                    " в карантин: на диске с Windows мало места",
                    " did not fit into quarantine: the drive with Windows is nearly full",
                ),
        );
    }
    let files = || w.count(moved.skipped, ["файл занят", "файла заняты", "файлов заняты"], ["file is", "files are"]);
    let one = moved.skipped == 1;
    let rest = || {
        if one {
            w.t(" другой программой и остался", " in use by another program and stayed")
        } else {
            w.t(" другими программами и остались", " in use by other programs and stayed")
        }
    };
    (moved.skipped > 0).then(|| files() + &rest())
}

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
            // About as wide as the words, and never closer than in even columns
            at += (mark.text.chars().count() as f32 * 8.5 + mark.note.chars().count() as f32 * 7.4 + 46.0).max(130.0);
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
    fn pages_are_found_in_both_languages_and_layouts() {
        let first = |lang, text: &str| find(Words(lang), text).first().map(|s| s.id.to_string());
        for (lang, text, page) in [
            (Lang::Ru, "исто", "history"),
            (Lang::Ru, "History", "history"),
            (Lang::En, "карантин", "quarantine"),
            (Lang::Ru, "fdnjpfuh", "startup"),
            (Lang::Ru, "геймпад", "services"),
            (Lang::En, "вкшмуы", "drives"),
        ] {
            assert_eq!(first(lang, text).as_deref(), Some(page), "{text}");
        }
        assert_eq!(first(Lang::Ru, "нет такого"), None);
    }

    #[test]
    fn dates() {
        assert_eq!(day(Words(Lang::Ru), "2026-12-03T14:05:09").unwrap(), "3\u{a0}декабря");
        assert!(day(Words(Lang::En), "yesterday").is_none());
    }
}
