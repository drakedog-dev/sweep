//! An uninstaller at work: which processes belong to it, whether it still does something, and how to stop it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::names;
use crate::Env;
use crate::sys::{Process, Pulse};

/// Between the page that waits for an uninstaller and the uninstaller.
#[derive(Debug, Default)]
pub struct Control {
    end: AtomicBool,
    stuck: AtomicBool,
}

impl Control {
    /// Stop the uninstaller itself, not only the waiting for it.
    pub fn end(&self) {
        self.end.store(true, Ordering::Relaxed);
    }

    /// The wish holds for one uninstaller: asking for it takes it back.
    pub fn is_ending(&self) -> bool {
        self.end.swap(false, Ordering::Relaxed)
    }

    /// It has not done anything for a while, or its window does not answer.
    pub fn is_stuck(&self) -> bool {
        self.stuck.load(Ordering::Relaxed)
    }

    /// Returns whether this is news.
    pub fn set_stuck(&self, stuck: bool) -> bool {
        self.stuck.swap(stuck, Ordering::Relaxed) != stuck
    }
}

/// A window that does not answer for so long will not come back by itself.
const HUNG: Duration = Duration::from_secs(20);
/// Without a window there is nobody to wait for: an uninstaller that does nothing for so long has stopped for good.
const STILL: Duration = Duration::from_secs(120);

/// Tells a slow uninstaller from one that has stopped.
pub(super) struct Patience {
    /// What it had done when it was last seen at work, and when that was.
    mark: Pulse,
    since: Instant,
    hung_since: Option<Instant>,
}

impl Patience {
    pub fn new(now: Instant) -> Self {
        Self { mark: Pulse::default(), since: now, hung_since: None }
    }

    pub fn is_over(&mut self, now: Instant, pulse: Pulse) -> bool {
        // A waiting program looks at its clock now and then: a third of a second of work or a few dozen requests are more
        let done = pulse.work.abs_diff(self.mark.work) > 3_000_000
            || pulse.requests.abs_diff(self.mark.requests) > 50
            || pulse.has_window != self.mark.has_window;
        if done {
            (self.mark, self.since) = (pulse, now);
        }
        self.hung_since = if pulse.is_hung { self.hung_since.or(Some(now)) } else { None };
        let hung = self.hung_since.is_some_and(|since| now - since >= HUNG);
        // An open window waits for the user, who may be at dinner
        hung || !pulse.has_window && now - self.since >= STILL
    }
}

/// The uninstaller, what it has started, and what that has started.
pub(super) struct Family {
    ids: BTreeSet<u32>,
    born: u64,
}

impl Family {
    pub fn of(root: u32, born: u64) -> Self {
        Self { ids: BTreeSet::from([root]), born }
    }

    pub fn grow(&mut self, all: &[Process]) {
        loop {
            let before = self.ids.len();
            // Windows gives the number of an ended process to a new one: children are younger than the uninstaller
            let child = |p: &&Process| p.started >= self.born && self.ids.contains(&p.parent);
            let children: Vec<u32> = all.iter().filter(child).map(|p| p.id).collect();
            self.ids.extend(children);
            if self.ids.len() == before {
                break;
            }
        }
    }

    pub fn has(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    /// Those that may be ended: the uninstaller's own files and the tools of Windows it uses. A browser that it opened
    /// with a page "why are you leaving" stays.
    pub fn to_end<'a>(&self, all: &'a [Process], env: &Env, places: &[&str]) -> Vec<&'a Process> {
        let (temp, windows) = (env.temp.to_string_lossy(), env.windows.to_string_lossy());
        let is_own = |p: &Process| {
            let inside = |place: &str| names::is_inside(&p.path, place);
            let is_tool = inside(&windows) && !p.name.eq_ignore_ascii_case("explorer.exe");
            inside(&temp) || is_tool || places.iter().any(|place| inside(place))
        };
        all.iter().filter(|p| self.has(p.id) && is_own(p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_waiting_and_stuck() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let pulse = |work, has_window, is_hung| Pulse { work, requests: 0, has_window, is_hung };

        let mut slow = Patience::new(start);
        assert!((0..100).all(|n| !slow.is_over(at(n * 60), pulse(n * 4_000_000, false, false))), "it works, slowly");
        let mut waits = Patience::new(start);
        assert!((0..100).all(|n| !waits.is_over(at(n * 60), pulse(5, true, false))), "its window waits for the user");
        let mut still = Patience::new(start);
        assert!(!still.is_over(at(0), pulse(9, false, false)) && !still.is_over(at(119), pulse(200_000, false, false)));
        assert!(still.is_over(at(121), pulse(300_000, false, false)), "a look at the clock is no work");
        assert!(!still.is_over(at(122), pulse(9_000_000, false, false)), "it goes on");

        let mut hung = Patience::new(start);
        assert!(!hung.is_over(at(0), pulse(0, true, true)) && !hung.is_over(at(19), pulse(0, true, true)));
        assert!(!hung.is_over(at(19), pulse(0, true, false)), "it answers again");
        assert!(!hung.is_over(at(20), pulse(0, true, true)) && hung.is_over(at(40), pulse(1 << 40, true, true)));
    }

    #[test]
    fn who_belongs_to_the_uninstaller() {
        let p = |id, parent, started, path: &str| Process {
            id,
            parent,
            started,
            name: names::last_part(path).into(),
            path: path.into(),
        };
        let all = [
            p(10, 1, 100, r"C:\App\uninstall.exe"),
            p(11, 10, 101, r"C:\Temp\Au_.exe"),
            p(12, 11, 102, r"C:\Windows\System32\cmd.exe"),
            p(13, 11, 103, r"C:\Program Files\Firefox\firefox.exe"),
            p(14, 13, 104, r"C:\Program Files\Firefox\firefox.exe"),
            p(15, 11, 105, r"C:\Windows\explorer.exe"),
            p(16, 10, 50, r"C:\Temp\older.exe"),
            p(17, 2, 106, r"C:\Temp\somebody else.exe"),
        ];
        let mut family = Family::of(10, 100);
        family.grow(&all);
        assert_eq!(family.ids.iter().copied().collect::<Vec<_>>(), [10, 11, 12, 13, 14, 15]);
        let env = Env { temp: r"C:\Temp".into(), windows: r"C:\Windows".into(), ..Env::default() };
        let ids: Vec<u32> = family.to_end(&all, &env, &[r"C:\App"]).iter().map(|p| p.id).collect();
        assert_eq!(ids, [10, 11, 12]);
        // The first one has ended and is not in the list any more
        let mut later = Family::of(10, 100);
        later.grow(&all[1..]);
        assert!(later.has(12));
    }
}
