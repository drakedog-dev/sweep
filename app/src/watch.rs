//! Guard: what the user switched off stays off. Windows brings things back with its large updates; Guard looks after
//! sign-in and once a day, and says so or puts them back by itself.

use chrono::{Days, Local};
use sweep_core::{apps, privacy};

use crate::lists::row;
use crate::pages::{BlockOf, DIM, GOOD, Pane, View, WARN, act, cell, column, day, pair, quiet, tool};
use crate::pc::programs::Watch;
use crate::state::{App, Tab, later, list};
use crate::words::{Lang, Words};
use crate::{Mark, Row, Toggle, icons};

const DAYS: usize = 14;

impl App {
    pub fn watch_act(&mut self, id: &str) -> bool {
        let w = self.words;
        match id {
            "guard-check" => self.work(None, move |pc| {
                let back = pc.guard(true).back.count();
                Some(if back == 0 {
                    w.t("Windows ничего не возвращала", "Windows has brought nothing back")
                } else {
                    w.t("Windows вернула: ", "Windows brought back: ") + &back.to_string()
                })
            }),
            "guard-on" => self.toggle_guard(0),
            "guard-fix" => self.work(None, move |pc| {
                let failed = pc.guard_fix();
                Some(if failed == 0 {
                    w.t("Всё снова так, как вы выбрали", "Everything is the way you chose it")
                } else {
                    w.t("Не удалось вернуть: ", "Could not put back: ") + &failed.to_string()
                })
            }),
            "guard-leave" => self.work(None, move |pc| {
                pc.guard_leave();
                Some(w.t(
                    "Остаётся как есть, Страж больше не напомнит",
                    "It stays the way it is, Guard will not remind you",
                ))
            }),
            "to-privacy" => self.go("privacy"),
            _ => return false,
        }
        true
    }

    /// The switches in the pane.
    pub fn toggle_guard(&mut self, n: usize) {
        let Some(watch) = &self.watch else { return };
        let (w, state) = (self.words, watch.state.clone());
        self.work(None, move |pc| match n {
            0 => pc.set_guard(!state.enabled).err().map(|e| {
                w.t("Windows не дала создать задание: ", "Windows refused the scheduled task: ") + &e.to_string()
            }),
            _ => {
                pc.set_guard_auto(!state.auto);
                None
            }
        });
    }
}

/// What Guard keeps an eye on: its name, whether it has come back, and what that means for it.
fn protected(w: Words, watch: &Watch) -> Vec<(String, bool, String)> {
    let settings = watch.state.privacy.iter().flatten().filter_map(|id| privacy::item(id));
    let settings = settings.map(|i| {
        let back = watch.back.privacy.iter().any(|b| b == i.id);
        (w.of(&i.name).to_string(), back, w.t("снова включено", "on again"))
    });
    let removed = watch.state.apps.iter().filter_map(|id| apps::app(id));
    let removed = removed.map(|a| {
        let back = watch.back.apps.iter().any(|b| b == a.id);
        (a.name.to_string(), back, w.t("снова установлено", "installed again"))
    });
    let mut out: Vec<(String, bool, String)> = settings.chain(removed).collect();
    out.sort_by_key(|(_, back, _)| !back);
    out
}

/// Two cells for each of the last two weeks: nothing changed, something came back, or Guard did not look.
fn looks(watch: &Watch) -> Vec<BlockOf> {
    let today = Local::now().date_naive();
    (0..DAYS)
        .rev()
        .map(|ago| {
            let day = (today - Days::new(ago as u64)).format("%Y-%m-%d").to_string();
            let mut cells: Vec<i32> = watch
                .state
                .looks
                .iter()
                .filter(|l| l.t.starts_with(&day))
                .take(2)
                .map(|l| if l.back > 0 { 10 } else { 1 })
                .collect();
            cells.reverse();
            cells.resize(2, 0);
            BlockOf { cells, ..BlockOf::default() }
        })
        .collect()
}

pub fn page(app: &App) -> View {
    let w = app.words;
    let idle = app.lists.idle();
    let mut v = View {
        corner: w.t("Последние 14 дней", "The last 14 days"),
        columns: vec![
            column(&w.t("Под защитой", "Protected"), 0.0, false),
            column(&w.t("Результат", "Result"), 236.0, true),
        ],
        block_columns: 2,
        block_lines: 1,
        number: "0".into(),
        say: w.t("Страж", "Guard"),
        say_more: w.t("смотрю, всё ли на месте", "looking whether everything is in place"),
        empty: w.t("Читаю настройки Windows", "Reading the settings of Windows"),
        ..View::default()
    };
    let Some(watch) = &app.watch else { return v };
    let state = &watch.state;
    let items = protected(w, watch);
    let back = items.iter().filter(|(_, back, _)| *back).count();
    v.blocks = looks(watch);
    let day_of = |ago: u64| day(w, &(Local::now() - Days::new(ago)).format("%Y-%m-%dT%H:%M:%S").to_string());
    v.marks = vec![
        Mark { note: day_of(DAYS as u64 - 1).unwrap_or_default().into(), ..Mark::default() },
        Mark { note: w.t("Без изменений", "No changes").into(), at: 0.34, kind: 1, ..Mark::default() },
        Mark {
            note: w.t("Windows вернула своё", "Windows changed something").into(),
            at: 0.54,
            kind: 10,
            ..Mark::default()
        },
        Mark { note: w.t("Сегодня", "Today").into(), at: 1.0, ..Mark::default() },
    ];
    v.number = (items.len() - back).to_string();
    v.number_tail = format!("{} {}", w.t("из", "of"), items.len());
    if state.enabled && idle {
        v.tools.push(tool("guard-check", icons::REFRESH_CW, w.t("Проверить сейчас", "Check now"), true));
    }
    if back > 0 {
        v.say = w.t("Windows вернула своё", "Windows changed things back");
        v.say_more = w.t("вы это отключали", "you had switched this off");
        v.acts = vec![
            quiet("guard-leave", w.t("Оставить так", "Leave it"), ""),
            act("guard-fix", w.t("Вернуть как было", "Put it back"), idle),
        ];
    } else if items.is_empty() {
        v.number_tail = String::new();
        v.say = w.t("Пока нечего охранять", "Nothing to protect yet");
        v.say_more =
            w.t("отключите слежку, и Страж будет за ней следить", "switch tracking off, and Guard keeps it off");
        v.acts = vec![act("to-privacy", w.t("Слежка и реклама", "Tracking and ads"), true)];
    } else if !state.enabled {
        v.say = w.t("Страж выключен", "Guard is off");
        v.say_more = w.t("ваш выбор сохранён, но никто за ним не следит", "your choice is kept, but nobody watches it");
        v.acts = vec![act("guard-on", w.t("Включить Стража", "Switch Guard on"), idle)];
    } else {
        v.say = w.t("Всё на месте", "Everything is in place");
        v.say_more = match when(w, &state.last_run) {
            Some(time) => w.t("проверено ", "checked ") + &time,
            None => w.t("первая проверка после входа в Windows", "the first look comes after sign-in"),
        };
    }
    v.rows = items
        .iter()
        .map(|(name, back, what)| {
            let (text, tone) = if *back {
                (what.clone(), WARN)
            } else if state.enabled {
                (w.t("без изменений", "no changes"), GOOD)
            } else {
                (w.t("без проверки", "not watched"), DIM)
            };
            Row { cells: list(vec![cell(text, tone)]), ..row(name.clone(), -1) }
        })
        .collect();
    v.empty = w.t(
        "Здесь будет всё, что вы отключили в «Слежке и рекламе» и удалили во «Встроенных»",
        "What you switch off on the Tracking page and remove on the Built-in page appears here",
    );
    if !state.events.is_empty() {
        let head = row(w.t("Что возвращала Windows", "What Windows brought back"), -1);
        v.rows.push(Row { head: true, ..head });
        for e in state.events.iter().take(10) {
            let names: Vec<String> = e
                .drift
                .privacy
                .iter()
                .filter_map(|id| privacy::item(id))
                .map(|i| w.of(&i.name).to_string())
                .chain(e.drift.apps.iter().filter_map(|id| apps::app(id)).map(|a| a.name.to_string()))
                .collect();
            let how = if e.fixed { w.t(", возвращено", ", put back") } else { String::new() };
            let time = when(w, &e.t).unwrap_or_default() + &how;
            v.rows.push(Row { cells: list(vec![cell(time, DIM)]), ..row(names.join(", "), -1) });
        }
    }
    v.facts = vec![pair(
        String::new(),
        match (state.enabled, state.auto) {
            (false, _) => w.t("Страж выключен", "Guard is off"),
            (true, false) => w.t("Страж включён, только сообщает", "Guard is on and only tells you"),
            (true, true) => w.t("Страж включён и возвращает сам", "Guard is on and puts things back"),
        },
    )];
    v.remark = if state.enabled {
        w.t("Проверяет после входа и каждый день в 12:00", "Looks after sign-in and every day at 12:00")
    } else {
        String::new()
    };
    v.pane = Some(Pane {
        toggles: vec![
            Toggle {
                title: w.t("Страж", "Guard").into(),
                text: w
                    .t(
                        "Проверяет через три минуты после входа в Windows и раз в день. Если что-то вернулось, придёт уведомление.",
                        "Looks three minutes after sign-in and once a day. If something came back, you get a notification.",
                    )
                    .into(),
                on: state.enabled,
                enabled: idle,
            },
            Toggle {
                title: w.t("Возвращать без вопросов", "Put back without asking").into(),
                text: w
                    .t(
                        "Сразу отключает то, что включила Windows, и сообщает об этом.",
                        "Switches off at once what Windows switched on, and tells you.",
                    )
                    .into(),
                on: state.auto,
                enabled: idle && state.enabled,
            },
        ],
        acts: vec![act("to-privacy", w.t("Слежка и реклама", "Tracking and ads"), false)],
        ..Pane::default()
    });
    v
}

/// `сегодня, 12:00` or `11 декабря, 12:00`.
fn when(w: Words, time: &str) -> Option<String> {
    let clock = time.get(11..16)?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    let name = if time.starts_with(&today) {
        if w.0 == Lang::Ru { "сегодня".into() } else { "today".into() }
    } else {
        day(w, time)?
    };
    Some(format!("{name}, {clock}"))
}

/// What the page shows is read together with the other lists.
impl App {
    pub fn take_watch(&mut self, watch: Watch) {
        self.watch = Some(watch);
    }

    /// A look at the start, so the menu can say when something came back.
    pub fn glance_at_guard(&mut self) {
        let (pc, on) = (self.pc.clone(), self.settings.guard.enabled);
        std::thread::spawn(move || {
            pc.keep_tasks();
            if !on {
                return;
            }
            let watch = pc.guard(false);
            later(move |a| {
                a.watch = Some(watch);
                if a.tab != Tab::Guard {
                    a.show();
                }
            });
        });
    }
}
