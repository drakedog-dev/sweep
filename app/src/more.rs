//! Three more pages: traces of programs that are gone, built-in apps, and what the PC is made of.

use sweep_core::apps;
use sweep_core::pc::{Class, Info, profile};
use sweep_core::tuning::{Effects, Power};
use sweep_core::uninstall::leftovers::Kind;

use crate::Row;
use crate::icons;
use crate::lists::{refused, row, state, working_row};
use crate::pages::{DIM, PLAIN, Pane, View, WARN, act, amount, cell, column, field, tone, tool};
use crate::pc::{Speed, Trace};
use crate::state::{App, Wish, list};
use crate::words::Words;

/// What these pages know and what is ticked on them.
#[derive(Default)]
pub struct More {
    pub gone: Option<Vec<Trace>>,
    pub gone_ticks: Vec<bool>,
    /// Built-in apps that are here, and the file types each of them opens.
    pub builtin: Option<Vec<(&'static str, Vec<String>)>>,
    pub builtin_ticks: Vec<bool>,
    pub info: Option<Info>,
    pub speed: Option<Speed>,
    /// The last removal of traces: its session and what it took.
    pub removed: Option<(String, u64, usize)>,
}

impl More {
    pub fn take_gone(&mut self, mut found: Vec<Trace>) {
        // Where nothing is sure there is nothing to remove
        found.retain(|t| t.items.iter().any(|i| i.exact));
        self.gone_ticks = vec![true; found.len()];
        self.gone = Some(found);
    }

    pub fn take_builtin(&mut self, found: Vec<(&'static str, Vec<String>)>) {
        self.builtin_ticks = vec![false; found.len()];
        self.builtin = Some(found);
    }
}

impl App {
    pub fn tick_more(&mut self, ticks: impl Fn(&mut More) -> &mut Vec<bool>, n: usize) {
        if let Some(t) = ticks(&mut self.more).get_mut(n) {
            *t = !*t;
            self.chosen = n;
            self.show();
        }
    }

    /// Move the ticked traces to quarantine: only what surely belonged to the program.
    pub fn remove_traces(&mut self) {
        let Some(found) = &self.more.gone else { return };
        let ticked: Vec<Trace> =
            found.iter().zip(&self.more.gone_ticks).filter(|(_, t)| **t).map(|(g, _)| g.clone()).collect();
        if ticked.is_empty() {
            return;
        }
        let w = self.words;
        self.long_work(None, false, w.t("убираю в карантин", "moving to quarantine"), move |pc| {
            let (session, bytes, items, failed) = pc.remove_traces(&ticked);
            crate::state::later(move |a| a.more.removed = (items > 0).then_some((session, bytes, items)));
            (failed > 0).then(|| w.t("Не удалось убрать: ", "Could not remove: ") + &failed.to_string())
        });
    }

    pub fn return_traces(&mut self) {
        let Some((session, ..)) = self.more.removed.take() else { return };
        let w = self.words;
        self.work(None, move |pc| {
            let files = pc.restore(&session).map_or(0, |r| r.items);
            let keys = pc.restore_registry(&session);
            Some(format!("{} {}", w.t("Возвращено:", "Returned:"), files + keys))
        });
    }

    pub fn ask_to_remove_apps(&mut self) {
        let w = self.words;
        let ids = self.ticked_apps();
        if ids.is_empty() {
            return;
        }
        let names: Vec<String> = ids.iter().filter_map(|id| apps::app(id)).map(|a| a.name.to_string()).collect();
        let text = format!(
            "{}. {}",
            w.list(&names),
            w.t(
                "В карантин они не попадают. Вернуть можно из Microsoft Store.",
                "They do not go to quarantine. Microsoft Store has them if you need them again."
            )
        );
        self.ask(
            Wish::RemoveApps,
            w.t("Удалить эти приложения?", "Remove these apps?"),
            text,
            w.t("Удалить", "Remove"),
        );
    }

    pub fn set_speed(&mut self, n: usize) {
        let (w, Some(now)) = (self.words, self.more.speed) else { return };
        self.chosen = n;
        match n {
            0 => {
                let to = if now.effects == Effects::Fast { Effects::Balanced } else { Effects::Fast };
                self.work(Some(n), move |pc| {
                    pc.set_effects(to).err().map(|e| refused(w.0, &w.t("Визуальные эффекты", "Visual effects"), &e))
                });
            }
            1 => {
                let to = if now.power == Power::High { Power::Balanced } else { Power::High };
                self.work(Some(n), move |pc| {
                    pc.set_power(to).err().map(|e| refused(w.0, &w.t("Электропитание", "Power plan"), &e))
                });
            }
            _ => {}
        }
    }

    /// Everything that suits this PC, in one step.
    pub fn ask_to_recommend(&mut self) {
        let Some(info) = &self.more.info else { return };
        let (w, class) = (self.words, profile(info).class);
        let mut text =
            w.t("Sweep отключит слежку и рекламу Windows", "Sweep switches off the tracking and ads of Windows");
        text += &match class {
            Class::Strong => String::new(),
            Class::Mid => w.t(" и лишние службы", " and needless services"),
            Class::Weak => w.t(", лишние службы и анимацию окон", ", needless services and window animations"),
        };
        text += &w.t(
            ". Сначала Windows сделает точку восстановления. Каждый пункт можно включить обратно в его разделе.",
            ". Windows makes a restore point first. Everything can be switched back on its page.",
        );
        let title = w.t("Настроить Windows для этого компьютера?", "Set Windows up for this PC?");
        self.ask(Wish::Recommend(class), title, text, w.t("Настроить", "Set up"));
    }

    pub fn recommend(&mut self, class: Class) {
        let w = self.words;
        self.long_work(
            None,
            true,
            w.t("меняю настройки Windows", "changing the settings of Windows"),
            move |pc| {
                let left = pc.apply_recommendations(class);
                Some(if left.is_empty() {
                    w.t("Готово: всё лишнее отключено", "Done: everything needless is off")
                } else {
                    w.t("Готово, но не поддались пункты слежки: ", "Done, but some tracking items stayed on: ")
                        + &left.len().to_string()
                })
            },
        );
    }

    pub fn free_memory(&mut self) {
        let w = self.words;
        self.work(Some(2), move |pc| {
            let more = pc.free_memory();
            Some(if more > 1 << 20 {
                w.t("Свободной памяти стало больше на ", "More free memory: ") + &w.size(more)
            } else {
                w.t("Лишней памяти программы не держат", "Programs hold no spare memory")
            })
        });
    }

    pub fn optimize_drives(&mut self) {
        let w = self.words;
        self.work(Some(3), move |pc| {
            let done: Vec<String> = pc.optimize_drives().iter().map(|l| format!("{l}:")).collect();
            Some(if done.is_empty() {
                w.t("Windows не дала оптимизировать диски", "Windows did not optimise the drives")
            } else {
                w.t("Диски оптимизированы: ", "Drives optimised: ") + &w.list(&done)
            })
        });
    }

    fn ticked_apps(&self) -> Vec<&'static str> {
        let here = self.more.builtin.iter().flatten().zip(&self.more.builtin_ticks);
        here.filter(|(_, t)| **t).map(|((id, _), _)| *id).collect()
    }

    pub fn remove_apps(&mut self) {
        let (w, ids) = (self.words, self.ticked_apps());
        self.long_work(
            None,
            false,
            w.t("Windows удаляет приложения", "Windows is removing the apps"),
            move |pc| {
                let failed: Vec<String> = pc.remove_apps(&ids);
                (!failed.is_empty()).then(|| w.t("Windows не дала удалить: ", "Windows kept: ") + &w.list(&failed))
            },
        );
    }
}

pub fn gone_page(app: &App) -> View {
    let w = app.words;
    let found = app.more.gone.as_deref().unwrap_or_default();
    let bytes = |t: &Trace| t.items.iter().filter(|i| i.exact).map(|i| i.bytes).sum::<u64>();
    let ticked: u64 = found.iter().zip(&app.more.gone_ticks).filter(|(_, t)| **t).map(|(g, _)| bytes(g)).sum();
    let count = app.more.gone_ticks.iter().filter(|t| **t).count();
    let columns = (app.field / 22.6).round().clamp(20.0, 120.0) as usize;
    let mut shares = Vec::new();
    for on in [true, false] {
        for (n, g) in found.iter().enumerate().filter(|(n, _)| app.more.gone_ticks.get(*n) == Some(&on)) {
            shares.push((bytes(g), tone(on, n == app.chosen)));
        }
    }
    let (cells, _, _) = field(&shares, columns, 2);
    let mut v = View {
        number: count.to_string(),
        say: noun(
            w,
            count,
            ["удалённая программа", "удалённые программы", "удалённых программ"],
            ["removed program", "removed programs"],
        ),
        say_more: w.t("оставили папки, ярлыки и записи, ", "left folders, shortcuts and entries, ") + &w.size(ticked),
        cells,
        columns_of_cells: columns,
        columns: vec![
            column(&w.t("Чьи следы", "Whose traces"), 0.0, false),
            column(&w.t("Находок", "Found"), 80.0, true),
            column(&w.t("Размер", "Size"), 90.0, true),
        ],
        chosen: Some(app.chosen),
        remark: w.t("Всё попадёт в карантин на 30 дней", "Everything goes to quarantine for 30 days"),
        empty: if app.more.gone.is_some() {
            w.t("Удалённые программы ничего не оставили", "Removed programs left nothing")
        } else {
            w.t("Ищу следы, это займёт несколько секунд", "Looking for traces, this takes a few seconds")
        },
        ..View::default()
    };
    if found.is_empty() {
        v.say = if app.more.gone.is_some() {
            w.t("следов нет", "no traces")
        } else {
            w.t("ищу следы", "looking for traces")
        };
        v.say_more =
            w.t("папки, ярлыки и записи удалённых программ", "folders, shortcuts and entries of removed programs");
    }
    if let Some((_, bytes, items)) = &app.more.removed {
        v.number = items.to_string();
        v.say = noun(w, *items, ["след убран", "следа убрано", "следов убрано"], ["trace removed", "traces removed"]);
        v.say_more = format!("{}, {}", w.size(*bytes), w.t("в карантине 30 дней", "in quarantine for 30 days"));
        v.acts = vec![act("gone-back", w.t("Вернуть", "Put back"), false)];
    } else if count > 0 {
        v.acts = vec![act("gone-clean", w.t("Убрать", "Remove"), true)];
    }
    v.rows = found
        .iter()
        .enumerate()
        .map(|(n, g)| {
            let (size, tone) = if bytes(g) == 0 { ("".into(), DIM) } else { amount(w, bytes(g)) };
            Row {
                tick: i32::from(app.more.gone_ticks.get(n) == Some(&true)),
                cells: list(vec![cell(g.items.iter().filter(|i| i.exact).count().to_string(), DIM), cell(size, tone)]),
                ..row(g.name.clone(), -1)
            }
        })
        .collect();
    v.pane = found.get(app.chosen).map(|g| {
        let line = |i: &crate::pc::TraceItem| format!("{}: {}", kind(w, i.kind), i.path);
        let sure: Vec<String> = g.items.iter().filter(|i| i.exact).take(8).map(line).collect();
        let unsure = g.items.iter().filter(|i| !i.exact).count();
        Pane {
            title: g.name.clone(),
            text: sure.join("\n"),
            note: if unsure > 0 {
                w.t(
                    "Похоже на следы этой программы, но точно не известно, поэтому не трогаю: ",
                    "Looks like this program's but not surely, so it stays: ",
                ) + &unsure.to_string()
            } else {
                String::new()
            },
            ..Pane::default()
        }
    });
    v
}

pub fn kind(w: Words, k: Kind) -> String {
    match k {
        Kind::Folder => w.t("папка", "folder"),
        Kind::Shortcut => w.t("ярлык", "shortcut"),
        Kind::Key => w.t("реестр", "registry"),
        Kind::Startup => w.t("автозагрузка", "startup"),
        Kind::Task => w.t("задание", "task"),
        Kind::Service => w.t("служба", "service"),
    }
}

/// The noun of a count without its number.
pub fn noun(w: Words, n: usize, ru: [&str; 3], en: [&str; 2]) -> String {
    w.count(n, ru, en).split_once('\u{a0}').map(|(_, s)| s.to_string()).unwrap_or_default()
}

pub fn builtin_page(app: &App) -> View {
    let w = app.words;
    let here = app.more.builtin.as_deref().unwrap_or_default();
    let ticked = app.more.builtin_ticks.iter().filter(|t| **t).count();
    let mut v = View {
        number: here.len().to_string(),
        say: noun(
            w,
            here.len(),
            ["лишнее приложение", "лишних приложения", "лишних приложений"],
            ["needless app", "needless apps"],
        ),
        say_more: w.t("Windows поставила сама, отметьте ненужные", "came with Windows, tick those you do not need"),
        cells: app
            .more
            .builtin_ticks
            .iter()
            .enumerate()
            .map(|(n, t)| if *t { 1 } else { 5 } + i32::from(n == app.chosen))
            .collect(),
        columns_of_cells: here.len().max(24),
        columns: vec![
            column(&w.t("Приложение", "App"), 190.0, false),
            column(&w.t("Что это", "What it is"), 0.0, false),
        ],
        chosen: Some(app.chosen),
        remark: w.t(
            "Калькулятор, Фото и Магазин Sweep не предлагает",
            "Sweep does not offer Calculator, Photos and the Store",
        ),
        empty: if app.more.builtin.is_some() {
            w.t("Лишних приложений нет", "No needless apps")
        } else {
            w.t("Читаю список приложений", "Reading the list of apps")
        },
        ..View::default()
    };
    if ticked > 0 {
        v.acts = vec![act("apps-remove", format!("{} {ticked}", w.t("Удалить", "Remove")), true)];
    }
    v.rows = here
        .iter()
        .enumerate()
        .filter_map(|(n, (id, opens))| {
            let a = apps::app(id)?;
            let note = if opens.is_empty() {
                cell(w.of(&a.hint).into(), DIM)
            } else {
                let types = opens.iter().take(4).cloned().collect::<Vec<_>>().join(" ");
                cell(w.t("открывает у вас ", "opens for you ") + &types, WARN)
            };
            let tick = i32::from(app.more.builtin_ticks.get(n) == Some(&true));
            Some(Row { tick, cells: list(vec![note]), ..row(a.name.into(), -1) })
        })
        .collect();
    v.pane = here.get(app.chosen).and_then(|(id, opens)| {
        let a = apps::app(id)?;
        Some(Pane {
            title: a.name.into(),
            text: w.of(&a.hint).into(),
            note: if opens.is_empty() {
                String::new()
            } else {
                w.t(
                    "Без него Windows снова спросит, чем открывать эти файлы.",
                    "Without it Windows asks again what to open these files with.",
                )
            },
            ..Pane::default()
        })
    });
    v
}

pub fn system_page(app: &App) -> View {
    let w = app.words;
    let mut v = View {
        columns: vec![column("", 230.0, false), column("", 0.0, false)],
        columns_of_cells: 1,
        ..View::default()
    };
    let Some(info) = &app.more.info else {
        v.empty = w.t("Собираю сведения", "Collecting the details");
        return v;
    };
    let p = profile(info);
    v.number = match p.class {
        Class::Weak => w.t("Слабый", "Modest"),
        Class::Mid => w.t("Средний", "Average"),
        Class::Strong => w.t("Мощный", "Fast"),
    };
    v.say = if info.laptop { w.t("ноутбук", "laptop") } else { w.t("компьютер", "PC") };
    v.say_more = format!(
        "{}, {}\u{a0}{}{}",
        w.count(p.threads as usize, ["поток", "потока", "потоков"], ["thread", "threads"]),
        p.ram_gb,
        w.t("ГБ памяти", "GB of memory"),
        if p.ssd { ", SSD" } else { "" }
    );
    if app.lists.idle() {
        v.acts = vec![act("recommend", w.t("Настроить Windows", "Set Windows up"), true)];
    }
    let join = |parts: &[&str]| parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let mut rows: Vec<(&str, String, String)> = vec![
        (icons::LAYOUT_GRID, "Windows".into(), join(&[&info.windows, &info.build])),
        (icons::CPU, w.t("Процессор", "Processor"), info.processor.clone()),
        (icons::BLOCKS, w.t("Ядра и потоки", "Cores and threads"), format!("{} / {}", info.cores, info.threads)),
        (icons::DATABASE, w.t("Память", "Memory"), w.size(info.memory.total)),
    ];
    for m in &info.modules {
        let speed = if m.runs_at > 0 { format!("{} {}", m.runs_at, w.t("МТ/с", "MT/s")) } else { String::new() };
        rows.push((icons::DATABASE, m.slot.clone(), join(&[&w.size(m.bytes), &m.maker, &speed])));
    }
    for g in &info.graphics {
        rows.push((icons::LAYOUT_GRID, w.t("Видеокарта", "Graphics"), g.name.clone()));
    }
    for d in &info.disks {
        let kind = match d.ssd {
            Some(true) => "SSD".into(),
            Some(false) => w.t("жёсткий диск", "hard disk"),
            None => String::new(),
        };
        rows.push((icons::HARD_DRIVE, w.t("Диск", "Disk"), join(&[&d.name, &w.size(d.bytes), d.bus, &kind])));
    }
    rows.push((icons::BOX, w.t("Модель", "Model"), join(&[&info.maker, &info.model])));
    rows.push((icons::BLOCKS, w.t("Материнская плата", "Motherboard"), info.board.clone()));
    rows.push((icons::SETTINGS, "BIOS".into(), info.bios.clone()));
    let (days, hours) = (info.uptime / 86400, info.uptime % 86400 / 3600);
    let up = format!(
        "{}, {}",
        w.count(days as usize, ["день", "дня", "дней"], ["day", "days"]),
        w.count(hours as usize, ["час", "часа", "часов"], ["hour", "hours"])
    );
    rows.push((icons::TIMER, w.t("Без перезагрузки", "Since the restart"), up));
    let all: Vec<String> = rows.iter().map(|(_, name, value)| format!("{name}: {value}")).collect();
    v.tools = vec![tool("copy", icons::COPY, w.t("Скопировать", "Copy"), true)];
    v.rows = rows
        .into_iter()
        .filter(|(_, _, value)| !value.is_empty())
        .map(|(icon, name, value)| Row { icon: icon.into(), cells: list(vec![cell(value, PLAIN)]), ..row(name, -1) })
        .collect();
    v.copy = all.join("\r\n");
    v
}

pub fn speed_page(app: &App) -> View {
    let w = app.words;
    let mut v = View {
        columns: vec![column("", 0.0, false), column("", 130.0, true)],
        columns_of_cells: 40,
        flips: true,
        chosen: Some(app.chosen),
        ..View::default()
    };
    let Some(s) = app.more.speed else { return v };
    v.number = w.size(s.memory.free);
    v.say = w.t("памяти свободно", "of memory is free");
    v.say_more = format!("{} {}", w.t("всего", "of"), w.size(s.memory.total));
    let free = 80 - (s.memory.used_percent() as usize * 80).div_ceil(100).min(80);
    // Column after column: bright is what the number says, the free memory
    v.cells = (0..80).map(|i| if (i % 40) * 2 + i / 40 < free { 1 } else { 5 }).collect();
    let busy = working_row(app);
    if busy.is_none() {
        v.acts = vec![act("memory", w.t("Освободить память", "Free the memory"), true)];
    }
    let working = |n: usize| busy == Some(n);
    let flip = |n: usize, name: String, on: bool| Row {
        busy: working(n),
        cells: list(vec![state(w, on)]),
        ..row(name, i32::from(on))
    };
    let once = |n: usize, name: String| Row {
        cells: list(vec![cell(if working(n) { w.t("выполняется", "working") } else { String::new() }, DIM)]),
        ..row(name, -1)
    };
    v.rows = vec![
        flip(0, w.t("Меньше анимации и прозрачности", "Less animation and transparency"), s.effects == Effects::Fast),
        flip(1, w.t("Электропитание на полную мощность", "Full power"), s.power == Power::High),
        once(2, w.t("Освободить оперативную память", "Free the memory")),
        once(3, w.t("Оптимизировать диски", "Optimise the drives")),
    ];
    let hints = [
        w.t("Окна открываются без анимации, теней и прозрачности. На слабом компьютере это заметно, на мощном почти нет.",
            "Windows open without animation, shadows and transparency. Noticeable on a modest PC, hardly on a fast one."),
        w.t("Процессор не сбавляет частоту. Подходит для настольного компьютера, ноутбук будет быстрее разряжаться.",
            "The processor does not slow down. For a desktop PC; a laptop's battery empties faster."),
        w.t("Просит все программы отдать память, которую они держат про запас.", "Asks every program to give back the memory it keeps in reserve."),
        w.t("TRIM для SSD, дефрагментация для жёсткого диска. То же раз в неделю делает сама Windows. Может занять несколько минут.",
            "TRIM for an SSD, defragmentation for a hard disk. Windows does the same once a week. It may take a few minutes."),
    ];
    v.pane = hints.get(app.chosen).map(|text| Pane {
        title: v.rows[app.chosen].name.to_string(),
        text: text.clone(),
        acts: match app.chosen {
            _ if busy.is_some() => Vec::new(),
            2 => vec![act("memory", w.t("Освободить", "Free"), false)],
            3 => vec![act("optimize", w.t("Оптимизировать", "Optimise"), false)],
            n if v.rows[n].flip == 1 => vec![act("flip", w.t("Выключить", "Switch off"), false)],
            _ => vec![act("flip", w.t("Включить", "Switch on"), false)],
        },
        ..Pane::default()
    });
    v
}
