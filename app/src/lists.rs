//! The pages that are lists: switches (tracking, startup, services), the registry, and what can be taken back
//! (history, quarantine, registry backups). They are read anew every time they are opened.

use chrono::{DateTime, Local};
use sweep_core::boot::{self, Report, Verdict};
use sweep_core::history::Entry;
use sweep_core::pc::Info;
use sweep_core::privacy::{self, Group, ITEMS};
use sweep_core::quarantine::{KEEP, Session};
use sweep_core::regclean::{self, Backup, Found};
use sweep_core::services::{Advice, SERVICES};
use sweep_core::settings::{CloseAction, Settings, UpdateMode};
use sweep_core::sys;

use crate::pages::{DIM, LINK, PLAIN, Pane, View, act, amount, cell, column, day, field, pair, tone, tool};
use crate::pc::programs::Watch;
use crate::pc::{Speed, StartItem, Trace};
use crate::state::{App, Busy, Tab, Wish, later, list};
use crate::words::{Lang, Text, Words};
use crate::{Cell, Mark, Row, Run, icons, installed, market, more, own, watch};

/// What one page has read.
pub enum Read {
    /// Whether each of [`ITEMS`] is switched off.
    Privacy(Vec<bool>),
    Startup(Vec<StartItem>),
    /// The place in [`SERVICES`] and whether it may start.
    Services(Vec<(usize, bool)>),
    Boot(Report),
    /// One list for each of the registry categories.
    Registry(Vec<Vec<Found>>),
    /// With what can still be taken back.
    History(Vec<Entry>, Vec<Session>, Vec<Backup>),
    Quarantine(Vec<Session>),
    Backups(Vec<Backup>),
    Gone(Vec<Trace>),
    /// Built-in apps and what each of them opens.
    Builtin(Vec<(&'static str, Vec<String>)>),
    System(Box<Info>),
    Speed(Speed),
    Programs(Vec<sweep_core::programs::Program>),
    Guard(Box<Watch>),
    /// Whether the weekly cleaning is on.
    Weekly(bool),
}

/// Everything these pages know.
#[derive(Default)]
pub struct Lists {
    privacy: Option<Vec<bool>>,
    startup: Option<Vec<StartItem>>,
    services: Option<Vec<(usize, bool)>>,
    boot: Option<Report>,
    /// The start of Windows that is looked at, 0 is the last one.
    run: usize,
    registry: Option<Vec<Vec<Found>>>,
    /// Set by hand; otherwise a category is ticked when it holds errors.
    ticks: [Option<bool>; regclean::CATEGORIES.len()],
    history: Option<Vec<Entry>>,
    sessions: Option<Vec<Session>>,
    backups: Option<Vec<Backup>>,
    weekly: bool,
    /// Work in progress: the page and the row, or the whole page.
    working: Option<(Tab, Option<usize>)>,
    /// What it is doing, in words, when it can take longer than a moment.
    doing: String,
    /// What to say in the line below, on one page.
    pub note: Option<(Tab, String)>,
    /// The registry was cleaned: the session with the copy, and how many entries went.
    pub cleaned: Option<(String, usize)>,
}

impl Lists {
    pub fn is_working(&self) -> bool {
        self.working.is_some()
    }

    pub fn idle(&self) -> bool {
        self.working.is_none()
    }

    pub fn session_at(&self, n: usize) -> Option<&Session> {
        self.sessions.as_ref()?.get(n)
    }
}

/// The rows of the tracking page: the name of a group, then its items.
pub fn privacy_rows() -> Vec<Option<usize>> {
    let mut rows = Vec::new();
    for (n, item) in ITEMS.iter().enumerate() {
        if n == 0 || ITEMS[n - 1].group != item.group {
            rows.push(None);
        }
        rows.push(Some(n));
    }
    rows
}

fn group_name(g: Group) -> Text {
    match g {
        Group::Data => Text::new("Сбор данных", "Data collection"),
        Group::Ads => Text::new("Реклама и подсказки", "Ads and suggestions"),
        Group::Assistants => Text::new("Помощники", "Assistants"),
    }
}

impl App {
    /// Read what a page shows. The old state stays on the screen until the new one is there.
    pub fn read(&mut self, tab: Tab) {
        match tab {
            Tab::Overview | Tab::Junk | Tab::Drives => return,
            Tab::Space => return self.space_begin(),
            // These ask the catalogue on the internet: once, and then when the user wants it
            Tab::Updates if self.knows_updates() => return,
            Tab::Updates => return self.check_updates(),
            Tab::Install if self.knows_here() => return,
            Tab::Install => return self.look_here(),
            // What suits this PC depends on what it is made of
            Tab::Speed if self.more.info.is_none() => self.read(Tab::System),
            _ => {}
        }
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            if let Some(read) = pc.read(tab) {
                later(move |a| {
                    a.take(read);
                    a.show();
                });
            }
        });
    }

    pub fn take(&mut self, read: Read) {
        let l = &mut self.lists;
        match read {
            Read::Privacy(v) => {
                self.overall.privacy = Some((v.iter().filter(|off| **off).count(), v.len()));
                l.privacy = Some(v);
            }
            Read::Startup(v) => {
                self.overall.startup = Some(v.iter().filter(|e| e.on).count());
                l.startup = Some(v);
            }
            Read::Services(v) => l.services = Some(v),
            Read::Boot(v) => {
                self.overall.boot = v.last().zip(v.average());
                (l.boot, l.run) = (Some(v), 0);
            }
            Read::Registry(v) => {
                let errors = v.iter().zip(&regclean::CATEGORIES).filter(|(_, c)| c.problem).map(|(f, _)| f.len()).sum();
                self.overall.registry = Some(errors);
                l.registry = Some(v);
            }
            Read::History(history, sessions, backups) => {
                (l.history, l.sessions, l.backups) = (Some(history), Some(sessions), Some(backups));
            }
            Read::Quarantine(v) => l.sessions = Some(v),
            Read::Backups(v) => l.backups = Some(v),
            Read::Gone(v) => self.more.take_gone(v),
            Read::Builtin(v) => self.more.take_builtin(v),
            Read::System(v) => self.more.info = Some(*v),
            Read::Speed(v) => self.more.speed = Some(v),
            Read::Programs(v) => self.take_programs(v),
            Read::Guard(v) => self.take_watch(*v),
            Read::Weekly(on) => self.lists.weekly = on,
        }
    }

    /// Something that takes longer than a moment, with words about it on the page. `point`: Windows may make a restore
    /// point first, and that alone can take a minute.
    pub fn long_work(
        &mut self,
        row: Option<usize>,
        point: bool,
        doing: String,
        work: impl FnOnce(&crate::pc::Pc) -> Option<String> + Send + 'static,
    ) {
        let w = self.words;
        let point = point && sweep_core::restore_point::is_due(&self.settings);
        let first = || {
            w.t("Windows делает точку восстановления, это до минуты", "Windows makes a restore point, up to a minute")
        };
        self.work(row, work);
        if self.lists.working == Some((self.tab, row)) {
            self.lists.doing = if point { first() } else { doing };
            self.show();
        }
    }

    /// Do something slow for this page, then read it again. `work` returns what to say about it, if anything.
    pub fn work(&mut self, row: Option<usize>, work: impl FnOnce(&crate::pc::Pc) -> Option<String> + Send + 'static) {
        // Looking through a slow drive takes minutes and gets in nobody's way
        let moving = matches!(self.busy, Some(Busy::Cleaning { .. } | Busy::Finishing(..)));
        if self.lists.working.is_some() || moving {
            return;
        }
        let (pc, tab) = (self.pc.clone(), self.tab);
        (self.lists.working, self.lists.note) = (Some((tab, row)), None);
        self.lists.doing.clear();
        self.show();
        std::thread::spawn(move || {
            let note = work(&pc);
            let read = pc.read(tab);
            // The guard remembers what was switched off, and a restore point its time; what is on the disk is newer now
            let disk = pc.settings();
            later(move |a| {
                a.lists.working = None;
                a.lists.note = note.map(|n| (tab, n));
                a.settle(disk);
                if let Some(read) = read {
                    a.take(read);
                }
                a.show();
            });
        });
    }

    /// Something slow has written the settings, and the user may have changed others meanwhile: both stay.
    pub fn settle(&mut self, disk: Settings) {
        self.settings.guard = disk.guard.clone();
        self.settings.last_restore_point.clone_from(&disk.last_restore_point);
        if self.settings != disk {
            self.pc.save(&self.settings);
        }
    }

    // ---- switches ----

    /// The switch at the end of a row was pressed.
    pub fn flip(&mut self, row: usize) {
        let w = self.words;
        match self.tab {
            Tab::Settings => self.set(row),
            Tab::Speed => self.set_speed(row),
            Tab::Privacy => {
                let Some(Some(n)) = privacy_rows().get(row).copied() else { return };
                let Some(off) = self.lists.privacy.as_ref().and_then(|p| p.get(n)).copied() else { return };
                self.chosen = row;
                self.set_privacy(Some(row), vec![n], !off);
            }
            Tab::Startup => {
                let Some(item) = self.lists.startup.as_ref().and_then(|l| l.get(row)).cloned() else { return };
                self.chosen = row;
                if item.locked {
                    let why = w.t(
                        "Эту программу включил администратор, здесь её не выключить",
                        "Set by an administrator, it cannot be switched here",
                    );
                    self.lists.note = Some((Tab::Startup, why));
                    self.show();
                    return;
                }
                self.work(Some(row), move |pc| {
                    pc.set_startup(&item, !item.on).err().map(|e| refused(w.0, &item.title, &e))
                });
            }
            Tab::Services => {
                let Some((n, on)) = self.lists.services.as_ref().and_then(|l| l.get(row)).copied() else { return };
                self.chosen = row;
                self.work(Some(row), move |pc| {
                    pc.set_service(n, !on).err().map(|e| refused(w.0, w.of(&SERVICES[n].title), &e))
                });
            }
            _ => {}
        }
    }

    /// Settings take effect at once.
    fn set(&mut self, row: usize) {
        self.chosen = row;
        match row {
            0 => return self.switch_language(),
            1 => return self.press_theme(),
            2 => return self.set_map(!self.map.flat),
            3 => self.settings.auto_purge = !self.settings.auto_purge,
            4 => self.settings.restore_point = !self.settings.restore_point,
            5 => {
                let (w, on) = (self.words, !self.lists.weekly);
                self.work(Some(5), move |pc| {
                    let refused = w.t("Windows не дала создать задание: ", "Windows refused the scheduled task: ");
                    pc.set_weekly(on).err().map(|e| refused + &e.to_string())
                });
                return;
            }
            6 => self.settings.prog_updates.auto = !self.settings.prog_updates.auto,
            7 => {
                let off = self.settings.update_mode == UpdateMode::Off;
                self.settings.update_mode = if off { UpdateMode::Ask } else { UpdateMode::Off };
            }
            CLOSE => {
                let next = match self.settings.close_action {
                    CloseAction::Ask => CloseAction::Tray,
                    CloseAction::Tray => CloseAction::Quit,
                    CloseAction::Quit => CloseAction::Ask,
                };
                self.set_close_action(next);
                self.show();
                return;
            }
            KEPT => return self.peek_open(),
            _ => return,
        }
        self.pc.save(&self.settings);
        self.show();
    }

    /// Black or white. The glass is made anew first, and everything else follows it.
    pub fn press_theme(&mut self) {
        let ui = self.ui.upgrade();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = ui {
                ui.invoke_theme();
            }
        });
    }

    /// Russian or English, everywhere and at once.
    pub fn switch_language(&mut self) {
        let lang = if self.words.0 == Lang::Ru { Lang::En } else { Lang::Ru };
        self.words = Words(lang);
        self.settings.lang = if lang == Lang::Ru { "ru" } else { "en" }.into();
        self.pc.save(&self.settings);
        if let Some(ui) = self.ui.upgrade() {
            crate::pages::frame(self.words, &ui);
        }
        self.tell_corner();
        self.show();
    }

    fn set_privacy(&mut self, row: Option<usize>, items: Vec<usize>, off: bool) {
        let w = self.words;
        // One switch is quick, for all of them Windows makes a restore point first
        let many = items.len() > 1;
        let doing = if many {
            w.t("меняю настройки Windows", "changing the settings of Windows")
        } else {
            String::new()
        };
        self.long_work(row, many, doing, move |pc| {
            let failed = pc.set_privacy(&items, off);
            let names: Vec<String> = failed.iter().map(|n| w.of(&ITEMS[*n].name).to_string()).collect();
            if names.is_empty() {
                return None;
            }
            Some(format!("{} {}: {}", w.t("Не получилось:", "Did not work:"), names.join(", "), why_not(w, pc)))
        });
    }

    /// Words in a row that can be pressed.
    pub fn press_link(&mut self, row: usize) {
        if self.tab == Tab::Settings {
            self.set(row);
        }
    }

    // ---- buttons ----

    pub fn list_act(&mut self, id: &str) {
        let w = self.words;
        match id {
            "flip" => self.flip(self.chosen),
            "all-off" => {
                let on = |off: &Vec<bool>| (0..off.len()).filter(|n| !off[*n]).collect::<Vec<_>>();
                let items = self.lists.privacy.as_ref().map(on).unwrap_or_default();
                self.set_privacy(None, items, true);
            }
            "all-on" => self.set_privacy(None, (0..ITEMS.len()).collect(), false),
            "registry-clean" => self.clean_registry(),
            "restart" => {
                let title = w.t("Перезагрузить компьютер сейчас?", "Restart the PC now?");
                let text = w.t(
                    "Сохраните открытые документы: компьютер перезагрузится через 5 секунд. Потом откройте Sweep, здесь появится новый столбик.",
                    "Save your open documents: the PC restarts in 5 seconds. Then open Sweep, a new column will be here.",
                );
                self.ask(Wish::Restart, title, text, w.t("Перезагрузить", "Restart"));
            }
            "language" => self.set(0),
            "history-clear" => {
                let title = w.t("Очистить историю?", "Clear the history?");
                let text = w.t(
                    "Забудется только этот список. Карантин и копии реестра останутся.",
                    "Only this list is forgotten. Quarantine and registry backups stay.",
                );
                self.ask(Wish::ClearHistory, title, text, w.t("Очистить", "Clear"));
            }
            "recommend" => self.ask_to_recommend(),
            "updates-daily" => {
                self.settings.prog_updates.auto = !self.settings.prog_updates.auto;
                self.pc.save(&self.settings);
                self.show();
            }
            "black" | "white" if App::is_light(&self.settings) != (id == "white") => self.press_theme(),
            "black" | "white" => {}
            "gone-clean" => self.remove_traces(),
            "optimize" => self.optimize_drives(),
            "close-tray" => self.set_close_action(CloseAction::Tray),
            "close-quit" => self.set_close_action(CloseAction::Quit),
            "close-ask" => self.set_close_action(CloseAction::Ask),
            "open-bin" => self.pc.open(sys::RECYCLE_BIN),
            "gone-back" => self.return_traces(),
            "apps-remove" => self.ask_to_remove_apps(),
            "copy" => {
                let text = more::system_page(self).copy;
                if let Some(ui) = self.ui.upgrade() {
                    ui.invoke_copy(text.into());
                }
                self.lists.note = Some((Tab::System, w.t("Скопировано", "Copied")));
                self.show();
            }
            "to-startup" => self.go("startup"),
            "to-services" => self.go("services"),
            "history-files" | "history-keys" => {
                let entry = self.lists.history.as_ref().and_then(|h| h.get(self.chosen));
                let Some(session) = entry.map(|e| e.session.clone()) else { return };
                let files = id == "history-files";
                self.outcome = None;
                self.work(Some(self.chosen), move |pc| {
                    Some(if files {
                        match pc.restore(&session) {
                            Ok(back) => w.t("Возвращено на место: ", "Returned: ") + &w.number(back.items as u64),
                            Err(e) => w.t("Не получилось: ", "Did not work: ") + &e.to_string(),
                        }
                    } else {
                        restored(w.0, pc.restore_registry(&session))
                    })
                });
            }
            "registry-back" => {
                let Some((session, _)) = self.lists.cleaned.take() else { return };
                self.work(None, move |pc| Some(restored(w.0, pc.restore_registry(&session))));
            }
            "backup-back" => {
                let Some(b) = self.lists.backups.as_ref().and_then(|b| b.get(self.chosen)).cloned() else { return };
                self.work(Some(self.chosen), move |pc| Some(restored(w.0, pc.restore_registry(&b.session))));
            }
            "session-back" => {
                let Some(s) = self.session() else { return };
                self.outcome = None;
                self.work(Some(self.chosen), move |pc| match pc.restore(&s.name) {
                    Ok(back) if back.kept.is_empty() => {
                        Some(w.t("Возвращено на место: ", "Returned: ") + &w.number(back.items as u64))
                    }
                    Ok(back) => Some(format!(
                        "{} {}, {} {}",
                        w.t("Возвращено:", "Returned:"),
                        back.items,
                        w.t("не удалось вернуть:", "left here:"),
                        back.kept.len()
                    )),
                    Err(e) => Some(w.t("Не получилось: ", "Did not work: ") + &e.to_string()),
                });
            }
            "session-delete" => {
                let Some(s) = self.session() else { return };
                let size = w.size(s.bytes);
                let text = match w.0 {
                    Lang::Ru => format!("Освободится {size}. Вернуть эти файлы будет нельзя."),
                    Lang::En => format!("{size} will become free. These files cannot be returned."),
                };
                let title = w.t("Удалить файлы из карантина навсегда?", "Delete the files from quarantine for good?");
                self.ask(Wish::Delete(s.name), title, text, w.t("Удалить", "Delete"));
            }
            _ => {}
        }
    }

    pub fn restart(&mut self) {
        let w = self.words;
        self.work(None, move |pc| {
            pc.restart().err().map(|e| w.t("Не получилось: ", "Did not work: ") + &e.to_string())
        });
    }

    /// A column on the page about the start of Windows; they stand oldest first.
    pub fn choose_run(&mut self, column: usize) {
        let shown = self.lists.boot.as_ref().map_or(0, |b| b.boots.len().min(RUNS));
        if column < shown {
            self.lists.run = shown - 1 - column;
            self.show();
        }
    }

    fn session(&self) -> Option<Session> {
        self.lists.sessions.as_ref()?.get(self.chosen).cloned()
    }

    pub fn delete_session(&mut self, session: String) {
        let w = self.words;
        self.outcome = None;
        self.work(Some(self.chosen), move |pc| {
            Some(match pc.free_now(&session, 0) {
                Ok(bytes) => w.t("Освободилось ", "Freed ") + &w.size(bytes),
                Err(e) => w.t("Не получилось: ", "Did not work: ") + &e.to_string(),
            })
        });
    }

    fn registry_tick(&self, n: usize) -> bool {
        self.lists.ticks[n].unwrap_or(regclean::CATEGORIES[n].problem)
    }

    pub fn tick_registry(&mut self, n: usize) {
        if n < regclean::CATEGORIES.len() {
            self.lists.ticks[n] = Some(!self.registry_tick(n));
            self.chosen = n;
            self.show();
        }
    }

    fn clean_registry(&mut self) {
        let Some(found) = &self.lists.registry else { return };
        let ticked = found.iter().enumerate().filter(|(n, _)| self.registry_tick(*n));
        let all: Vec<Found> = ticked.flat_map(|(_, f)| f.iter().cloned()).collect();
        if all.is_empty() {
            return;
        }
        let w = self.words;
        self.long_work(
            None,
            true,
            w.t("сохраняю копию и убираю записи", "saving a copy and removing the entries"),
            move |pc| {
                let (session, n) = pc.clean_registry(&all);
                let refused = all.len().saturating_sub(n);
                later(move |a| a.lists.cleaned = (n > 0).then_some((session, n)));
                (refused > 0).then(|| {
                    format!("{} {refused}, {}", w.t("Осталось записей:", "Entries that stayed:"), why_not(w, pc))
                })
            },
        );
    }
}

/// Why Windows did not change something, as far as it can be told.
fn why_not(w: Words, pc: &crate::pc::Pc) -> String {
    match pc.antivirus() {
        _ if !pc.is_admin() => w.t("нужны права администратора", "administrator rights are needed"),
        Some(name) => format!("{} {name}", w.t("запись, скорее всего, блокирует", "probably blocked by")),
        None => w.t("Windows не сохранила изменение", "Windows did not keep the change"),
    }
}

pub fn refused(lang: Lang, name: &str, e: &std::io::Error) -> String {
    let admin = !sys::is_admin() && cfg!(windows);
    match lang {
        Lang::Ru if admin => format!("Чтобы изменить «{name}», запустите Sweep от имени администратора"),
        Lang::En if admin => format!("Run Sweep as administrator to change {name}"),
        Lang::Ru => format!("Windows не дала изменить «{name}»: {e}"),
        Lang::En => format!("Windows did not allow changing {name}: {e}"),
    }
}

fn restored(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Ru => format!("Возвращено в реестр веток: {n}"),
        Lang::En => format!("Registry keys returned: {n}"),
    }
}

// ---- what the pages show ----

pub fn view(app: &App) -> View {
    let mut v = match app.tab {
        Tab::Privacy => privacy_page(app),
        Tab::Startup => startup_page(app),
        Tab::Services => services_page(app),
        Tab::Boot => boot_page(app),
        Tab::Settings => return settings_page(app),
        Tab::Gone => more::gone_page(app),
        Tab::Builtin => more::builtin_page(app),
        Tab::System => more::system_page(app),
        Tab::Speed => more::speed_page(app),
        Tab::Registry => registry_page(app),
        Tab::History => history_page(app),
        Tab::Quarantine => quarantine_page(app),
        Tab::Programs => installed::page(app),
        Tab::Updates => return noted(app, market::updates_page(app)),
        Tab::Install => return noted(app, market::install_page(app)),
        Tab::Guard => return noted(app, watch::page(app)),
        _ => backups_page(app),
    };
    if app.tab == Tab::Programs && app.installed.is_removing() {
        return noted(app, v);
    }
    let w = app.words;
    let idle = app.lists.working.is_none();
    // Searching for something is "check", reading a list anew is "refresh"
    let again = if matches!(app.tab, Tab::Registry | Tab::Gone) {
        w.t("Проверить снова", "Check again")
    } else {
        w.t("Обновить", "Refresh")
    };
    if !(app.tab == Tab::Programs && app.installed.is_choosing()) {
        v.tools.insert(0, tool("look", icons::REFRESH_CW, again, idle));
    }
    noted(app, v)
}

/// With what has just happened in the line below, and without a bright button while something is going on.
pub fn noted(app: &App, mut v: View) -> View {
    if !app.lists.idle() {
        v.acts.iter_mut().for_each(|a| a.main = false);
    }
    if !app.lists.doing.is_empty() && app.lists.working.is_some_and(|(tab, _)| tab == app.tab) {
        v.acts.clear();
        v.say_more = app.lists.doing.clone();
    }
    if let Some((_, note)) = app.lists.note.as_ref().filter(|(tab, _)| *tab == app.tab) {
        v.remark = note.clone();
    }
    v
}

pub fn row(name: String, flip: i32) -> Row {
    Row { tick: -1, flip, name: name.into(), ..Row::default() }
}

pub fn state(w: Words, on: bool) -> Cell {
    if on { cell(w.t("включено", "on"), PLAIN) } else { cell(w.t("отключено", "off"), DIM) }
}

/// A cell for every switch: bright while it is on, a check mark where tracking is off.
fn lights(on: impl Iterator<Item = bool>, off_kind: i32) -> Vec<i32> {
    on.map(|on| if on { 1 } else { off_kind }).collect()
}

pub fn working_row(app: &App) -> Option<usize> {
    app.lists.working.filter(|(tab, _)| *tab == app.tab).and_then(|(_, row)| row)
}

fn privacy_page(app: &App) -> View {
    let w = app.words;
    let rows = privacy_rows();
    let chosen = rows.get(app.chosen).copied().flatten().or(Some(0));
    let mut v = View {
        columns: vec![
            column(&w.t("Что делает Windows", "What Windows does"), 0.0, false),
            column(&w.t("Состояние", "State"), 90.0, true),
        ],
        columns_of_cells: ITEMS.len(),
        remark: w.t("Всё можно включить обратно", "Everything can be switched back on"),
        flips: true,
        empty: w.t("Читаю настройки Windows", "Reading the settings of Windows"),
        ..View::default()
    };
    let Some(off) = &app.lists.privacy else {
        v.number = "0".into();
        return v;
    };
    let on = off.iter().filter(|off| !**off).count();
    v.number = on.to_string();
    v.number_tail = format!("{} {}", w.t("из", "of"), ITEMS.len());
    v.say =
        if on == 0 { w.t("слежка отключена", "tracking is off") } else { w.t("включено", "on") };
    v.say_more = if on == 0 {
        w.t("Windows ничего лишнего не отправляет", "Windows sends nothing extra")
    } else {
        w.t("Windows следит и показывает рекламу", "Windows collects data and shows ads")
    };
    v.acts = vec![if on > 0 {
        act("all-off", w.t("Отключить всё", "Switch everything off"), true)
    } else {
        act("all-on", w.t("Вернуть как было в Windows", "Back to the Windows default"), false)
    }];
    v.cells = lights(off.iter().map(|off| !off), 7);
    v.framed = chosen;
    for (n, item) in ITEMS.iter().enumerate().filter(|(n, i)| *n == 0 || ITEMS[n - 1].group != i.group) {
        let of: Vec<usize> = (0..ITEMS.len()).filter(|i| ITEMS[*i].group == item.group).collect();
        let on = of.iter().filter(|i| !off[**i]).count();
        let count = format!("{on} {} {}", w.t("из", "of"), of.len());
        let mark = Mark {
            text: count.into(),
            note: w.of(&group_name(item.group)).into(),
            at: n as f32 / ITEMS.len() as f32,
            ..Mark::default()
        };
        v.marks.push(mark);
    }
    let busy = working_row(app);
    v.rows = rows
        .iter()
        .enumerate()
        .map(|(at, n)| match n {
            None => {
                let first = rows[at + 1].unwrap_or(0);
                Row { head: true, ..row(w.of(&group_name(ITEMS[first].group)).into(), -1) }
            }
            Some(n) => Row {
                busy: busy == Some(at),
                cells: list(vec![state(w, !off[*n])]),
                ..row(w.of(&ITEMS[*n].name).into(), i32::from(!off[*n]))
            },
        })
        .collect();
    let at = rows.iter().position(|n| *n == chosen).unwrap_or(1);
    v.chosen = Some(at);
    if let Some(item) = chosen.map(|n| (n, &ITEMS[n])) {
        let (n, item) = item;
        let changed =
            if off[n] { w.t("Включить", "Switch on") } else { w.t("Отключить", "Switch off") };
        v.pane = Some(Pane {
            title: w.of(&item.name).into(),
            text: w.of(&item.hint).into(),
            acts: vec![act("flip", changed, false)],
            ..Default::default()
        });
    }
    v
}

fn startup_page(app: &App) -> View {
    let w = app.words;
    let mut v = View {
        columns: vec![
            column(&w.t("Программа", "Program"), 0.0, false),
            column(&w.t("Откуда", "From"), 150.0, false),
            column(&w.t("Состояние", "State"), 90.0, true),
        ],
        columns_of_cells: 20,
        flips: true,
        remark: w.t(
            "Программы не удаляются, их можно включить обратно",
            "Programs are not removed and can be switched back on",
        ),
        empty: w.t("С Windows ничего не запускается", "Nothing starts with Windows"),
        ..View::default()
    };
    let items = app.lists.startup.as_deref().unwrap_or_default();
    let on = items.iter().filter(|i| i.on).count();
    v.number = on.to_string();
    let words = (
        ["программа запускается", "программы запускаются", "программ запускаются"],
        ["program starts", "programs start"],
    );
    v.say = w.count(on, words.0, words.1).split_once('\u{a0}').map(|(_, s)| s.to_string()).unwrap_or_default();
    let off = items.len() - on;
    v.say_more = if off > 0 {
        w.t("вместе с Windows, ещё отключено: ", "together with Windows, switched off: ") + &off.to_string()
    } else {
        w.t("вместе с Windows", "together with Windows")
    };
    v.columns_of_cells = items.len().max(22);
    v.cells = lights(items.iter().map(|i| i.on), 5);
    v.framed = Some(app.chosen);
    let busy = working_row(app);
    v.rows = items
        .iter()
        .enumerate()
        .map(|(n, i)| Row {
            busy: busy == Some(n),
            cells: list(vec![cell(w.of(&i.from).into(), DIM), state(w, i.on)]),
            ..row(i.title.clone(), i32::from(i.on))
        })
        .collect();
    v.chosen = Some(app.chosen);
    v.pane = items.get(app.chosen).map(|i| Pane {
        title: i.title.clone(),
        text: i.command.clone(),
        note: if i.locked {
            w.t("Включил администратор, здесь не выключить", "Set by an administrator")
        } else {
            String::new()
        },
        acts: if i.locked {
            Vec::new()
        } else {
            vec![act(
                "flip",
                if i.on {
                    w.t("Убрать из автозагрузки", "Switch off")
                } else {
                    w.t("Вернуть в автозагрузку", "Switch on")
                },
                false,
            )]
        },
        ..Default::default()
    });
    v
}

fn services_page(app: &App) -> View {
    let w = app.words;
    let items = app.lists.services.as_deref().unwrap_or_default();
    let on = items.iter().filter(|(_, on)| *on).count();
    let busy = working_row(app);
    let mut v = View {
        number: on.to_string(),
        number_tail: format!("{} {}", w.t("из", "of"), items.len()),
        say: w.t("включено", "on"),
        say_more: w.t("здесь только те, без которых Windows обходится", "only those Windows can do without"),
        columns: vec![
            column(&w.t("Служба", "Service"), 0.0, false),
            column(&w.t("Имя в Windows", "Name in Windows"), 170.0, false),
            column(&w.t("Состояние", "State"), 90.0, true),
        ],
        columns_of_cells: items.len().max(22),
        cells: lights(items.iter().map(|(_, on)| *on), 5),
        framed: Some(app.chosen),
        flips: true,
        empty: w.t("Читаю службы", "Reading the services"),
        remark: w.t("Sweep помнит, как служба запускалась раньше", "Sweep remembers how a service used to start"),
        chosen: Some(app.chosen),
        ..View::default()
    };
    v.rows = items
        .iter()
        .enumerate()
        .map(|(at, (n, on))| Row {
            busy: busy == Some(at),
            cells: list(vec![cell(SERVICES[*n].name.into(), DIM), state(w, *on)]),
            ..row(w.of(&SERVICES[*n].title).into(), i32::from(*on))
        })
        .collect();
    v.pane = items.get(app.chosen).map(|(n, on)| {
        let s = &SERVICES[*n];
        Pane {
            title: w.of(&s.title).into(),
            text: w.of(&s.hint).into(),
            note: match s.advice {
                Advice::Off => String::new(),
                Advice::OffOnWeak => {
                    w.t("На мощном компьютере отключать незачем", "No need to switch it off on a fast PC")
                }
                Advice::ByHand => w.t(
                    "Windows запускает её, только когда она нужна. Отключайте, если точно знаете, что она вам не понадобится.",
                    "Windows starts it only when it is needed. Switch it off if you are sure that you will not need it.",
                ),
            },
            acts: vec![act(
                "flip",
                if *on { w.t("Отключить", "Switch off") } else { w.t("Включить", "Switch on") },
                false,
            )],
            ..Default::default()
        }
    });
    v
}

/// As many starts as there are columns.
const RUNS: usize = 12;

fn boot_page(app: &App) -> View {
    let w = app.words;
    let seconds = |s: f64| format!("{}\u{a0}{}", w.decimal(s, 1), w.t("с", "s"));
    let mut v = View {
        columns: vec![
            column(&w.t("Что замедляет запуск", "What slows the start down"), 0.0, false),
            column(&w.t("Что это", "Kind"), 120.0, false),
            column(&w.t("Время", "Time"), 80.0, true),
        ],
        columns_of_cells: 1,
        chosen: Some(app.chosen),
        remark: w.t("Время измеряет сама Windows", "Windows itself measures the time"),
        ..View::default()
    };
    let restart = || act("restart", w.t("Перезагрузить и измерить", "Restart and measure"), true);
    let Some(report) = &app.lists.boot else {
        (v.number, v.say) = ("0".into(), w.t("читаю журнал Windows", "reading the log of Windows"));
        return v;
    };
    let Some((last, average)) = report.last().zip(report.average()) else {
        v.number = "0".into();
        v.say = w.t("данных пока нет", "no data yet");
        v.say_more = w.t("Windows измерит запуск после перезагрузки", "Windows measures a start after a restart");
        v.acts = vec![restart()];
        return v;
    };
    v.number = seconds(last);
    v.say = match report.verdict() {
        Some(Verdict::Fast) => w.t("быстрый запуск", "a fast start"),
        Some(Verdict::Fair) => w.t("запуск можно ускорить", "the start could be faster"),
        _ => w.t("медленный запуск", "a slow start"),
    };
    let (less, more) = (average - last, last - average);
    v.say_more = if less >= 1.0 {
        format!("{} {} {}", w.t("на", "by"), seconds(less), w.t("быстрее обычного", "faster than usual"))
    } else if more >= 1.0 {
        format!("{} {} {}", w.t("на", "by"), seconds(more), w.t("медленнее обычного", "slower than usual"))
    } else {
        w.t("как обычно", "as usual")
    };
    v.acts = vec![restart()];

    let shown = &report.boots[..report.boots.len().min(RUNS)];
    let highest = shown.iter().map(|b| b.total).fold(average, f64::max) * 1.04;
    let cells = |s: f64| (s / highest * 50.0).round() as i32;
    v.runs = shown
        .iter()
        .enumerate()
        .rev()
        .map(|(n, b)| Run {
            label: if n == 0 {
                w.t("сейчас", "last")
            } else {
                format!("{}\u{a0}{}", b.total.round(), w.t("с", "s"))
            }
            .into(),
            first: cells(b.main),
            second: cells(b.total) - cells(b.main),
            chosen: n == app.lists.run,
        })
        .collect();
    v.average = (average / highest) as f32;
    if let Some(b) = shown.get(app.lists.run) {
        let mark = |text: String, note: String, at: f32| Mark { text: text.into(), note: note.into(), at, kind: 0 };
        v.marks = vec![
            mark(seconds(b.main), w.t("до рабочего стола", "until the desktop"), 0.0),
            mark(seconds(b.post), w.t("после входа", "after signing in"), 0.29),
            mark(seconds(average), w.t("обычный запуск", "a usual start"), 1.0),
        ];
        v.facts = vec![pair(String::new(), when(app, b.time))];
    }
    v.empty =
        w.t("Windows не нашла ничего, что заметно тормозит запуск", "Windows found nothing that slows the start down");
    let kind = |k: boot::Kind| match k {
        boot::Kind::App => w.t("программа", "program"),
        boot::Kind::Driver => w.t("драйвер", "driver"),
        boot::Kind::Service => w.t("служба", "service"),
        boot::Kind::Policy => w.t("групповая политика", "group policy"),
        boot::Kind::Device => w.t("устройство", "device"),
        boot::Kind::System => "Windows".into(),
    };
    v.rows = report
        .culprits
        .iter()
        .map(|c| Row {
            cells: list(vec![cell(kind(c.kind), DIM), cell(format!("+{}", seconds(c.average)), PLAIN)]),
            ..row(c.name.clone(), -1)
        })
        .collect();
    v.pane = report.culprits.get(app.chosen).map(|c| Pane {
        title: c.name.clone(),
        text: if c.file == c.name { String::new() } else { c.file.clone() },
        pairs: vec![
            pair(w.t("Обычно", "Usually"), format!("+{}", seconds(c.average))),
            pair(w.t("Самое долгое", "At worst"), format!("+{}", seconds(c.worst))),
            pair(
                w.t("В последних запусках", "In the last starts"),
                format!("{} {} {}", c.times, w.t("из", "of"), report.window),
            ),
        ],
        acts: match c.kind {
            boot::Kind::App => vec![act("to-startup", w.t("Открыть автозагрузку", "Open Startup"), false)],
            boot::Kind::Service => vec![act("to-services", w.t("Открыть службы", "Open Services"), false)],
            _ => Vec::new(),
        },
        ..Pane::default()
    });
    v
}

fn registry_page(app: &App) -> View {
    let w = app.words;
    let none = Vec::new();
    let found = |n: usize| app.lists.registry.as_ref().and_then(|r| r.get(n)).unwrap_or(&none);
    let ticked: usize = (0..regclean::CATEGORIES.len()).filter(|n| app.registry_tick(*n)).map(|n| found(n).len()).sum();
    let mut v = View {
        number: ticked.to_string(),
        say: w
            .count(ticked, ["лишняя запись", "лишние записи", "лишних записей"], ["needless entry", "needless entries"])
            .split_once('\u{a0}')
            .map(|(_, s)| s.to_string())
            .unwrap_or_default(),
        say_more: w.t("перед удалением делается копия", "a copy is made before removing"),
        columns: vec![column(&w.t("Что", "What"), 0.0, false), column(&w.t("Записей", "Entries"), 80.0, true)],
        columns_of_cells: (app.field / 22.6).round().clamp(20.0, 120.0) as usize,
        chosen: Some(app.chosen),
        remark: w.t("Копию можно вернуть в «Карантине»", "The copy can be put back from Quarantine"),
        ..View::default()
    };
    if ticked > 0 {
        v.acts = vec![act("registry-clean", w.t("Очистить", "Clean"), true)];
    }
    if let Some((_, n)) = &app.lists.cleaned {
        v.number = n.to_string();
        v.say = w.t("убрано из реестра", "removed from the registry");
        v.say_more = w.t("копия сохранена", "a copy is kept");
        v.acts = vec![act("registry-back", w.t("Вернуть", "Put back"), false)];
    }
    // One cell for an entry; when there are too many, the shares stay right
    let mut shares = Vec::new();
    for on in [true, false] {
        for n in (0..regclean::CATEGORIES.len()).filter(|n| app.registry_tick(*n) == on) {
            shares.push((found(n).len(), tone(on, n == app.chosen)));
        }
    }
    let all: usize = shares.iter().map(|s| s.0).sum();
    let places = v.columns_of_cells * 2;
    let per_cell = all.div_ceil(places).max(1);
    let mut cells = vec![0; places];
    let mut at = 0;
    for (count, kind) in shares {
        for _ in 0..count.div_ceil(per_cell) {
            if let Some(c) = cells.get_mut((at % 2) * v.columns_of_cells + at / 2) {
                *c = kind;
            }
            at += 1;
        }
    }
    v.cells = cells;
    v.rows = regclean::CATEGORIES
        .iter()
        .enumerate()
        .map(|(n, c)| {
            let count = found(n).len();
            let (text, tone) = if app.lists.registry.is_none() {
                (String::new(), DIM)
            } else if count == 0 {
                (w.t("чисто", "clean"), DIM)
            } else {
                (w.number(count as u64), PLAIN)
            };
            Row {
                tick: i32::from(app.registry_tick(n)),
                cells: list(vec![cell(text, tone)]),
                ..row(w.of(&c.name).into(), -1)
            }
        })
        .collect();
    if let Some(c) = regclean::CATEGORIES.get(app.chosen) {
        let (pairs, note) = if c.problem {
            (Vec::new(), names_of(w, found(app.chosen)))
        } else {
            (lists_of(w, c, found(app.chosen)), String::new())
        };
        v.pane =
            Some(Pane { title: w.of(&c.name).into(), text: w.of(&c.hint).into(), pairs, note, ..Default::default() });
    }
    v
}

/// The first things that were found, by the names people know: `Zoom\bin\Zoom.exe`.
fn names_of(w: Words, found: &[Found]) -> String {
    const MOST: usize = 7;
    let mut names: Vec<String> = Vec::new();
    for f in found {
        let name = f.value.as_deref().unwrap_or(&f.key);
        let name =
            [".FriendlyAppName", ".ApplicationCompany"].iter().fold(name, |n, end| n.strip_suffix(end).unwrap_or(n));
        let parts: Vec<&str> = name.split('\\').collect();
        // A path says more with its folder, a key is known by its last part
        let from = if name.contains(r":\") { parts.len().saturating_sub(2).max(1) } else { parts.len() - 1 };
        let name = parts[from..].join(r"\");
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(MOST);
    names.truncate(MOST);
    if more > 0 {
        names.push(w.t("и ещё ", "and ") + &more.to_string() + &w.t("", " more"));
    }
    names.join("\n")
}

/// How much stands in every list of the user's history.
fn lists_of(w: Words, c: &regclean::Category, found: &[Found]) -> Vec<crate::Pair> {
    let count = |key: &str| found.iter().filter(|f| f.backup == key).count();
    let name = |key: &str| key.rsplit('\\').next().unwrap_or(key).to_string();
    c.keys.iter().filter(|k| count(k) > 0).map(|k| pair(name(k), w.number(count(k) as u64))).collect()
}

/// `27 декабря, 14:05`
pub fn when(app: &App, time: i64) -> String {
    let t = DateTime::from_timestamp(time, 0).unwrap_or_default().with_timezone(&Local);
    let text = t.format("%Y-%m-%dT%H:%M:%S").to_string();
    format!("{}, {}", day(app.words, &text).unwrap_or_default(), t.format("%H:%M"))
}

fn quarantine_page(app: &App) -> View {
    let w = app.words;
    let sessions = app.lists.sessions.as_deref().unwrap_or_default();
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let shares: Vec<(u64, i32)> =
        sessions.iter().enumerate().map(|(n, s)| (s.bytes, if n == app.chosen { 1 } else { 3 })).collect();
    let (cells, _, _) = field(&shares, columns, 2);
    let keep = KEEP.as_secs() as i64 / 86400;
    let left = |s: &Session| (keep - (Local::now().timestamp() - s.time) / 86400).max(0);
    let days = |n: i64| w.count(n as usize, ["день", "дня", "дней"], ["day", "days"]);
    let mut v = View {
        number: w.size(sessions.iter().map(|s| s.bytes).sum()),
        say: w.t("лежит в карантине", "in quarantine"),
        say_more: w.t("через 30 дней место освобождается само", "after 30 days the space becomes free by itself"),
        cells,
        columns_of_cells: columns,
        columns: vec![
            column(&w.t("Очистка", "Cleaning"), 0.0, false),
            column(&w.t("Освободится", "Free in"), 130.0, false),
            column(&w.t("Размер", "Size"), 90.0, true),
        ],
        chosen: Some(app.chosen),
        empty: w.t("Карантин пуст", "Quarantine is empty"),
        ..View::default()
    };
    v.rows = sessions
        .iter()
        .map(|s| Row {
            cells: list(vec![cell(w.t("через ", "in ") + &days(left(s)), DIM), {
                let (text, tone) = amount(w, s.bytes);
                cell(text, tone)
            }]),
            ..row(when(app, s.time), -1)
        })
        .collect();
    v.pane = sessions.get(app.chosen).map(|s| Pane {
        title: when(app, s.time),
        text: {
            let mut lines = s.what.clone();
            if s.items > lines.len() && !lines.is_empty() {
                lines.push(w.t("и ещё ", "and ") + &w.number((s.items - lines.len()) as u64) + &w.t("", " more"));
            }
            lines.join("\n")
        },
        note: w.t("Файлы можно вернуть туда, где они были.", "The files can go back to where they were."),
        pairs: vec![
            pair(w.t("Файлов и папок", "Files and folders"), w.number(s.items as u64)),
            pair(w.t("Размер", "Size"), w.size(s.bytes)),
            pair(w.t("Освободится через", "Free in"), days(left(s))),
        ],
        acts: vec![
            act("peek", w.t("Показать файлы", "Show the files"), false),
            act("session-back", w.t("Вернуть всё", "Put everything back"), false),
            act("session-delete", w.t("Удалить навсегда", "Delete for good"), false),
        ],
        ..Default::default()
    });
    v
}

fn backups_page(app: &App) -> View {
    let w = app.words;
    let backups = app.lists.backups.as_deref().unwrap_or_default();
    let mut v = View {
        number: backups.len().to_string(),
        say: w
            .count(backups.len(), ["копия", "копии", "копий"], ["backup", "backups"])
            .split_once('\u{a0}')
            .map(|(_, s)| s.to_string())
            .unwrap_or_default(),
        say_more: w.t("Sweep делает их сам перед каждым изменением", "Sweep makes them before every change"),
        columns: vec![column(&w.t("Копия", "Backup"), 0.0, false), column(&w.t("Веток", "Keys"), 80.0, true)],
        columns_of_cells: backups.len().max(22),
        cells: lights(backups.iter().map(|_| true), 0),
        framed: Some(app.chosen),
        chosen: Some(app.chosen),
        empty: w.t("Копий пока нет", "No backups yet"),
        ..View::default()
    };
    v.rows = backups
        .iter()
        .map(|b| Row { cells: list(vec![cell(w.number(b.files as u64), DIM)]), ..row(when(app, b.time), -1) })
        .collect();
    v.pane = backups.get(app.chosen).map(|b| Pane {
        title: when(app, b.time),
        text: w.t("Записи реестра, которые Sweep убрал в этот раз.", "Registry entries Sweep removed that time."),
        acts: vec![act("backup-back", w.t("Вернуть в реестр", "Return to the registry"), false)],
        ..Default::default()
    });
    v
}

/// The row of the settings with what is never touched.
const KEPT: usize = 9;
/// What the cross of the window does.
const CLOSE: usize = 8;

fn settings_page(app: &App) -> View {
    let w = app.words;
    let s = &app.settings;
    let mut v = View {
        columns: vec![column("", 0.0, false), column("", 110.0, true)],
        columns_of_cells: 1,
        flips: true,
        chosen: Some(app.chosen),
        remark: format!("Sweep {}", sweep_core::VERSION),
        ..View::default()
    };
    let rows = [
        (w.t("Язык", "Language"), None),
        (w.t("Оформление", "Look"), None),
        (w.t("Объёмная карта на «Обзоре»", "Raised map on the Overview"), Some(!app.map.flat)),
        (w.t("Освобождать карантин через 30 дней", "Free the quarantine after 30 days"), Some(s.auto_purge)),
        (
            w.t("Точка восстановления перед большими изменениями", "A restore point before big changes"),
            Some(s.restore_point),
        ),
        (w.t("Чистить мусор раз в неделю", "Clean junk once a week"), Some(app.lists.weekly)),
        (
            w.t("Искать обновления программ раз в день", "Look for program updates once a day"),
            Some(s.prog_updates.auto),
        ),
        (
            w.t("Сообщать о новых версиях Sweep", "Tell about new versions of Sweep"),
            Some(s.update_mode != UpdateMode::Off),
        ),
        (w.t("При закрытии окна", "When the window is closed"), None),
        (w.t("Никогда не трогать", "Never touch"), None),
        (w.t("О программе", "About"), None),
    ];
    let hints = [
        w.t("Язык всей программы.", "The language of the whole program."),
        w.t("Чёрное или белое. Стекло меню берёт обои вашего рабочего стола, своего фона у Sweep нет.",
            "Black or white. The glass of the menu takes the wallpaper of your desktop, Sweep has no background of its own."),
        w.t("Каждая ячейка это одинаковый объём файлов. Без объёма карта рисуется простой сеткой.",
            "Every block is the same amount of files. Switched off, the map is a plain grid."),
        w.t("Всё, что Sweep убирает, 30 дней лежит в карантине. Потом место освобождается само. Если выключить, файлы будут лежать, пока вы не удалите их сами.",
            "Everything Sweep removes stays in quarantine for 30 days, then the space becomes free. Switched off, the files stay until you delete them."),
        w.t("Перед очисткой реестра и отключением всей слежки Windows запоминает своё состояние. Не чаще раза в сутки.",
            "Windows saves its state before the registry is cleaned or all tracking is switched off. Once a day at most."),
        w.t("По воскресеньям в 12:00, без окна, с теми же галочками, что в «Мусоре». Корзину сама не трогает, файлы идут в карантин.",
            "Sundays at 12:00, without a window, with the ticks of the Junk page. The Recycle Bin is left alone, files go to quarantine."),
        w.t("Когда Sweep открыт, он раз в день спрашивает каталог winget. Что обновлять, решаете вы.",
            "While Sweep is open, it asks the winget catalogue once a day. You decide what to update."),
        w.t("Когда вы открываете Sweep, он спрашивает у GitHub, нет ли новой версии, а если остаётся открытым, то раз в день. О новой говорит уведомление Windows. Скачивает и ставит только когда вы нажмёте.",
            "When you open Sweep, it asks GitHub for a new version, and once a day while it stays open. A notification of Windows tells about a new one. It is downloaded and installed only when you press the button."),
        w.t("Sweep может остаться значком возле часов: окно открывается сразу, а о новой версии и о конце долгой работы скажет уведомление. Сам по себе он там ничего не чистит. Alt+F4 и «Закрыть Sweep» в меню значка закрывают программу совсем.",
            "Sweep can stay as an icon next to the clock: the window opens at once, and a notification tells about a new version and the end of long work. It cleans nothing there by itself. Alt+F4 and Quit Sweep in the menu of the icon close the program for good."),
        w.t("Папки и файлы, в которые Sweep не заглядывает и из которых ничего не берёт, что бы ни говорили правила. Добавить можно здесь и прямо из списка найденных файлов.",
            "Folders and files that Sweep does not look into and takes nothing from, whatever the rules say. Add them here, or right from the list of files that were found."),
        String::new(),
    ];
    let mark = |s: String, tone| list(vec![cell(s, tone)]);
    v.rows = rows
        .into_iter()
        .enumerate()
        .map(|(n, (name, on))| {
            let cells = match (n, on) {
                (0, _) => mark(w.t("Русский", "English"), LINK),
                (1, _) => mark(if App::is_light(s) { w.t("Белое", "White") } else { w.t("Чёрное", "Black") }, LINK),
                (_, Some(on)) => list(vec![state(w, on)]),
                (CLOSE, _) => mark(
                    match s.close_action {
                        CloseAction::Ask => w.t("Спрашивать", "Ask"),
                        CloseAction::Tray => w.t("В трей", "To the tray"),
                        CloseAction::Quit => w.t("Закрывать", "Quit"),
                    },
                    LINK,
                ),
                (KEPT, _) if s.keep.is_empty() => mark(w.t("Добавить", "Add"), LINK),
                (KEPT, _) => mark(s.keep.len().to_string(), LINK),
                _ => mark(sweep_core::VERSION.into(), DIM),
            };
            Row { cells, ..row(name, on.map_or(-1, i32::from)) }
        })
        .collect();
    v.pane = hints.get(app.chosen).map(|text| Pane {
        title: v.rows[app.chosen].name.to_string(),
        text: text.clone(),
        acts: match app.chosen {
            0 => vec![act("language", "English / Русский".into(), false)],
            1 => vec![act("black", w.t("Чёрное", "Black"), false), act("white", w.t("Белое", "White"), false)],
            2..=7 => vec![act(
                "flip",
                if v.rows[app.chosen].flip == 1 {
                    w.t("Выключить", "Switch off")
                } else {
                    w.t("Включить", "Switch on")
                },
                false,
            )],
            CLOSE => vec![
                act("close-tray", w.t("Сворачивать в трей", "Keep it next to the clock"), false),
                act("close-quit", w.t("Закрывать", "Quit"), false),
                act("close-ask", w.t("Спрашивать", "Ask every time"), false),
            ],
            KEPT => vec![act("peek", w.t("Открыть список", "Open the list"), false)],
            _ => Vec::new(),
        },
        ..Pane::default()
    });
    if app.chosen == own::ABOUT {
        v.pane = Some(own::pane(app));
    }
    v
}

fn history_page(app: &App) -> View {
    let w = app.words;
    let rows = app.lists.history.as_deref().unwrap_or_default();
    let cleanings = rows.iter().filter(|e| matches!(e.kind.as_str(), "clean" | "found" | "drives" | "uninstall"));
    let freed: f64 = cleanings.filter_map(|e| e.freed).sum();
    let mut v = View {
        number: w.size(freed as u64),
        say: w.t("очищено за всё время", "cleaned in all"),
        say_more: w.count(rows.len(), ["действие", "действия", "действий"], ["action", "actions"]),
        columns: vec![
            column(&w.t("Что сделано", "What was done"), 0.0, false),
            column(&w.t("Когда", "When"), 170.0, true),
        ],
        columns_of_cells: 1,
        chosen: Some(app.chosen),
        tools: if rows.is_empty() {
            Vec::new()
        } else {
            vec![tool("history-clear", icons::TRASH_2, w.t("Очистить список", "Clear the list"), app.lists.idle())]
        },
        empty: w.t("Пока ничего не делали", "Nothing done yet"),
        remark: w.t("Список хранится только на этом компьютере", "The list stays on this PC"),
        ..View::default()
    };
    let time =
        |e: &Entry| day(w, &e.t).map(|d| format!("{d}, {}", e.t.get(11..16).unwrap_or_default())).unwrap_or_default();
    v.rows = rows
        .iter()
        .map(|e| {
            let (text, icon) = said(app, e);
            Row { icon: icon.into(), cells: list(vec![cell(time(e), DIM)]), ..row(text, -1) }
        })
        .collect();
    v.pane = rows.get(app.chosen).map(|e| {
        let is_here = |name: &String| !e.session.is_empty() && *name == e.session;
        let mut acts = Vec::new();
        if app.lists.sessions.iter().flatten().any(|s| is_here(&s.name)) {
            acts.push(act("history-files", w.t("Вернуть файлы", "Put the files back"), false));
        }
        if app.lists.backups.iter().flatten().any(|b| is_here(&b.session)) {
            acts.push(act("history-keys", w.t("Вернуть записи реестра", "Return the registry entries"), false));
        }
        let note = match e.kind.as_str() {
            _ if !acts.is_empty() => w.t("Это ещё можно вернуть.", "This can still be taken back."),
            "clean" | "found" | "drives" => w.t(
                "Файлов в карантине уже нет: их вернули или место освобождено.",
                "The files are not in quarantine any more: they went back or the space was freed.",
            ),
            "privacy" => w.t("Изменить можно в разделе «Слежка и реклама».", "Change it on the Tracking and ads page."),
            "startup" => w.t("Изменить можно в разделе «Запуск Windows».", "Change it on the Windows start page."),
            "service" => w.t("Изменить можно в разделе «Система».", "Change it on the System page."),
            _ => String::new(),
        };
        let pairs = e.names.iter().map(|n| pair(n.clone(), String::new())).collect();
        Pane { title: said(app, e).0, text: time(e), pairs, note, acts, ..Pane::default() }
    });
    v
}

/// One line of the history in words.
fn said(app: &App, e: &Entry) -> (String, &'static str) {
    let w = app.words;
    let (n, size) = (e.n.unwrap_or(0).max(0), w.size(e.freed.unwrap_or(0.0) as u64));
    let on = e.on == Some(true);
    let switched = |ru: &'static str, en: &'static str| {
        let how = if on { w.t("включено", "switched on") } else { w.t("отключено", "switched off") };
        format!("{} {}, {how}", w.t(ru, en), w.quoted(&e.what))
    };
    match e.kind.as_str() {
        "clean" => (w.t("Очистка мусора, ", "Junk cleaned, ") + &size, icons::TRASH_2),
        "found" => (w.t("Очистка с обзора, ", "Cleaned from the overview, ") + &size, icons::TRASH_2),
        "drives" => (w.t("Очистка дисков, ", "Drives cleaned, ") + &size, icons::HARD_DRIVE),
        "registry" => {
            (w.t("Очистка реестра, записей: ", "Registry cleaned, entries: ") + &n.to_string(), icons::DATABASE)
        }
        "updates" => (w.t("Обновлено программ: ", "Programs updated: ") + &n.to_string(), icons::CIRCLE_ARROW_UP),
        "install" => (w.t("Установлено программ: ", "Programs installed: ") + &n.to_string(), icons::DOWNLOAD),
        "uninstall" if e.n.is_some() => {
            (w.t("Убраны остатки: ", "Leftovers cleared: ") + &e.what + ", " + &size, icons::FOLDER_X)
        }
        "uninstall" => (w.t("Удалена программа ", "Program removed: ") + &e.what, icons::BOX),
        "privacy" => {
            let name = privacy::item(&e.what).map(|i| w.of(&i.name).to_string());
            let how = if on {
                w.t("отключено", "switched off")
            } else {
                w.t("включено обратно", "switched back on")
            };
            let what = name.unwrap_or_else(|| w.count(n as usize, ["пункт", "пункта", "пунктов"], ["item", "items"]));
            (format!("{}: {what}, {how}", w.t("Слежка", "Tracking")), icons::EYE_OFF)
        }
        "startup" => (switched("Автозагрузка:", "Startup:"), icons::POWER),
        "service" => (switched("Служба", "Service"), icons::COG),
        "restored" => (w.t("Возвращено из карантина: ", "Returned from quarantine: ") + &n.to_string(), icons::ARCHIVE),
        "regrestored" => {
            (w.t("Возвращено в реестр: ", "Returned to the registry: ") + &n.to_string(), icons::ARCHIVE_RESTORE)
        }
        other => (other.to_string(), icons::HISTORY),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_its_row_under_its_group() {
        let rows = privacy_rows();
        assert_eq!(rows.iter().flatten().count(), ITEMS.len());
        assert_eq!(rows.iter().filter(|r| r.is_none()).count(), 3);
        assert_eq!(rows[0], None);
    }
}
