//! Speed settings of Windows itself: visual effects, the power plan, drives, and the weekly cleaning.

use std::io;
use std::process::Command;
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeZone, Weekday};
use serde::Serialize;

use crate::host::{self, Host, OwnTask};
use crate::registry::{Registry, Value};
use crate::{Ctx, Job, before, ctx, sys};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effects {
    /// No animations, shadows and transparency.
    Fast,
    /// The useful ones: smooth fonts, thumbnails, window contents while dragging.
    Balanced,
    /// Everything on, the way a new Windows looks.
    Pretty,
}

const EFFECTS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects";
const THEME: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const EXPLORER: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const DESKTOP: &str = r"HKCU\Control Panel\Desktop";
const WINDOWS: &str = r"HKCU\Control Panel\Desktop\WindowMetrics";

pub fn effects(reg: &impl Registry) -> Effects {
    match reg.value(EFFECTS, "VisualFXSetting").and_then(|v| v.number()) {
        Some(2) => Effects::Fast,
        Some(1) => Effects::Pretty,
        _ => Effects::Balanced,
    }
}

/// What `set_effects` changes.
const LOOKS: [before::Place; 5] = [
    (DESKTOP, "UserPreferencesMask"),
    (WINDOWS, "MinAnimate"),
    (THEME, "EnableTransparency"),
    (EXPLORER, "TaskbarAnimations"),
    (EFFECTS, "VisualFXSetting"),
];

/// Less animation and transparency, or everything the way it was before.
pub fn set_effects(ctx: &Ctx, reg: &impl Registry, fast: bool) -> io::Result<()> {
    // The mask is the set of ticks in "Performance Options"
    let like = |setting, mask: [u8; 8], animate: &str, on| {
        let number = |n| Some(Value::Number(n));
        [
            Some(Value::Bytes(3, mask.to_vec())),
            Some(Value::Text(animate.into())),
            number(on),
            number(on),
            number(setting),
        ]
    };
    let want = if fast {
        if effects(reg) != Effects::Fast {
            before::note(ctx, reg, &LOOKS)?;
        }
        like(2, [0x90, 0x12, 0x03, 0x80, 0x10, 0, 0, 0], "0", 0)
    } else {
        // Nobody knows what was before: the way a new Windows looks
        let new = like(1, [0x9E, 0x3E, 0x07, 0x80, 0x12, 0, 0, 0], "1", 1);
        let notes = LOOKS.map(|p| before::noted(ctx, p));
        if notes.iter().all(Option::is_some) { notes.map(Option::flatten) } else { new }
    };
    for (place, value) in LOOKS.into_iter().zip(&want) {
        before::put(reg, place, value.as_ref())?;
    }
    if !fast {
        before::forget(ctx, &LOOKS);
    }
    sys::refresh_desktop();
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Power {
    Balanced,
    High,
    /// The user's own plan or one from the maker of the PC.
    Other,
}

const HIGH: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

const PLAN: before::Place = (r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes", "ActivePowerScheme");

pub fn power(reg: &impl Registry) -> Power {
    match reg.value(PLAN.0, PLAN.1).as_ref().and_then(Value::text).map(str::to_ascii_lowercase).as_deref() {
        Some(HIGH) => Power::High,
        Some(BALANCED) | None => Power::Balanced,
        Some(_) => Power::Other,
    }
}

/// Full power, or the plan that was there before. Fails on laptops where Windows offers no high-performance plan.
pub fn set_power(ctx: &Ctx, reg: &impl Registry, high: bool) -> io::Result<()> {
    let choose = |plan: &str| sys::run_hidden("powercfg.exe", &["/setactive", plan]);
    if high {
        if power(reg) != Power::High {
            before::note(ctx, reg, &[PLAN])?;
        }
        return choose(HIGH);
    }
    let plan = plan_before(ctx).unwrap_or_else(|| BALANCED.into());
    // The maker of the PC or the user may have deleted it since
    choose(&plan).or_else(|e| if plan == BALANCED { Err(e) } else { choose(BALANCED) })?;
    before::forget(ctx, &[PLAN]);
    Ok(())
}

fn plan_before(ctx: &Ctx) -> Option<String> {
    let plan = before::noted(ctx, PLAN)??.text()?.to_ascii_lowercase();
    (plan.len() == 36 && plan.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(plan)
}

/// What Windows does itself once a week: TRIM for an SSD, defragmentation for a hard disk. Returns the drives done.
pub fn optimize_drives(ctx: &Ctx, job: &Job) -> Vec<char> {
    let volumes: Vec<char> = sys::volumes().into_iter().filter(|v| v.fixed && v.ntfs).map(|v| v.letter).collect();
    let mut done = Vec::new();
    for (n, letter) in volumes.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        job.step(&letter.to_string(), n as u64, volumes.len() as u64);
        let mut command: Command = sys::hidden("defrag.exe");
        command.args([&format!("{letter}:"), "/O"]);
        match sys::capture(command, Duration::from_secs(2 * 3600), &mut |_| {}) {
            Ok(Some(0)) => done.push(*letter),
            other => ctx.log(&format!("optimize {letter}: {other:?}")),
        }
    }
    job.step("", volumes.len() as u64, volumes.len() as u64);
    done
}

// ---- the weekly cleaning

/// The word that makes Sweep clean without a window: `sweep.exe --auto`.
pub const AUTO: &str = "--auto";
const NOON: NaiveTime = NaiveTime::from_hms_opt(12, 0, 0).expect("a time of day");

fn weekly_task() -> String {
    format!(r"\{} Auto Clean", ctx::DATA_NAME)
}

/// When the next weekly cleaning runs; `None` when it is off.
pub fn weekly(host: &impl Host) -> Option<DateTime<Local>> {
    let xml = host.task(&weekly_task())?;
    (!host::is_switched_off(&xml)).then(|| next_sunday(Local::now()))
}

/// The task starts this program, see [`crate::guard::starts`].
pub fn weekly_starts(host: &impl Host, program: &str) -> bool {
    host.task(&weekly_task()).is_some_and(|xml| host::is_up_to_date(&xml, program))
}

fn next_sunday(now: DateTime<Local>) -> DateTime<Local> {
    let days = (7 - now.weekday().days_since(Weekday::Sun)) % 7;
    let mut day = now.date_naive() + Days::new(days.into());
    if days == 0 && now.time() >= NOON {
        day = day + Days::new(7);
    }
    Local.from_local_datetime(&day.and_time(NOON)).earliest().unwrap_or(now)
}

/// Sundays at noon, or at the first chance after it.
pub fn set_weekly(host: &impl Host, program: &str, on: bool) -> io::Result<()> {
    let name = weekly_task();
    if !on {
        return if host.task(&name).is_some() { host.delete_task(&name) } else { Ok(()) };
    }
    let trigger = "<CalendarTrigger><StartBoundary>2026-01-04T12:00:00</StartBoundary><ScheduleByWeek>\
                   <DaysOfWeek><Sunday /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>";
    let user = host::current_user();
    let task = OwnTask { program, arguments: AUTO, user: &user, admin: true, triggers: trigger, minutes: 4 * 60 };
    host.save_task(&name, &task.xml())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::FakeHost;
    use crate::registry::MemoryRegistry;

    #[test]
    fn effects_come_back_the_way_they_were() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(crate::Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        let now = || LOOKS.map(|(key, name)| r.value(key, name));
        assert_eq!(effects(&r), Effects::Balanced);
        // Nothing is there, and then a choice of the user's own
        for _ in 0..2 {
            let was = now();
            set_effects(&c, &r, true).unwrap();
            assert_eq!(effects(&r), Effects::Fast);
            set_effects(&c, &r, true).unwrap();
            set_effects(&c, &r, false).unwrap();
            assert_eq!(now(), was);
            r.set(EFFECTS, "VisualFXSetting", &Value::Number(3)).unwrap();
            r.set(DESKTOP, "UserPreferencesMask", &Value::Bytes(3, vec![0x98, 1, 2, 3])).unwrap();
            r.set(THEME, "EnableTransparency", &Value::Number(1)).unwrap();
        }
        // Switched on by an older Sweep or in Windows itself
        r.set(EFFECTS, "VisualFXSetting", &Value::Number(2)).unwrap();
        set_effects(&c, &r, false).unwrap();
        assert_eq!((effects(&r), r.value(THEME, "EnableTransparency")), (Effects::Pretty, Some(Value::Number(1))));
    }

    #[test]
    fn the_power_plan_from_before() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(crate::Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        assert_eq!(power(&r), Power::Balanced);
        let own = "a1841308-3541-4fab-bc81-f71556f20b4a";
        for (plan, is) in [(HIGH, Power::High), (BALANCED, Power::Balanced), (own, Power::Other)] {
            r.set(PLAN.0, PLAN.1, &Value::Text(plan.to_uppercase())).unwrap();
            assert_eq!(power(&r), is);
        }
        assert!(plan_before(&c).is_none());
        before::note(&c, &r, &[PLAN]).unwrap();
        assert_eq!(plan_before(&c).as_deref(), Some(own));
        r.set(PLAN.0, PLAN.1, &Value::Text("/delete something that is 36 letters".into())).unwrap();
        before::note(&c, &r, &[PLAN]).unwrap();
        assert!(plan_before(&c).is_none());
    }

    #[test]
    fn the_weekly_cleaning() {
        let h = FakeHost::default();
        assert!(weekly(&h).is_none());
        set_weekly(&h, r"C:\Program Files\Sweep\sweep.exe", true).unwrap();
        let next = weekly(&h).unwrap();
        assert!(next > Local::now() && next < Local::now() + Days::new(8));
        assert_eq!((next.weekday(), next.time()), (Weekday::Sun, NOON));
        let xml = h.task(&weekly_task()).unwrap();
        assert!(xml.contains("<Arguments>--auto</Arguments>") && xml.contains("HighestAvailable"));
        h.save_task(&weekly_task(), &xml.replace("<Settings>", "<Settings><Enabled>false</Enabled>")).unwrap();
        assert!(weekly(&h).is_none(), "switched off in the Task Scheduler");
        set_weekly(&h, "", false).unwrap();
        set_weekly(&h, "", false).unwrap();
        assert!(h.tasks().is_empty());
    }

    #[test]
    fn sundays() {
        let at = |d, h| Local.with_ymd_and_hms(2026, 12, d, h, 0, 0).earliest().unwrap();
        for (now, next) in [(at(21, 9), 27), (at(26, 23), 27), (at(27, 11), 27)] {
            assert_eq!(next_sunday(now).day(), next, "{now}");
        }
        assert_eq!(next_sunday(at(27, 12)).to_string()[..10], *"2027-01-03");
    }
}
