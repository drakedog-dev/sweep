//! Sweep next to the clock: the window goes there when the user likes, and notifications of Windows come from there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use sweep_core::settings::{self, CloseAction};
use sweep_core::sys::Press;

use crate::Ask;
use crate::state::{App, Busy, TABS, Wish, later};

/// The window is hidden: nobody looks at the load of the PC, so it is not measured.
pub static HIDDEN: AtomicBool = AtomicBool::new(false);

/// After this time next to the clock the figures of the pages are old.
const STALE: Duration = Duration::from_secs(1800);

#[derive(Default)]
pub struct Corner {
    icon: Option<sweep_core::sys::Tray>,
    /// The window is hidden since.
    since: Option<Instant>,
    /// The page the last notification leads to.
    page: &'static str,
}

impl Corner {
    pub fn is_hidden(&self) -> bool {
        self.since.is_some()
    }
}

/// The number a second copy of Sweep sends for a page, see [`Press::Open`].
pub fn number_of(page: Option<&str>) -> usize {
    page.and_then(|page| TABS.iter().position(|(_, name)| *name == page)).map_or(0, |n| n + 1)
}

impl App {
    /// From here on notifications can be shown, and other copies of Sweep and installers find this one.
    pub fn start_corner(&mut self) {
        self.corner.icon = self.pc.tray(|press| later(move |a| a.pressed(press)));
        self.tell_corner();
    }

    /// The menu of the icon speaks the language of the program, and the icon is there for those who want it.
    pub fn tell_corner(&self) {
        let Some(icon) = &self.corner.icon else { return };
        let w = self.words;
        icon.menu(vec![
            w.t("Открыть Sweep", "Open Sweep"),
            w.t("Мусор", "Junk"),
            w.t("Обновления программ", "Program updates"),
            String::new(),
            w.t("Закрыть Sweep", "Quit Sweep"),
        ]);
        icon.stay(self.settings.close_action == CloseAction::Tray || self.corner.is_hidden());
    }

    fn pressed(&mut self, press: Press) {
        match press {
            Press::Icon | Press::Menu(0) => self.come_back(None),
            Press::Menu(1) => self.come_back(Some("junk")),
            Press::Menu(2) => self.come_back(Some("updates")),
            Press::Notice => self.come_back(Some(self.corner.page)),
            Press::Open(n) => self.come_back(n.checked_sub(1).and_then(|n| TABS.get(n)).map(|(_, name)| *name)),
            Press::Menu(_) | Press::End => self.leave(),
        }
    }

    /// A notification of Windows; a press on it opens this page.
    pub fn say(&mut self, page: &'static str, title: &str, text: &str) {
        if let Some(icon) = self.corner.icon.as_ref().filter(|_| !self.is_leaving()) {
            icon.say(title, text);
            self.corner.page = page;
        }
    }

    /// The user sees it in the window now: a notification that still waits is not needed.
    pub fn hush(&self) {
        if let Some(icon) = &self.corner.icon {
            icon.hush();
        }
    }

    /// The same, but only when nobody sees the window.
    pub fn say_if_hidden(&mut self, page: &'static str, title: &str, text: &str) {
        if self.corner.is_hidden() {
            self.say(page, title, text);
        }
    }

    // ---- the cross of the window ----

    pub fn cross(&mut self) {
        if self.corner.icon.is_none() || self.needs_terms() {
            return self.leave();
        }
        match self.settings.close_action {
            CloseAction::Tray => self.stand_aside(),
            CloseAction::Quit => self.leave(),
            CloseAction::Ask => self.ask_about_corner(),
        }
    }

    pub fn ask_about_corner(&mut self) {
        let w = self.words;
        let text = [
            w.t(
                "Значок останется возле часов: окно будет открываться сразу, а о новой версии и о конце долгой работы Sweep скажет сам. Если значка не видно, он под стрелкой рядом с часами.",
                "An icon stays next to the clock: the window opens at once, and Sweep tells about a new version and the end of long work by itself. If you do not see the icon, it is under the arrow next to the clock.",
            ),
            w.t(
                "Сам по себе Sweep там ничего не чистит. Поменять выбор можно в настройках.",
                "Sweep cleans nothing there by itself. You can change this in Settings.",
            ),
        ];
        let title = w.t("Свернуть Sweep в трей?", "Keep Sweep next to the clock?");
        self.ask(Wish::Corner, title, text.join("\n\n"), w.t("Свернуть в трей", "Keep it there"));
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<Ask>().set_no(w.t("Закрыть", "Quit").into());
        }
    }

    /// The answer to that question is remembered.
    pub fn answer_about_corner(&mut self, stay: bool) {
        self.set_close_action(if stay { CloseAction::Tray } else { CloseAction::Quit });
        if stay { self.stand_aside() } else { self.leave() }
    }

    pub fn set_close_action(&mut self, action: CloseAction) {
        self.settings.close_action = action;
        self.pc.save(&self.settings);
        self.tell_corner();
    }

    fn stand_aside(&mut self) {
        let (Some(icon), Some(ui)) = (&self.corner.icon, self.ui.upgrade()) else { return self.leave() };
        icon.stay(true);
        self.remember_window();
        self.corner.since = Some(Instant::now());
        HIDDEN.store(true, Ordering::Relaxed);
        let _ = ui.hide();
    }

    /// The window is there again, in front of everything else.
    pub fn come_back(&mut self, page: Option<&str>) {
        let Some(ui) = self.ui.upgrade() else { return };
        // Closed, but some work is still being brought to its end: whoever opens Sweep now wants to see it
        let changed_mind = self.is_leaving() && self.is_working();
        if self.is_leaving() && !changed_mind {
            return;
        }
        self.stay_after_all();
        self.hush();
        let away = self.corner.since.take();
        HIDDEN.store(false, Ordering::Relaxed);
        if away.is_some() || changed_mind {
            let _ = ui.show();
        }
        ui.window().with_winit_window(crate::win::to_front);
        self.tell_corner();
        if self.wish.is_none()
            && let Some(page) = page
        {
            self.go(page);
        }
        if away.is_some_and(|since| since.elapsed() > STALE) && !self.is_working() {
            self.look_anew();
        }
    }

    // ---- once an hour ----

    /// Sweep may stay open for days. Once an hour it asks what is new, but not in the middle of a game.
    pub fn every_ten_minutes(&mut self) {
        if self.hour.elapsed() < Duration::from_secs(3500) || self.pc.is_screen_taken() {
            return;
        }
        self.hour = Instant::now();
        self.ask_for_new_version(false);
        let updates = &self.settings.prog_updates;
        if updates.auto && settings::is_older(&updates.last_check, 24) && !self.needs_terms() {
            self.check_updates();
        }
    }

    /// Something is going on that must not be cut in half.
    pub fn is_working(&self) -> bool {
        matches!(self.busy, Some(Busy::Cleaning { .. } | Busy::Finishing(..)))
            || self.lists.is_working()
            || self.market.is_working()
            || self.installed.is_working()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_a_number_and_nothing_is_zero() {
        assert_eq!(number_of(None), 0);
        assert_eq!(number_of(Some("no such page")), 0);
        let n = number_of(Some("guard"));
        assert_eq!(TABS[n - 1].1, "guard");
    }
}
