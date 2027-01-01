//! Sweep's own new versions: a question to GitHub, a notification, and the update when the user wants it.

use std::sync::Arc;

use sweep_core::release::{Release, Trouble, is_newer};
use sweep_core::settings::{self, UpdateMode};
use sweep_core::{Job, Text, VERSION};

use crate::pages::{Pane, act, pair};
use crate::state::{App, Tab, later};
use crate::words::Words;

/// The row of the settings that tells about the program itself.
pub const ABOUT: usize = 10;

/// What is new in the version at hand, for people who use it. The whole list is in `CHANGELOG.md`.
const NEWS: (&str, [Text; 5]) = (
    "2.3",
    [
        Text::new(
            "В папках игр и программ мусор больше не ищется, где бы они ни стояли.",
            "Folders of games and programs are not searched for junk, wherever they are.",
        ),
        Text::new(
            "Сохранения и моды удалённой игры видны в списке, но не отмечены.",
            "Saves and mods of a removed game are in the list, but not ticked.",
        ),
        Text::new(
            "Игру из Steam и других лаунчеров Sweep удаляет через них и ждёт, пока она исчезнет.",
            "Steam and other launchers remove their games themselves, and Sweep waits until the game is gone.",
        ),
        Text::new(
            "Службы Xbox остаются включёнными: они нужны геймпаду, Game Pass и Minecraft. Проверьте их в разделе «Система», «Службы».",
            "The services of Xbox stay on: controllers, Game Pass and Minecraft need them. Have a look at them under System, Services.",
        ),
        Text::new(
            "Поиск по разделам (Ctrl+K) понимает оба языка и буквы в чужой раскладке.",
            "The search over all pages (Ctrl+K) understands both languages and the wrong keyboard layout.",
        ),
    ],
);

#[derive(Default)]
pub enum Own {
    #[default]
    Unknown,
    Asking,
    /// This is the newest one.
    Newest,
    New(Release),
    Loading(Release, f32),
    /// The installer is starting, Sweep closes.
    Starting,
    Failed(Trouble, Option<Release>),
}

impl Own {
    pub fn new_version(&self) -> Option<&Release> {
        match self {
            Self::New(r) | Self::Loading(r, _) | Self::Failed(_, Some(r)) => Some(r),
            _ => None,
        }
    }
}

impl App {
    /// When Sweep opens, and once a day while it stays open, unless it is switched off in the settings.
    pub fn ask_for_new_version(&mut self, opening: bool) {
        let told = &self.settings.told_version;
        // A new version that is known already is not forgotten between two starts
        let known = opening && is_newer(told, VERSION) && *told != self.settings.skip_version;
        let due =
            known || self.ask_again || settings::is_older(&self.settings.last_self_check, if opening { 1 } else { 24 });
        if due && self.settings.update_mode != UpdateMode::Off && !self.needs_terms() {
            self.check_own(false);
        }
    }

    fn check_own(&mut self, by_hand: bool) {
        if matches!(self.own, Own::Asking | Own::Loading(..) | Own::Starting) {
            return;
        }
        // Nobody asked: what is known already stays on the screen meanwhile
        if by_hand || self.own.new_version().is_none() {
            self.own = Own::Asking;
        }
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let found = pc.latest_release();
            later(move |a| a.take_release(found, by_hand));
        });
    }

    fn take_release(&mut self, found: Result<Release, Trouble>, by_hand: bool) {
        // The update may have been started from what was known before
        if matches!(self.own, Own::Loading(..) | Own::Starting) {
            return;
        }
        self.ask_again = found.is_err();
        if found.is_ok() {
            self.settings.last_self_check = settings::now();
        }
        self.own = match found {
            Ok(r) if !r.is_newer() => Own::Newest,
            Ok(r) if !by_hand && r.version == self.settings.skip_version => Own::Unknown,
            Ok(r) => {
                if !by_hand {
                    self.tell_new_version(&r.version);
                }
                Own::New(r)
            }
            Err(e) if by_hand => Own::Failed(e, None),
            // Nobody asked: no reason to complain
            Err(_) if self.own.new_version().is_some() => std::mem::take(&mut self.own),
            Err(_) => Own::Unknown,
        };
        if !self.ask_again {
            self.pc.save(&self.settings);
        }
        self.show();
    }

    /// A notification, once a day at most for the same version.
    fn tell_new_version(&mut self, version: &str) {
        if self.settings.told_version == version && !settings::is_older(&self.settings.told_at, 24) {
            return;
        }
        self.settings.told_version = version.into();
        self.settings.told_at = settings::now();
        let w = self.words;
        self.say(
            "new-version",
            &(w.t("Вышла новая версия Sweep ", "A new version is out: Sweep ") + version),
            &w.t("Нажмите, чтобы посмотреть, что нового, и обновить.", "Press to see what is new and to update."),
        );
    }

    /// The first start after an update.
    pub fn tell_what_is_new(&mut self) {
        let before = std::mem::replace(&mut self.settings.ran_version, VERSION.into());
        if before == VERSION {
            return;
        }
        self.pc.save(&self.settings);
        // Versions before 2.3 did not write down which one they are
        let updated = if before.is_empty() { self.settings.terms_accepted > 0 } else { is_newer(VERSION, &before) };
        if updated && !self.needs_terms() {
            let w = self.words;
            self.say(
                "new-version",
                &(w.t("Sweep обновлён до ", "Sweep was updated to ") + VERSION),
                &w.t("Нажмите, чтобы узнать, что нового.", "Press to see what is new."),
            );
        }
    }

    /// The line in the menu leads to the place where the new version is described.
    pub fn show_new_version(&mut self) {
        self.hush();
        self.go("settings");
        self.chosen = ABOUT;
        self.show();
    }

    pub fn own_act(&mut self, id: &str) -> bool {
        match id {
            "own-check" => self.check_own(true),
            "own-skip" => {
                self.hush();
                if let Some(r) = self.own.new_version() {
                    self.settings.skip_version.clone_from(&r.version);
                    self.pc.save(&self.settings);
                    self.own = Own::Unknown;
                }
            }
            "own-update" => self.update_own(),
            "own-page" => self.pc.open("https://github.com/drakedog-dev/sweep"),
            "own-folder" => self.pc.open_data_folder(),
            _ => return false,
        }
        self.show();
        true
    }

    fn update_own(&mut self) {
        let Some(release) = self.own.new_version().cloned() else { return };
        if self.is_working() {
            return;
        }
        self.own = Own::Loading(release.clone(), 0.0);
        let pc = self.pc.clone();
        std::thread::spawn(move || {
            let last = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
            let job = Job::new(move |_, got, total| {
                let percent = got * 100 / total.max(1);
                if last.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    later(move |a| {
                        if let Own::Loading(_, share) = &mut a.own {
                            *share = percent as f32 / 100.0;
                            a.show();
                        }
                    });
                }
            });
            let started = pc.install_release(&release, &job);
            later(move |a| match started {
                Ok(()) => {
                    a.own = Own::Starting;
                    a.leave();
                }
                Err(e) => {
                    a.own = Own::Failed(e, Some(release));
                    a.show();
                }
            });
        });
    }
}

/// "About" with what is known about a new version.
pub fn pane(app: &App) -> Pane {
    let w = app.words;
    let about = |text: String, note: String| Pane {
        title: format!("Sweep {VERSION}"),
        text,
        pairs: vec![
            pair(w.t("Лицензия", "Licence"), "MIT".into()),
            pair(w.t("Интерфейс", "Interface"), "Made with Slint".into()),
            pair(w.t("Значки", "Icons"), "Lucide".into()),
        ],
        note,
        acts: vec![
            act("own-folder", w.t("Журнал", "Folder with the log"), false),
            act("own-page", w.t("Страница на GitHub", "Page on GitHub"), false),
            act("own-check", w.t("Проверить обновление", "Check for a new version"), false),
        ],
        ..Pane::default()
    };
    let free = w.t("Бесплатная программа с открытым кодом.", "Free and open source.");
    let news = w.t("Что нового:", "What is new:") + &NEWS.1.map(|line| format!("\n• {}", w.of(&line))).concat();
    match &app.own {
        Own::Unknown => about(free, news),
        Own::Newest => about(free, w.t("У вас последняя версия.", "This is the newest version.") + "\n\n" + &news),
        Own::Failed(why, None) => about(free, why_not(w, why)),
        Own::Asking | Own::Starting => {
            Pane { acts: Vec::new(), ..about(free, w.t("Спрашиваю GitHub.", "Asking GitHub.")) }
        }
        Own::New(r) | Own::Loading(r, _) | Own::Failed(_, Some(r)) => {
            let waits = app.is_working();
            let (note, acts) = match &app.own {
                Own::Loading(_, share) => {
                    (format!("{} {:.0} %", w.t("Скачиваю:", "Downloading:"), share * 100.0), Vec::new())
                }
                _ if waits => (
                    w.t(
                        "Обновить Sweep можно, когда закончится начатая работа.",
                        "Sweep can be updated when the work at hand is over.",
                    ),
                    Vec::new(),
                ),
                other => (
                    if let Own::Failed(why, _) = other { why_not(w, why) } else { plain(&r.notes) },
                    vec![
                        act("own-skip", w.t("Пропустить эту версию", "Skip this version"), false),
                        act("own-update", w.t("Обновить Sweep", "Update Sweep"), true),
                    ],
                ),
            };
            Pane {
                title: format!("Sweep {}", r.version),
                text: w.t("Вышла новая версия. У вас ", "A new version is out. You have ") + VERSION,
                note,
                acts,
                ..Pane::default()
            }
        }
    }
}

fn why_not(w: Words, why: &Trouble) -> String {
    match why {
        Trouble::Network(_) => w.t(
            "Нет связи с GitHub. Проверьте интернет или VPN.",
            "GitHub cannot be reached. Check the internet or VPN.",
        ),
        Trouble::Limit => w.t(
            "GitHub сейчас отвечает не всем. Попробуйте через час.",
            "GitHub limits requests right now. Try again in an hour.",
        ),
        Trouble::Download(_) => {
            w.t("Установщик не скачался. Попробуйте ещё раз.", "The installer was not downloaded. Try again.")
        }
        Trouble::Checksum => w.t(
            "Файл не совпал с контрольной суммой, поэтому не запускался.",
            "The file did not match its checksum, so it was not started.",
        ),
    }
}

/// The points of the release notes without the marks of Markdown, or the whole text when there are none.
fn plain(notes: &str) -> String {
    let notes = notes.split("### Download").next().unwrap_or_default();
    let point = |l: &&str| l.starts_with("- ") || l.starts_with("* ");
    let clean = |l: &str| l.trim_start_matches(['#', '-', '*', ' ']).replace(['*', '`'], "");
    let lines = || notes.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines().any(|l| point(&l)) {
        lines().filter(point).take(12).map(|l| format!("• {}", clean(l))).collect::<Vec<_>>().join("\n")
    } else {
        lines().take(24).map(clean).collect::<Vec<_>>().join("\n")
    }
}

/// For screenshots.
pub fn show_one(app: &mut App) {
    app.own = Own::New(crate::pc::Pc::demo_release());
    if app.tab == Tab::Settings {
        app.show_new_version();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_news_are_those_of_this_version() {
        assert!(!is_newer(VERSION, &format!("{}.999", NEWS.0)), "write what is new in {VERSION}");
    }

    #[test]
    fn notes_without_marks() {
        assert_eq!(plain("## 2.0.1\n\nNew\n- **Fast** `sweep`\n* two\n\n### Download\n- no"), "• Fast sweep\n• two");
        assert_eq!(plain("### Fixes\nSmall **ones**"), "Fixes\nSmall ones");
    }
}
