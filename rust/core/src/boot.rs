//! How long Windows takes to start and what slows it down.
//!
//! Windows writes this down itself, in the Diagnostics-Performance log: event 100 is one start, with its time until the
//! desktop and the time after it; events 101 to 110 name what made that start slower, and by how much.

use std::collections::HashMap;

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::sys;

const LOG: &str = "Microsoft-Windows-Diagnostics-Performance/Operational";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Driver,
    Service,
    Policy,
    Device,
    System,
}

/// One event of the log, taken apart.
#[derive(Clone, Debug, PartialEq)]
struct Event {
    id: u32,
    time: DateTime<Local>,
    data: HashMap<String, String>,
}

impl Event {
    fn read(xml: &str) -> Option<Self> {
        let after = |mark: &str| xml.split_once(mark).map(|(_, rest)| rest);
        // <EventID>100</EventID>, or <EventID Qualifiers='0'>100</EventID>
        let id = after("<EventID")?.split_once('>')?.1.split_once('<')?.0.trim().parse().ok()?;
        let time = after("SystemTime=")?.trim_start_matches(['\'', '"']).split(['\'', '"']).next()?;
        let mut data = HashMap::new();
        for part in xml.split("<Data Name=").skip(1) {
            let Some((name, rest)) = part.split_once('>') else { continue };
            let text = rest.split_once('<').map_or("", |(text, _)| text);
            data.insert(name.trim_end_matches('/').trim_matches(['\'', '"']).to_string(), plain(text));
        }
        Some(Self { id, time: DateTime::parse_from_rfc3339(time).ok()?.into(), data })
    }

    fn seconds(&self, name: &str) -> f64 {
        self.data.get(name).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0
    }

    fn text(&self, name: &str) -> &str {
        self.data.get(name).map_or("", |v| v.trim())
    }

    fn kind(&self) -> Option<Kind> {
        Some(match self.id {
            101 => Kind::App,
            102 => Kind::Driver,
            103 => Kind::Service,
            107 | 108 => Kind::Policy,
            109 => Kind::Device,
            104..=106 | 110 => Kind::System,
            _ => return None,
        })
    }
}

fn plain(text: &str) -> String {
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    text.replace("&amp;", "&").trim().to_string()
}

/// One start of Windows, in seconds.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Boot {
    /// Seconds since 1970.
    pub time: i64,
    pub total: f64,
    /// Until the desktop.
    pub main: f64,
    /// After it, until the PC is idle.
    pub post: f64,
}

/// Something that made Windows start slower.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Culprit {
    pub name: String,
    pub file: String,
    pub kind: Kind,
    /// By how many seconds, on average and at worst.
    pub average: f64,
    pub worst: f64,
    /// In how many of the last starts.
    pub times: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    /// Newest first.
    pub boots: Vec<Boot>,
    /// Worst first, over the last [`Report::window`] starts.
    pub culprits: Vec<Culprit>,
    pub window: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Fast,
    Fair,
    Slow,
}

impl Report {
    pub fn last(&self) -> Option<f64> {
        self.boots.first().map(|b| b.total)
    }

    pub fn average(&self) -> Option<f64> {
        let sum: f64 = self.boots.iter().map(|b| b.total).sum();
        (!self.boots.is_empty()).then(|| round(sum / self.boots.len() as f64))
    }

    pub fn best(&self) -> Option<f64> {
        self.boots.iter().map(|b| b.total).min_by(f64::total_cmp)
    }

    /// About the last start; `None` while Windows has measured nothing.
    pub fn verdict(&self) -> Option<Verdict> {
        self.last().map(|s| match s {
            ..30.0 => Verdict::Fast,
            ..60.0 => Verdict::Fair,
            _ => Verdict::Slow,
        })
    }
}

fn round(seconds: f64) -> f64 {
    (seconds * 10.0).round() / 10.0
}

const MAX_BOOTS: usize = 15;
const WINDOW: usize = 5;

/// What the log of this PC says.
pub fn report() -> Report {
    let events = sys::events(LOG, "*[System[(EventID >= 100 and EventID <= 110)]]", 600);
    analyse(&events.iter().filter_map(|xml| Event::read(xml)).collect::<Vec<_>>())
}

fn analyse(events: &[Event]) -> Report {
    let mut boots: Vec<(&Event, Boot)> = events
        .iter()
        .filter(|e| e.id == 100)
        .filter_map(|e| {
            let total = e.seconds("BootTime");
            // some records are broken; nothing starts for half an hour
            (total > 0.0 && total <= 1800.0).then(|| {
                let main = e.seconds("MainPathBootTime");
                let post = Some(e.seconds("BootPostBootTime")).filter(|p| *p > 0.0).unwrap_or((total - main).max(0.0));
                let time = e.time.timestamp();
                (e, Boot { time, total: round(total), main: round(main), post: round(post) })
            })
        })
        .collect();
    boots.sort_by_key(|(_, b)| std::cmp::Reverse(b.time));
    boots.truncate(MAX_BOOTS);

    // Every delay belongs to the start nearest in time
    let window = boots.len().min(WINDOW);
    let mut found: Vec<(String, Culprit)> = Vec::new();
    for e in events {
        let (Some(kind), seconds) = (e.kind(), e.seconds("DegradationTime")) else { continue };
        let distance = |b: &Boot| (b.time - e.time.timestamp()).abs();
        let Some(near) = (0..boots.len()).min_by_key(|&n| distance(&boots[n].1)) else { continue };
        if seconds <= 0.0 || near >= window || distance(&boots[near].1) > 15 * 60 {
            continue;
        }
        let name = [e.text("FriendlyName"), e.text("Name")].into_iter().find(|n| !n.is_empty()).unwrap_or("?");
        let key = name.to_lowercase();
        let at = found.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
            let (name, file) = (name.to_string(), e.text("Name").to_string());
            found.push((key, Culprit { name, file, kind, average: 0.0, worst: 0.0, times: 0 }));
            found.len() - 1
        });
        let c = &mut found[at].1;
        c.average += seconds; // the sum, until all are counted
        c.worst = c.worst.max(seconds);
        c.times += 1;
    }
    let mut culprits: Vec<Culprit> = found
        .into_iter()
        .map(|(_, c)| Culprit { average: round(c.average / c.times as f64), worst: round(c.worst), ..c })
        .collect();
    culprits.sort_by(|a, b| b.average.total_cmp(&a.average));
    culprits.truncate(12);
    Report { boots: boots.into_iter().map(|(_, b)| b).collect(), culprits, window }
}

/// Restart Windows in five seconds, to measure a start.
pub fn restart() -> std::io::Result<()> {
    sys::run_hidden("shutdown.exe", &["/r", "/t", "5", "/c", "Sweep: restart to measure boot time"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: u32, time: &str, data: &[(&str, &str)]) -> Event {
        let data: String = data.iter().map(|(n, v)| format!("<Data Name='{n}'>{v}</Data>")).collect();
        Event::read(&format!(
            "<Event xmlns='x'><System><Provider Name='p'/><EventID>{id}</EventID><TimeCreated SystemTime='{time}'/>\
             </System><EventData>{data}</EventData></Event>"
        ))
        .unwrap()
    }

    #[test]
    fn an_event_as_windows_writes_it() {
        let e =
            event(101, "2026-12-27T10:00:05.1234567Z", &[("Name", "a.exe"), ("FriendlyName", "A &amp; B "), ("X", "")]);
        assert_eq!((e.id, e.text("FriendlyName"), e.text("X"), e.kind()), (101, "A & B", "", Some(Kind::App)));
        assert_eq!(e.time.timestamp(), 1_798_365_605);
        let other = "<EventID Qualifiers='0'>100</EventID><TimeCreated SystemTime=\"2026-12-27T10:00:05Z\"/><Data Name=\"Empty\"/>";
        assert_eq!(Event::read(other).unwrap().id, 100);
        assert!(Event::read("<Event/>").is_none());
    }

    #[test]
    fn starts_and_what_slowed_them() {
        let boot = |day: u32, total: &str, main: &str| {
            event(100, &format!("2026-12-{day:02}T08:00:00Z"), &[("BootTime", total), ("MainPathBootTime", main)])
        };
        let slow = |day: u32, id, name: &str, ms: &str| {
            event(
                id,
                &format!("2026-12-{day:02}T08:00:03Z"),
                &[("Name", "x.exe"), ("FriendlyName", name), ("DegradationTime", ms)],
            )
        };
        let events = [
            boot(1, "90000", "30000"),
            boot(20, "29400", "21300"),
            boot(21, "61000", "31000"),
            boot(22, "3600000", "1"),
            boot(23, "25000", "20000"),
            slow(20, 101, "Discord", "4000"),
            slow(21, 101, "DISCORD", "6200"),
            slow(21, 103, "SysMain", "2300"),
            slow(21, 102, "", "500"),
            slow(21, 101, "Nothing", "0"),
            slow(10, 101, "No start near", "9000"),
        ];
        let r = analyse(&events);
        assert_eq!(r.boots.iter().map(|b| b.total).collect::<Vec<_>>(), [25.0, 61.0, 29.4, 90.0]);
        assert_eq!((r.boots[2].main, r.boots[2].post), (21.3, 8.1));
        assert_eq!((r.last(), r.average(), r.best()), (Some(25.0), Some(51.4), Some(25.0)));
        assert_eq!(r.verdict(), Some(Verdict::Fast));
        let names: Vec<_> = r.culprits.iter().map(|c| (c.name.as_str(), c.average, c.worst, c.times)).collect();
        assert_eq!(names, [("Discord", 5.1, 6.2, 2), ("SysMain", 2.3, 2.3, 1), ("x.exe", 0.5, 0.5, 1)]);
        assert_eq!(r.culprits[1].kind, Kind::Service);
    }

    #[test]
    fn a_pc_without_measurements() {
        let r = analyse(&[]);
        assert_eq!((r.verdict(), r.average(), r.window), (None, None, 0));
        assert_eq!(report(), Report::default());
    }
}
