//! The files behind a row: what a cleaning would take, what lies in quarantine, and what is never touched. A page on top of
//! the page it was opened from.

use std::collections::BTreeSet;

use sweep_core::drives;
use sweep_core::junk::CATEGORIES;
use sweep_core::keep::Keep;

use crate::lists::{noted, row};
use crate::pages::{DIM, PLAIN, Pane, Search, View, act, cell, column, field, pair, tone, tool};
use crate::state::{App, Busy, Tab, later, list};
use crate::{Row, icons};

/// So many rows are shown at once; the search looks through all of them.
const MOST: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    Junk(usize),
    Drive(char, usize),
    /// A cleaning in quarantine.
    Session(String),
    /// The list in the settings.
    Kept,
}

/// A file or a folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Where it is, or where it was before it came to quarantine.
    pub path: String,
    /// Where it lies in quarantine.
    pub copy: String,
    pub bytes: u64,
}

pub struct Peek {
    of: Of,
    title: String,
    /// The row it was opened from.
    from: usize,
    items: Option<Vec<Item>>,
    ticks: BTreeSet<usize>,
    pub search: String,
}

impl Peek {
    /// What the page lists: numbers of the items that the search finds.
    fn shown(&self) -> Vec<usize> {
        let wanted = self.search.trim().to_lowercase();
        let items = self.items.as_deref().unwrap_or_default();
        let fits = |n: &usize| wanted.is_empty() || items[*n].path.to_lowercase().contains(&wanted);
        (0..items.len()).filter(fits).collect()
    }

    fn at(&self, row: usize) -> Option<&Item> {
        self.items.as_ref()?.get(*self.shown().get(row)?)
    }
}

/// The name of a file and the folder it lies in.
fn parts(path: &str) -> (&str, &str) {
    let path = path.trim_end_matches(['\\', '/']);
    path.rsplit_once(['\\', '/']).map_or((path, ""), |(folder, name)| (name, folder))
}

impl App {
    /// What stands behind the chosen row of this page.
    fn behind(&self) -> Option<(Of, String)> {
        let w = self.words;
        match self.tab {
            Tab::Junk => {
                let c = CATEGORIES.get(self.chosen)?;
                Some((Of::Junk(self.chosen), w.of(&c.name).into()))
            }
            Tab::Drives => {
                let (d, n) = self.drive_rows().get(self.chosen).copied()?;
                let letter = self.drives[d].volume.letter;
                Some((Of::Drive(letter, n), format!("{}, {letter}:", w.of(&drives::ROWS[n].name))))
            }
            Tab::Quarantine => self.lists.session_at(self.chosen).map(|s| {
                let title = w.t("Карантин, ", "Quarantine, ") + &crate::lists::when(self, s.time);
                (Of::Session(s.name.clone()), title)
            }),
            Tab::Settings => Some((Of::Kept, w.t("Никогда не трогать", "Never touch"))),
            _ => None,
        }
    }

    pub fn peek_open(&mut self) {
        if matches!(self.busy, Some(Busy::Cleaning { .. })) {
            return;
        }
        let Some((of, title)) = self.behind() else { return };
        let (from, search) = (self.chosen, String::new());
        self.peek = Some(Peek { of, title, from, items: None, ticks: BTreeSet::new(), search });
        self.chosen = 0;
        self.lists.note = None;
        self.peek_read();
        self.show();
    }

    pub fn peek_close(&mut self) {
        if let Some(peek) = self.peek.take() {
            self.chosen = peek.from;
            self.show();
        }
    }

    /// Read the files, or read them again after something has changed.
    pub fn peek_read(&mut self) {
        let Some(peek) = &self.peek else { return };
        let of = peek.of.clone();
        if of == Of::Kept {
            let item = |path: &String| Item { path: path.clone(), ..Item::default() };
            return self.peek_take(&of, self.settings.keep.iter().map(item).collect());
        }
        let paths = match of {
            Of::Drive(letter, row) => {
                let drive = self.drives.iter().find(|d| d.volume.letter == letter);
                drive.and_then(|d| d.junk.as_ref()).map(|j| j.pile(drives::ROWS[row].kind).paths.clone())
            }
            _ => None,
        };
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let items = pc.files(&of, paths.unwrap_or_default());
            later(move |a| {
                a.peek_take(&of, items);
                a.show();
            });
        });
    }

    fn peek_take(&mut self, of: &Of, items: Vec<Item>) {
        let Some(peek) = self.peek.as_mut().filter(|p| p.of == *of) else { return };
        // The last file went back: nothing is left to show
        if items.is_empty() && peek.items.is_some() && matches!(of, Of::Session(_)) {
            return self.peek_close();
        }
        peek.ticks.clear();
        peek.items = Some(items);
        let rows = peek.shown().len();
        self.chosen = self.chosen.min(rows.saturating_sub(1));
    }

    /// For screenshots: the files at once, with some of them ticked.
    pub fn peek_now(&mut self, ticks: &[usize]) {
        let Some((of, title)) = self.behind() else { return };
        let items = match of {
            Of::Kept => self.settings.keep.iter().map(|k| Item { path: k.clone(), ..Item::default() }).collect(),
            _ => self.pc.files(&of, Vec::new()),
        };
        let (from, search) = (self.chosen, String::new());
        self.peek = Some(Peek { of, title, from, items: Some(items), ticks: ticks.iter().copied().collect(), search });
        self.chosen = 0;
        self.show();
    }

    pub fn peek_tick(&mut self, row: usize) {
        self.chosen = row;
        if let Some(peek) = &mut self.peek
            && let Some(n) = peek.shown().get(row).copied()
            && !peek.ticks.remove(&n)
        {
            peek.ticks.insert(n);
        }
        self.show();
    }

    /// The button at the end of a row: off the list of what is never touched.
    pub fn peek_bin(&mut self, row: usize) {
        self.chosen = row;
        self.peek_act("keep-drop");
    }

    pub fn peek_act(&mut self, id: &str) -> bool {
        let w = self.words;
        let chosen = self.peek.as_ref().and_then(|p| p.at(self.chosen)).cloned();
        match (id, chosen) {
            ("peek", _) => self.peek_open(),
            ("peek-back", _) => self.peek_close(),
            ("peek-show", Some(item)) => self.pc.reveal(if item.copy.is_empty() { &item.path } else { &item.copy }),
            ("peek-keep", Some(item)) => self.keep_too(item.path),
            ("peek-keep-folder", Some(item)) => self.keep_too(parts(&item.path).1.to_string()),
            ("peek-return", Some(item)) => self.peek_return(vec![item.copy]),
            ("peek-return-ticked", _) => {
                let Some(peek) = &self.peek else { return true };
                let items = peek.items.as_deref().unwrap_or_default();
                let copies = peek.ticks.iter().filter_map(|n| items.get(*n)).map(|i| i.copy.clone()).collect();
                self.peek_return(copies);
            }
            ("keep-add", _) => {
                let (pc, title) =
                    (self.pc.clone(), w.t("Какую папку никогда не трогать?", "Which folder is never touched?"));
                std::thread::spawn(move || {
                    if let Some(folder) = pc.choose_folder(&title) {
                        later(move |a| a.keep_too(folder));
                    }
                });
            }
            ("keep-drop", Some(item)) => {
                self.settings.keep.retain(|k| *k != item.path);
                self.pc.save(&self.settings);
                let said = w.t(
                    "Убрано из списка, диски увидят это при следующей проверке",
                    "Off the list, the drives see it at their next look",
                );
                self.lists.note = Some((self.tab, said));
                self.peek_read();
                self.look_at_junk_again();
            }
            (id, _) if id.starts_with("peek-") || id.starts_with("keep-") => {}
            _ => return false,
        }
        self.show();
        true
    }

    /// From now on this file or folder is never touched. What was found in it leaves the lists at once.
    fn keep_too(&mut self, path: String) {
        let path = if path.ends_with(':') { path + "\\" } else { path };
        if path.is_empty() || self.settings.keep.contains(&path) {
            return;
        }
        let keep = Keep::of(std::slice::from_ref(&path));
        self.settings.keep.push(path.clone());
        self.pc.save(&self.settings);
        for junk in self.drives.iter_mut().filter_map(|d| d.junk.as_mut()) {
            junk.leave_out(&keep);
        }
        let name = parts(&path).0.to_string();
        let said = self.words.t("Больше не трогаю: ", "Never touched from now on: ") + &name;
        self.lists.note = Some((self.tab, said));
        self.peek_read();
        self.look_at_junk_again();
        self.show();
    }

    fn peek_return(&mut self, copies: Vec<String>) {
        let Some(Peek { of: Of::Session(session), items, .. }) = &self.peek else { return };
        if copies.is_empty() {
            return;
        }
        let (w, session) = (self.words, session.clone());
        // Whoever takes a file back does not want it gone again next week
        let is_wanted = |i: &&Item| copies.contains(&i.copy);
        let back: Vec<String> = items.iter().flatten().filter(is_wanted).map(|i| i.path.clone()).collect();
        // The overview offers to put the last cleaning back as long as something of it is there
        if items.as_ref().is_some_and(|i| i.len() == copies.len()) {
            self.outcome = None;
        }
        self.work(None, move |pc| {
            let done = pc.restore_some(&session, &copies);
            let returned = done.as_ref().is_ok_and(|d| d.kept.is_empty());
            later(move |a| {
                if returned {
                    let new = back.into_iter().filter(|p| !a.settings.keep.contains(p)).collect::<Vec<_>>();
                    a.settings.keep.extend(new);
                    a.pc.save(&a.settings);
                }
                a.peek_read();
            });
            Some(match done {
                Ok(back) if back.kept.is_empty() => {
                    let n = w.number(back.items as u64);
                    w.t("Возвращено и больше не считается мусором: ", "Returned, and never junk again: ") + &n
                }
                Ok(back) => w.t("Не удалось вернуть: ", "Left here: ") + &w.number(back.kept.len() as u64),
                Err(e) => w.t("Не получилось: ", "Did not work: ") + &e.to_string(),
            })
        });
    }
}

pub fn page(app: &App, peek: &Peek) -> View {
    let w = app.words;
    let items = peek.items.as_deref().unwrap_or_default();
    let shown = peek.shown();
    let (kept, stored) = (peek.of == Of::Kept, matches!(peek.of, Of::Session(_)));
    let bytes: u64 = shown.iter().map(|n| items[*n].bytes).sum();
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let many =
        |n| w.count(n, ["файл или папка", "файла и папки", "файлов и папок"], ["file or folder", "files and folders"]);
    let mut v = View {
        title: peek.title.clone(),
        tools: vec![tool("peek-back", icons::CHEVRON_LEFT, w.t("Назад", "Back"), true)],
        search: (!kept).then(|| Search { text: peek.search.clone(), hint: w.t("Найти файл", "Find a file") }),
        number: w.size(bytes),
        say: many(shown.len()),
        columns: vec![
            column(&if kept { w.t("Папка или файл", "Folder or file") } else { w.t("Файл", "File") }, 0.0, false),
            column(&w.t("Где", "Where"), 250.0, false),
            column(&w.t("Размер", "Size"), 84.0, true),
        ],
        columns_of_cells: columns,
        chosen: Some(app.chosen),
        empty: match (&peek.items, kept) {
            (None, _) => w.t("Читаю список файлов", "Reading the list of files"),
            (_, true) => w.t(
                "Добавьте папку, и Sweep никогда не будет в неё заглядывать",
                "Add a folder, and Sweep will never look into it",
            ),
            _ => w.t("Таких файлов нет", "There are no such files"),
        },
        ..View::default()
    };
    if kept {
        v.number = items.len().to_string();
        v.say = w.t("под защитой", "protected");
        v.say_more = w.t("Sweep не смотрит сюда и ничего здесь не берёт", "Sweep does not look here and takes nothing");
        v.columns.truncate(2);
        v.columns_of_cells = 1;
        v.bins = true;
        v.acts = vec![act("keep-add", w.t("Добавить папку", "Add a folder"), true)];
    } else {
        let share =
            |(row, n): (usize, &usize)| (items[*n].bytes, tone(!stored || peek.ticks.contains(n), row == app.chosen));
        // The largest ones have blocks of their own, the rest share theirs
        let mut shares: Vec<_> = shown.iter().enumerate().take(columns).map(share).collect();
        shares.push((shown.iter().skip(columns).map(|n| items[*n].bytes).sum(), tone(!stored, false)));
        v.cells = field(&shares, columns, 2).0;
        v.say_more = match (stored, peek.ticks.len()) {
            (false, _) => w.t("при очистке уйдёт в карантин", "goes to quarantine when you clean"),
            (true, 0) => w.t("отметьте, что вернуть", "tick what should go back"),
            (true, n) => w.t("выбрано: ", "chosen: ") + &w.number(n as u64),
        };
        if !peek.ticks.is_empty() {
            v.acts = vec![act("peek-return-ticked", w.t("Вернуть выбранное", "Put the chosen back"), true)];
        }
        if shown.len() > MOST {
            v.remark = match w.0 {
                crate::words::Lang::Ru => format!("Показаны первые {MOST}, остальные найдёт поиск"),
                crate::words::Lang::En => format!("The first {MOST} are shown, the search finds the rest"),
            };
        }
    }
    v.rows = shown
        .iter()
        .take(MOST)
        .map(|n| {
            let (name, folder) = parts(&items[*n].path);
            let mut cells = vec![cell(crate::installed::short_path(folder), DIM)];
            if !kept {
                cells.push(cell(w.size(items[*n].bytes), PLAIN));
            }
            Row {
                tick: if stored { i32::from(peek.ticks.contains(n)) } else { -1 },
                bin: kept,
                cells: list(cells),
                ..row(name.to_string(), -1)
            }
        })
        .collect();
    v.pane = peek.at(app.chosen).map(|item| {
        let mut acts = vec![act("peek-show", w.t("Показать в папке", "Show in its folder"), false)];
        match peek.of {
            Of::Session(_) => acts.push(act("peek-return", w.t("Вернуть этот файл", "Put this one back"), false)),
            Of::Kept => acts.push(act("keep-drop", w.t("Убрать из списка", "Take off the list"), false)),
            Of::Junk(_) | Of::Drive(..) => {
                acts.push(act("peek-keep", w.t("Никогда не трогать", "Never touch"), false));
                // The folder of a temporary file is Temp itself, and the folder of a file may be a whole drive
                if matches!(peek.of, Of::Drive(..)) && parts(&item.path).1.contains('\\') {
                    acts.push(act("peek-keep-folder", w.t("Не трогать всю папку", "Never touch the folder"), false));
                }
            }
        }
        Pane {
            title: parts(&item.path).0.to_string(),
            text: item.path.clone(),
            pairs: if kept { Vec::new() } else { vec![pair(w.t("Размер", "Size"), w.size(item.bytes))] },
            note: if stored {
                w.t(
                    "Вернётся туда, где был, и Sweep больше его не тронет.",
                    "Goes back to where it was, and Sweep never touches it again.",
                )
            } else {
                String::new()
            },
            acts,
            ..Pane::default()
        }
    });
    noted(app, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_folders() {
        assert_eq!(parts(r"C:\Users\Ann\old.tmp"), ("old.tmp", r"C:\Users\Ann"));
        assert_eq!(parts(r"D:\Photos\"), ("Photos", "D:"));
        assert_eq!(parts(r"D:\"), ("D:", ""));
    }

    #[test]
    fn the_search_finds_by_the_whole_path() {
        let item = |path: &str| Item { path: path.into(), ..Item::default() };
        let items = Some(vec![item(r"C:\Temp\a.tmp"), item(r"D:\Games\b.log")]);
        let mut peek =
            Peek { of: Of::Kept, title: String::new(), from: 0, items, ticks: BTreeSet::new(), search: "GAMES".into() };
        assert_eq!(peek.shown(), [1]);
        assert_eq!(peek.at(0).unwrap().path, r"D:\Games\b.log");
        peek.search.clear();
        assert_eq!(peek.shown(), [0, 1]);
    }
}
