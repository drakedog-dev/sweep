//! What takes the room: a drive as a map of its folders, the largest first. One goes into a folder and out again, and reads
//! what the well-known ones are for. Nothing can be deleted from here.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sweep_core::Job;
use sweep_core::space::{self, Node, Space, Whose};

use crate::installed::short_path;
use crate::lists::{noted, row};
use crate::pages::{DIM, PLAIN, Pane, View, WARN, act, cell, column, pair, tool};
use crate::state::{App, Drive, Tab, later, list};
use crate::words::{Lang, Words};
use crate::{Inner, Row, Tile, icons};

/// So many tiles at most: smaller ones could be neither read nor pressed.
const TILES: usize = 40;

/// The page and what is known about the drives.
pub struct Places {
    drive: Option<char>,
    found: BTreeMap<char, Arc<Space>>,
    /// The folder that is open: which one on every step down.
    way: Vec<usize>,
    /// The largest files of the drive instead of its folders.
    files: bool,
    /// Height of the map in logical pixels.
    pub height: f32,
    look: Option<Look>,
}

impl Default for Places {
    fn default() -> Self {
        Self { drive: None, found: BTreeMap::new(), way: Vec::new(), files: false, height: HEIGHTS[1], look: None }
    }
}

/// Height of the map in a low window and in any other, as in `ui/page.slint`.
pub const HEIGHTS: [f32; 2] = [146.0, 214.0];

/// A look that goes on.
struct Look {
    job: Arc<Job>,
    bytes: u64,
    files: u64,
    shown: Instant,
}

/// What stands in a row and on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thing {
    /// A folder or a file of the open folder.
    Inside(usize),
    /// What is too small to be listed.
    Rest(u64, u64),
    /// What the drive holds and nobody may look at.
    Hidden(u64),
    /// One of the largest files.
    Large(usize),
}

impl Places {
    fn space(&self) -> Option<&Arc<Space>> {
        self.found.get(&self.drive?)
    }

    fn open(&self) -> Option<&Node> {
        self.space()?.at(&self.way)
    }

    /// Files have gone or come back: the next visit looks anew.
    pub fn forget(&mut self) {
        self.found.clear();
        self.way.clear();
    }

    /// The window closes, or another drive is wanted.
    pub fn stop(&mut self) {
        if let Some(look) = self.look.take() {
            look.job.cancel();
        }
    }

    /// Everything in the open folder, the largest first.
    fn things(&self, used: u64) -> Vec<Thing> {
        let (Some(space), Some(open)) = (self.space(), self.open()) else { return Vec::new() };
        if self.files {
            return (0..space.largest.len()).map(Thing::Large).collect();
        }
        let mut out: Vec<Thing> = (0..open.inside.len()).map(Thing::Inside).collect();
        if open.rest.0 > 0 {
            out.push(Thing::Rest(open.rest.0, open.rest.1));
        }
        // Windows lets not even administrators into its restore points
        let hidden = used.saturating_sub(space.root.bytes);
        if self.way.is_empty() && hidden > 1 << 30 {
            out.push(Thing::Hidden(hidden));
        }
        out.sort_by_key(|t| std::cmp::Reverse(self.bytes(*t)));
        out
    }

    fn node(&self, thing: Thing) -> Option<&Node> {
        let Thing::Inside(n) = thing else { return None };
        self.open()?.inside.get(n)
    }

    fn bytes(&self, thing: Thing) -> u64 {
        match thing {
            Thing::Inside(_) => self.node(thing).map_or(0, |n| n.bytes),
            Thing::Rest(bytes, _) | Thing::Hidden(bytes) => bytes,
            Thing::Large(n) => self.space().and_then(|s| s.largest.get(n)).map_or(0, |(_, bytes)| *bytes),
        }
    }

    fn path(&self, thing: Thing) -> Option<String> {
        let space = self.space()?;
        match thing {
            Thing::Inside(n) => Some(space.path(&[self.way.as_slice(), &[n]].concat())),
            Thing::Large(n) => space.largest.get(n).map(|(path, _)| path.clone()),
            Thing::Rest(..) | Thing::Hidden(_) => None,
        }
        .map(|path| path.to_string_lossy().into_owned())
    }
}

/// The folder and the name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once(['\\', '/']).unwrap_or(("", path))
}

impl App {
    fn space_drive(&self) -> Option<&Drive> {
        self.drives.iter().find(|d| Some(d.volume.letter) == self.places.drive)
    }

    fn space_used(&self) -> u64 {
        self.space_drive().map_or(0, |d| d.volume.total.saturating_sub(d.volume.free))
    }

    fn space_things(&self) -> Vec<Thing> {
        self.places.things(self.space_used())
    }

    /// The page is opened: the first drive is looked through, unless it is known already.
    pub fn space_begin(&mut self) {
        if self.drives.is_empty() {
            // The first look has not come to the drives yet
            let pc = self.pc.clone();
            std::thread::spawn(move || {
                let volumes = pc.volumes();
                later(move |a| {
                    if a.drives.is_empty() {
                        a.take_volumes(volumes);
                    }
                    if !a.drives.is_empty() && a.tab == Tab::Space {
                        a.space_begin();
                    }
                });
            });
            return;
        }
        if self.space_drive().is_none() {
            self.places.drive = self.drives.first().map(|d| d.volume.letter);
        }
        if self.places.space().is_none() && self.places.look.is_none() {
            self.space_look();
        }
    }

    pub fn space_choose(&mut self, letter: char) {
        if self.places.drive == Some(letter) {
            return self.space_out_to(0);
        }
        self.places.stop();
        (self.places.drive, self.places.files, self.chosen) = (Some(letter), false, 0);
        self.places.way.clear();
        self.space_begin();
        self.show();
    }

    /// Look through the drive, or look again.
    pub fn space_look(&mut self) {
        self.places.stop();
        let Some(letter) = self.places.drive else { return };
        self.places.found.remove(&letter);
        (self.places.files, self.chosen) = (false, 0);
        self.places.way.clear();
        let job = Arc::new(Job::new(|_, bytes, files| {
            later(move |a| a.space_seen(bytes, files));
        }));
        self.places.look = Some(Look { job: Arc::clone(&job), bytes: 0, files: 0, shown: Instant::now() });
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let found = pc.space(letter, &job);
            let volumes = pc.volumes();
            later(move |a| {
                if job.cancelled() {
                    return;
                }
                a.places.look = None;
                for v in volumes {
                    if let Some(d) = a.drives.iter_mut().find(|d| d.volume.letter == v.letter) {
                        d.volume = v;
                    }
                }
                a.places.found.extend(found.map(|f| (letter, Arc::new(f))));
                if a.tab == Tab::Space {
                    a.show();
                }
            });
        });
        self.show();
    }

    fn space_seen(&mut self, bytes: u64, files: u64) {
        let Some(look) = &mut self.places.look else { return };
        (look.bytes, look.files) = (bytes, files);
        if self.tab == Tab::Space && look.shown.elapsed() > Duration::from_millis(150) {
            look.shown = Instant::now();
            self.show();
        }
    }

    /// For screenshots: everything is known, and this folder is open.
    pub fn space_now(&mut self, letter: char, way: &[usize], files: bool) {
        self.places.drive = Some(letter);
        if let Some(found) = self.pc.space(letter, &Job::silent()) {
            self.places.found.insert(letter, Arc::new(found));
        }
        (self.places.way, self.places.files, self.places.look) = (way.to_vec(), files, None);
        self.show();
    }

    /// For screenshots: in the middle of a look.
    pub fn space_half(&mut self) {
        self.places.found.clear();
        self.places.drive = Some('C');
        let bytes = self.space_used() / 5 * 3;
        self.places.look = Some(Look { job: Arc::default(), bytes, files: 412_880, shown: Instant::now() });
        self.show();
    }

    /// Into the folder of this row, or nothing for a file.
    pub fn space_into(&mut self, row: usize) {
        let Some(thing) = self.space_things().get(row).copied() else { return };
        self.chosen = row;
        if let (Thing::Inside(n), Some(node)) = (thing, self.places.node(thing))
            && node.is_folder
            && node.bytes > 0
        {
            self.places.way.push(n);
            self.chosen = 0;
        }
        self.show();
    }

    /// One folder up, where the one that was open is the chosen row.
    pub fn space_out(&mut self) {
        if self.places.files {
            (self.places.files, self.chosen) = (false, 0);
            return self.show();
        }
        if let Some(from) = self.places.way.pop() {
            self.chosen = self.space_things().iter().position(|t| *t == Thing::Inside(from)).unwrap_or(0);
            self.show();
        }
    }

    fn space_out_to(&mut self, depth: usize) {
        self.places.way.truncate(depth);
        (self.places.files, self.chosen) = (false, 0);
        self.show();
    }

    pub fn space_act(&mut self, id: &str) -> bool {
        match id {
            "space-out" => self.space_out(),
            "space-into" => self.space_into(self.chosen),
            "space-look" => self.space_look(),
            "space-stop" => {
                self.places.stop();
                self.show();
            }
            "space-files" => {
                (self.places.files, self.chosen) = (!self.places.files, 0);
                self.show();
            }
            "space-show" => {
                let things = self.space_things();
                let path = things.get(self.chosen).and_then(|t| self.places.path(*t));
                if let Some(path) = path {
                    self.pc.reveal(&path);
                }
            }
            "to-junk" => self.go("junk"),
            "to-drives" => self.go("drives"),
            "to-programs" => self.go("programs"),
            _ => return false,
        }
        true
    }
}

// ---- the map ----

/// Rectangles whose areas stand in the same relation as the weights, as close to squares as they can be. The weights go
/// from the largest to the smallest. Everything is in the units of the field.
fn squares(weights: &[f64], [mut x, mut y, mut w, mut h]: [f64; 4]) -> Vec<[f64; 4]> {
    let sum: f64 = weights.iter().sum();
    let mut out = Vec::with_capacity(weights.len());
    if sum <= 0.0 || w <= 0.0 || h <= 0.0 {
        return vec![[x, y, 0.0, 0.0]; weights.len()];
    }
    let scale = w * h / sum;
    let areas: Vec<f64> = weights.iter().map(|a| a * scale).collect();
    let mut from = 0;
    while from < areas.len() {
        let side = w.min(h).max(1e-9);
        // The longest side of the worst one in a row of these, compared with its other side
        let worst = |row: &[f64]| {
            let all: f64 = row.iter().sum();
            let (most, least) = (row[0], row[row.len() - 1]);
            (side * side * most / (all * all)).max(all * all / (side * side * least.max(1e-9)))
        };
        let mut to = from + 1;
        while to < areas.len() && worst(&areas[from..=to]) <= worst(&areas[from..to]) {
            to += 1;
        }
        let thick = areas[from..to].iter().sum::<f64>() / side;
        if thick <= 0.0 {
            out.resize(areas.len(), [x, y, 0.0, 0.0]); // only empty ones are left
            break;
        }
        let mut along = 0.0;
        for area in &areas[from..to] {
            let long = area / thick;
            out.push(if w >= h { [x, y + along, thick, long] } else { [x + along, y, long, thick] });
            along += long;
        }
        if w >= h {
            (x, w) = (x + thick, w - thick)
        } else {
            (y, h) = (y + thick, h - thick)
        }
        from = to;
    }
    out
}

/// The shade of a tile: the largest ones are the brightest, as on the map of the overview.
fn shade(place: usize, thing: Thing) -> i32 {
    match (thing, place) {
        (Thing::Rest(..) | Thing::Hidden(_), _) => 5,
        (_, 0) => 0,
        (_, 1) => 1,
        (_, 2 | 3) => 2,
        (_, 4..=8) => 3,
        _ => 4,
    }
}

fn tiles(app: &App, things: &[Thing]) -> Vec<Tile> {
    let (w, h) = (f64::from(app.field), f64::from(app.places.height.max(60.0)));
    let weights: Vec<f64> = things.iter().take(TILES).map(|t| app.places.bytes(*t) as f64).collect();
    let places = squares(&weights, [0.0, 0.0, w, h]);
    let share =
        |[x, y, tw, th]: [f64; 4], [w, h]: [f64; 2]| [(x / w) as f32, (y / h) as f32, (tw / w) as f32, (th / h) as f32];
    let one = |(n, (thing, at)): (usize, (&Thing, [f64; 4]))| {
        let node = app.places.node(*thing);
        let [x, y, tile_w, tile_h] = share(at, [w, h]);
        // A large folder shows what is in it
        let room = [at[2] - 15.0, at[3] - 52.0];
        let inner = node.filter(|_| room[0] > 90.0 && room[1] > 34.0).map_or_else(Vec::new, |mut node| {
            // One folder that takes nearly all of it says nothing: what is in that one does
            while let Some(only) = node.inside.first().filter(|n| n.is_folder && n.bytes / 19 * 20 > node.bytes) {
                node = only;
            }
            let of: Vec<f64> = node.inside.iter().take(24).map(|n| n.bytes as f64).collect();
            let all = squares(&of, [7.0, 44.0, room[0], room[1]]);
            let fits = all.into_iter().filter(|p| p[2] > 5.0 && p[3] > 5.0);
            fits.map(|p| share(p, [at[2], at[3]])).map(|[x, y, w, h]| Inner { x, y, w, h }).collect()
        });
        Tile {
            x,
            y,
            w: tile_w,
            h: tile_h,
            name: name(app.words, app, *thing).into(),
            size: app.words.size(app.places.bytes(*thing)).into(),
            tone: shade(n, *thing),
            opens: node.is_some_and(|n| n.is_folder && n.bytes > 0),
            inner: list(inner),
        }
    };
    things.iter().zip(places).enumerate().map(one).collect()
}

// ---- the page ----

fn name(w: Words, app: &App, thing: Thing) -> String {
    match thing {
        Thing::Inside(_) => app.places.node(thing).map(|n| n.name.clone()).unwrap_or_default(),
        Thing::Large(_) => split(&app.places.path(thing).unwrap_or_default()).1.to_string(),
        Thing::Rest(_, files) => w.t("Мелочи: ", "Small things: ") + &files_of(w, files),
        Thing::Hidden(_) => w.t("Не видно программам", "Hidden from programs"),
    }
}

fn files_of(w: Words, n: u64) -> String {
    w.count(n as usize, ["файл", "файла", "файлов"], ["file", "files"])
}

fn share(w: Words, bytes: u64, of: u64) -> String {
    let share = bytes as f64 * 100.0 / of.max(1) as f64;
    if share < 0.1 { w.t("меньше 0,1 %", "under 0.1 %") } else { format!("{} %", w.decimal(share, 1)) }
}

/// The name of a drive, as much of it as fits next to the others.
fn short(label: &str) -> String {
    if label.chars().count() > 16 { label.chars().take(15).chain(['…']).collect() } else { label.into() }
}

/// Drives to choose from, in place of pages that belong together.
pub fn drives(app: &App) -> Vec<crate::Tab> {
    if app.drives.len() < 2 {
        return Vec::new();
    }
    let many = app.drives.len() > 4;
    let one = |d: &Drive| crate::Tab {
        id: format!("space-{}", d.volume.letter).into(),
        text: format!("{}:", d.volume.letter).into(),
        count: if many { String::new() } else { short(&d.volume.label) }.into(),
        on: Some(d.volume.letter) == app.places.drive,
    };
    app.drives.iter().map(one).collect()
}

pub fn page(app: &App) -> View {
    let w = app.words;
    let places = &app.places;
    let letter = places.drive.unwrap_or('C');
    let (free, total) = app.space_drive().map_or((0, 0), |d| (d.volume.free, d.volume.total));
    let used = app.space_used();
    let calm = w.t(
        "Двойной щелчок открывает папку. Здесь ничего не удаляется, страница только показывает",
        "Press a folder twice to open it. Nothing is deleted here, this page only shows",
    );
    // The place of the map, while it is not there: full as far as the look has come
    let waiting = |share: f64| -> Vec<i32> {
        let lines = (places.height / (app.field / 40.0)).round().clamp(2.0, 14.0) as usize;
        (0..40 * lines).map(|i| i32::from((i % 40) as f64 / 40.0 < share)).collect()
    };
    let again = |on| tool("space-look", icons::REFRESH_CW, w.t("Обновить", "Refresh"), on);
    let mut v = View { columns_of_cells: 40, chosen: Some(app.chosen), remark: calm, ..View::default() };
    if let Some(look) = &places.look {
        let seen = (look.bytes as f64 / used.max(1) as f64).min(1.0);
        v.tools = vec![again(false)];
        v.number = w.size(look.bytes);
        v.say = match w.0 {
            Lang::Ru => format!("Смотрю, что занимает диск {letter}:"),
            Lang::En => format!("Looking at what fills drive {letter}:"),
        };
        v.say_more = files_of(w, look.files);
        v.acts = vec![act("space-stop", w.t("Остановить", "Stop"), false)];
        v.cells = waiting(seen);
        v.remark.clear();
        v.empty = w.t(
            "Обычно хватает нескольких секунд, большому жёсткому диску нужна минута. Можно уйти на другую страницу, работа продолжится.",
            "It usually takes a few seconds, a large hard disk needs a minute. You may go to another page meanwhile, the work goes on.",
        );
        return v;
    }
    let (Some(space), Some(open)) = (places.space(), places.open()) else {
        v.tools = vec![again(true)];
        v.number = w.size(used);
        v.say = taken(w, letter);
        v.say_more = free_of(w, free, total);
        v.acts = vec![act("space-look", w.t("Посмотреть", "Look"), true)];
        v.cells = waiting(0.0);
        v.empty = w.t(
            "Покажу, какие папки и файлы занимают больше всего места.",
            "See which folders and files take the most room.",
        );
        return v;
    };
    let things = app.space_things();
    let (top, large) = (places.way.is_empty(), places.files);
    if !top || large {
        v.tools.push(tool("space-out", icons::CHEVRON_LEFT, w.t("Назад", "Back"), true));
    }
    v.tools.push(again(true));
    if !large {
        v.tools.push(tool("space-files", icons::LIST_CHECKS, w.t("Самые большие файлы", "Largest files"), true));
    }
    let here = space.path(&places.way).to_string_lossy().into_owned();
    if large {
        v.number = w.size(space.largest.iter().map(|(_, bytes)| bytes).sum());
        v.say = w.t("Самые большие файлы", "The largest files");
        v.say_more = match w.0 {
            Lang::Ru => format!("диск {letter}:, показаны {}", files_of(w, things.len() as u64)),
            Lang::En => format!("drive {letter}:, {} shown", files_of(w, things.len() as u64)),
        };
    } else if top {
        v.number = w.size(used.max(open.bytes));
        v.say = taken(w, letter);
        v.say_more = free_of(w, free, total);
    } else {
        v.number = w.size(open.bytes);
        v.say.clone_from(&open.name);
        v.say_more = format!("{here}, {}", files_of(w, open.files));
    }
    v.tiles = tiles(app, &things);
    v.columns = vec![
        column(&if large { w.t("Файл", "File") } else { w.t("Папка или файл", "Folder or file") }, 0.0, false),
        column(&if large { w.t("Где", "Where") } else { w.t("Что это", "What it is") }, 210.0, false),
        column(&w.t("Размер", "Size"), 84.0, true),
    ];
    v.empty = w.t("Здесь пусто", "Nothing is here");
    v.rows = things.iter().map(|t| line(app, *t)).collect();
    v.pane = things.get(app.chosen).map(|t| pane(app, *t, used.max(space.root.bytes)));
    noted(app, v)
}

fn taken(w: Words, letter: char) -> String {
    match w.0 {
        Lang::Ru => format!("занято на диске {letter}:"),
        Lang::En => format!("used on drive {letter}:"),
    }
}

fn free_of(w: Words, free: u64, total: u64) -> String {
    match w.0 {
        Lang::Ru => format!("свободно {} из {}", w.size(free), w.size(total)),
        Lang::En => format!("{} of {} free", w.size(free), w.size(total)),
    }
}

/// Two or three words about a folder, for the list.
fn kind(w: Words, whose: Whose) -> String {
    match whose {
        Whose::Windows => w.t("нужно Windows", "Windows needs it"),
        Whose::Junk | Whose::Drives => w.t("можно очистить", "can be cleaned"),
        Whose::Programs => w.t("программы", "programs"),
        Whose::User => w.t("ваше", "yours"),
    }
}

fn line(app: &App, thing: Thing) -> Row {
    let w = app.words;
    let node = app.places.node(thing);
    let path = app.places.path(thing);
    let about = path.as_deref().and_then(|p| space::about(p.as_ref()));
    let what = match (thing, &about) {
        (Thing::Large(_), _) => cell(short_path(split(path.as_deref().unwrap_or_default()).0), DIM),
        (_, Some(about)) if about.whose == Whose::Windows => cell(kind(w, about.whose), WARN),
        (_, Some(about)) => cell(kind(w, about.whose), DIM),
        (Thing::Inside(_), None) if node.is_some_and(|n| n.is_folder) => {
            cell(files_of(w, node.map_or(0, |n| n.files)), DIM)
        }
        _ => cell(String::new(), DIM),
    };
    let folder = node.is_some_and(|n| n.is_folder);
    Row {
        icon: if folder {
            icons::FOLDER
        } else if matches!(thing, Thing::Rest(..) | Thing::Hidden(_)) {
            icons::BLOCKS
        } else {
            icons::FILE
        }
        .into(),
        leads: folder && node.is_some_and(|n| n.bytes > 0),
        cells: list(vec![what, cell(w.size(app.places.bytes(thing)), PLAIN)]),
        ..row(name(w, app, thing), -1)
    }
}

fn pane(app: &App, thing: Thing, used: u64) -> Pane {
    let w = app.words;
    let (node, path, bytes) = (app.places.node(thing), app.places.path(thing), app.places.bytes(thing));
    let mut pane = Pane {
        title: name(w, app, thing),
        // In a folder the path stands above the map
        text: path.clone().filter(|_| app.places.files).unwrap_or_default(),
        pairs: vec![
            pair(w.t("Размер", "Size"), w.size(bytes)),
            pair(w.t("От занятого", "Of all used"), share(w, bytes, used)),
        ],
        ..Pane::default()
    };
    match thing {
        Thing::Rest(..) => {
            pane.note = w.t(
                "Всё, что меньше одного мегабайта. По отдельности такие файлы места почти не занимают.",
                "Everything smaller than one megabyte. One by one these hardly take any room.",
            );
            return pane;
        }
        Thing::Hidden(_) => {
            pane.note = w.t(
                "Это место занято, но заглянуть туда Windows не даёт никому: там точки восстановления и служебные записи самого диска.",
                "This room is taken, but Windows lets nobody look there: it holds restore points and the records of the drive itself.",
            );
            return pane;
        }
        _ => {}
    }
    let folder = node.filter(|n| n.is_folder);
    if let Some(node) = folder {
        pane.pairs.push(pair(w.t("Файлов", "Files"), w.number(node.files)));
        if node.bytes > 0 {
            pane.twins.push(act("space-into", w.t("Открыть", "Open"), false));
        }
    }
    // Explorer does not show the records of the drive itself
    let inside = path.as_deref().and_then(|p| p.get(3..)).unwrap_or_default().to_lowercase();
    if !["$mft", "$logfile", "$extend"].iter().any(|r| inside.starts_with(r)) {
        pane.twins.push(act("space-show", w.t("В Проводнике", "In Explorer"), false));
    }
    if let Some(about) = path.as_deref().and_then(|p| space::about(p.as_ref())) {
        pane.note = w.of(&about.text).into();
        let (id, ru, en) = match about.whose {
            Whose::Junk => ("to-junk", "Раздел «Мусор»", "The Junk page"),
            Whose::Drives => ("to-drives", "Раздел «Диски»", "The Drives page"),
            Whose::Programs if path.as_deref().is_some_and(|p| p.to_lowercase().contains("appdata")) => return pane,
            Whose::Programs => ("to-programs", "Раздел «Установленные»", "The Installed page"),
            Whose::Windows | Whose::User => return pane,
        };
        pane.acts.push(act(id, w.t(ru, en), false));
    }
    pane
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_is_full_and_nothing_overlaps() {
        let weights = [60.0, 24.0, 12.0, 6.0, 3.0, 3.0, 1.0, 0.5, 0.0];
        let (w, h) = (900.0, 236.0);
        let at = squares(&weights, [0.0, 0.0, w, h]);
        assert_eq!(at.len(), weights.len());
        let sum: f64 = weights.iter().sum();
        for (place, weight) in at.iter().zip(weights) {
            let [x, y, pw, ph] = *place;
            assert!((pw * ph - weight / sum * w * h).abs() < 0.01, "the area is the size: {place:?}");
            assert!(x >= -1e-6 && y >= -1e-6 && x + pw <= w + 1e-6 && y + ph <= h + 1e-6, "{place:?}");
        }
        for (n, a) in at.iter().enumerate() {
            for b in &at[n + 1..] {
                let over = |p: f64, q: f64, r: f64, s: f64| (p + q).min(r + s) - p.max(r) > 1e-6;
                assert!(!(over(a[0], a[2], b[0], b[2]) && over(a[1], a[3], b[1], b[3])), "{a:?} {b:?}");
            }
        }
        // The large ones are no thin strips
        assert!(at[..4].iter().all(|[_, _, w, h]| (w / h).max(h / w) < 3.5), "{at:?}");
        assert!(squares(&[], [0.0, 0.0, w, h]).is_empty());
        assert_eq!(squares(&[0.0], [0.0, 0.0, w, h]), [[0.0; 4]]);
    }
}
