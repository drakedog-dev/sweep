//! Speed settings of Windows itself: visual effects, the power plan, memory, drives, and the weekly cleaning.

use std::io;
use std::process::Command;
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeZone, Weekday};
use serde::Serialize;

use crate::host::{self, Host, OwnTask};
use crate::registry::{Registry, Value};
use crate::{Ctx, Job, ctx, sys};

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

pub fn set_effects(reg: &impl Registry, to: Effects) -> io::Result<()> {
    // The mask is the set of ticks in "Performance Options"
    let (setting, transparent, taskbar, animate, mask) = match to {
        Effects::Fast => (2, 0, 0, "0", [0x90, 0x12, 0x03, 0x80, 0x10, 0, 0, 0]),
        Effects::Balanced => (3, 0, 1, "1", [0x90, 0x32, 0x07, 0x80, 0x12, 0, 0, 0]),
        Effects::Pretty => (1, 1, 1, "1", [0x9E, 0x3E, 0x07, 0x80, 0x12, 0, 0, 0]),
    };
    reg.set(DESKTOP, "UserPreferencesMask", &Value::Bytes(3, mask.to_vec()))?;
    reg.set(WINDOWS, "MinAnimate", &Value::Text(animate.into()))?;
    reg.set(THEME, "EnableTransparency", &Value::Number(transparent))?;
    reg.set(EXPLORER, "TaskbarAnimations", &Value::Number(taskbar))?;
    reg.set(EFFECTS, "VisualFXSetting", &Value::Number(setting))?;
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

pub fn power(reg: &impl Registry) -> Power {
    let plan = reg.value(r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes", "ActivePowerScheme");
    match plan.as_ref().and_then(Value::text).map(str::to_ascii_lowercase).as_deref() {
        Some(HIGH) => Power::High,
        Some(BALANCED) | None => Power::Balanced,
        Some(_) => Power::Other,
    }
}

/// Fails on laptops where Windows offers no high-performance plan.
pub fn set_power(to: Power) -> io::Result<()> {
    let plan = match to {
        Power::High => HIGH,
        Power::Balanced => BALANCED,
        Power::Other => return Err(io::ErrorKind::InvalidInput.into()),
    };
    sys::run_hidden("powercfg.exe", &["/setactive", plan])
}

/// Take back the memory that programs hold and do not use. Returns how much more is free.
pub fn free_memory() -> u64 {
    let before = sys::memory().free;
    sys::trim_memory();
    std::thread::sleep(Duration::from_millis(600));
    sys::memory().free.saturating_sub(before)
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
    host.task(&weekly_task()).is_some_and(|xml| xml.contains(&host::escaped(program)))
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
    let task = OwnTask { program, arguments: AUTO, user: &user, admin: true, triggers: trigger, minutes: 30 };
    host.save_task(&name, &task.xml())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::FakeHost;
    use crate::registry::MemoryRegistry;

    #[test]
    fn effects_and_power_are_read_back() {
        let r = MemoryRegistry::default();
        assert_eq!((effects(&r), power(&r)), (Effects::Balanced, Power::Balanced));
        for to in [Effects::Fast, Effects::Pretty, Effects::Balanced] {
            set_effects(&r, to).unwrap();
            assert_eq!(effects(&r), to);
        }
        let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
        for (plan, is) in [(HIGH, Power::High), (BALANCED, Power::Balanced), ("a1841308-3541", Power::Other)] {
            r.set(key, "ActivePowerScheme", &Value::Text(plan.to_uppercase())).unwrap();
            assert_eq!(power(&r), is);
        }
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
