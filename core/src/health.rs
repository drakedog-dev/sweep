//! The score of the PC on the overview, and what to do about it.

use serde::Serialize;

/// What the score is made of. `None` means "not looked at yet" and costs nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub junk: Option<u64>,
    /// Entries that start with Windows and are switched on.
    pub startup: usize,
    /// Free and total bytes of the system drive.
    pub system_drive: Option<(u64, u64)>,
    /// Privacy items that are switched off.
    pub protected: usize,
    /// Seconds the last start of Windows took.
    pub last_boot: Option<f64>,
    /// Things Windows has brought back.
    pub drift: usize,
    /// Programs with a newer version.
    pub updates: usize,
    /// Seconds since the last restart.
    pub uptime: u64,
}

/// One thing worth doing. The interface shows up to three, each leading to its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "tip", content = "n")]
pub enum Tip {
    /// Windows brought back this many things: Guard.
    Drift(usize),
    CleanJunk,
    SomeJunk,
    /// This many programs start with Windows.
    TooMuchStartup(usize),
    MuchStartup(usize),
    DriveFull,
    DriveLow,
    /// Tracking is on, all of it or some.
    Tracking,
    SomeTracking,
    /// Windows takes this many seconds to start.
    SlowStart(u32),
    Updates(usize),
    /// Not restarted for this many days.
    Restart(u64),
    /// The junk was not looked at yet.
    Analyse,
    AllGood,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Health {
    /// 5 to 100.
    pub score: u32,
    pub tips: Vec<Tip>,
}

pub fn health(f: &Facts) -> Health {
    const GIB: u64 = 1 << 30;
    let mut lost = 0;
    let mut tips = Vec::new();
    let mut tip = |points: u32, t: Option<Tip>| {
        lost += points;
        tips.extend(t);
    };
    if f.drift > 0 {
        tip(0, Some(Tip::Drift(f.drift)));
    }
    match f.junk.unwrap_or(0) {
        n if n > 5 * GIB => tip(25, Some(Tip::CleanJunk)),
        n if n > GIB => tip(12, Some(Tip::SomeJunk)),
        n if n > 300 << 20 => tip(5, None),
        _ => {}
    }
    match f.startup {
        n @ 13.. => tip(20, Some(Tip::TooMuchStartup(n))),
        n @ 8.. => tip(10, Some(Tip::MuchStartup(n))),
        _ => {}
    }
    if let Some((free, total)) = f.system_drive.filter(|(_, total)| *total > 0) {
        match free as f64 / total as f64 {
            ..0.07 => tip(25, Some(Tip::DriveFull)),
            ..0.15 => tip(12, Some(Tip::DriveLow)),
            _ => {}
        }
    }
    match f.protected {
        0..3 => tip(15, Some(Tip::Tracking)),
        3..8 => tip(6, Some(Tip::SomeTracking)),
        _ => {}
    }
    if let Some(seconds) = f.last_boot.filter(|s| *s >= 60.0) {
        tip(8, Some(Tip::SlowStart(seconds.round() as u32)));
    }
    if f.updates > 0 {
        tip(if f.updates >= 5 { 6 } else { 3 }, Some(Tip::Updates(f.updates)));
    }
    let days = f.uptime / 86400;
    if days > 14 {
        tip(8, Some(Tip::Restart(days)));
    }
    if f.junk.is_none() {
        tips.push(Tip::Analyse);
    }
    if tips.is_empty() {
        tips.push(Tip::AllGood);
    }
    tips.truncate(3);
    Health { score: 100u32.saturating_sub(lost).max(5), tips }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_score() {
        let good = Facts {
            junk: Some(0),
            startup: 5,
            system_drive: Some((50, 100)),
            protected: 17,
            last_boot: Some(20.0),
            ..Facts::default()
        };
        assert_eq!(health(&good), Health { score: 100, tips: vec![Tip::AllGood] });
        assert_eq!(health(&Facts { junk: None, ..good.clone() }).tips, [Tip::Analyse]);
        let some = Facts { junk: Some(6 << 30), startup: 9, updates: 6, ..good.clone() };
        let got = health(&some);
        assert_eq!((got.score, got.tips), (59, vec![Tip::CleanJunk, Tip::MuchStartup(9), Tip::Updates(6)]));
        let bad = Facts {
            junk: Some(6 << 30),
            startup: 20,
            system_drive: Some((1, 100)),
            protected: 0,
            last_boot: Some(90.0),
            drift: 2,
            updates: 9,
            uptime: 20 * 86400,
        };
        let got = health(&bad);
        assert_eq!((got.score, got.tips[0], got.tips.len()), (5, Tip::Drift(2), 3));
        assert_eq!(health(&Facts { drift: 1, ..good }).score, 100, "it is news, not a fault of the PC");
    }
}
