//! What one click does when it takes several steps: the change, what Guard has to remember, the note in the history.

use std::io;
use std::sync::OnceLock;
use std::time::Duration;

use crate::history::{self, Entry};
use crate::host::Host;
use crate::pc::Class;
use crate::privacy::{self, Item};
use crate::registry::Registry;
use crate::services::{Advice, Service};
use crate::settings::{self, Settings};
use crate::{Ctx, apps, guard, restore_point, services, startup, sys, tuning};

/// Switch privacy items off (`protect`) or on. Guard remembers every one that ended up as wanted.
/// Returns those that did not: something, usually an antivirus, keeps them as they are.
pub fn set_privacy(
    ctx: &Ctx,
    reg: &impl Registry,
    host: &impl Host,
    settings: &mut Settings,
    items: &[&'static Item],
    protect: bool,
) -> Vec<&'static Item> {
    for item in items {
        privacy::set(ctx, reg, host, item, protect);
    }
    // Looked at only now: a change that was taken back a moment later counts as failed too. A single value Windows
    // refused does not matter when the feature is off all the same; it is in the log
    let (done, failed): (Vec<&'static Item>, Vec<_>) =
        items.iter().partition(|i| privacy::is_protected(i, reg) == protect);
    for item in &done {
        guard::remember(&mut settings.guard, item.id, protect);
    }
    settings::save(ctx, settings);
    if !done.is_empty() {
        let what = if let [one] = done[..] { one.id } else { "" };
        let n = Some(done.len() as i64);
        history::add(ctx, Entry { n, on: Some(protect), what: what.into(), ..Entry::new("privacy") });
    }
    failed
}

/// The antivirus that is not Windows' own, by its name: it may block changes to settings. Asked once.
pub fn other_antivirus() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    let ask = || {
        let script = "Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -EA SilentlyContinue \
                      | % { $_.displayName }";
        let said = sys::powershell(script, Duration::from_secs(20)).unwrap_or_default();
        said.lines().map(str::trim).find(|n| !n.is_empty() && !n.contains("Defender")).map(str::to_string)
    };
    NAME.get_or_init(ask).as_deref()
}

pub fn set_service(ctx: &Ctx, host: &impl Host, service: &Service, on: bool) -> io::Result<()> {
    services::set(ctx, host, service.name, on)?;
    history::add(ctx, Entry { on: Some(on), what: service.title.en.into(), ..Entry::new("service") });
    Ok(())
}

pub fn set_startup(ctx: &Ctx, reg: &impl Registry, entry: &startup::Entry, on: bool) -> io::Result<()> {
    startup::set(reg, entry, on)?;
    history::add(ctx, Entry { on: Some(on), what: entry.title.clone(), ..Entry::new("startup") });
    Ok(())
}

/// Entries that were not there last time: programs that added themselves. The first look only remembers what is there,
/// so nothing is new on a first start.
pub fn new_startup(ctx: &Ctx, settings: &mut Settings, entries: &[startup::Entry]) -> Vec<String> {
    let now: Vec<String> = entries.iter().map(startup::Entry::id).collect();
    let new = match &settings.startup_seen {
        Some(seen) => now.iter().filter(|id| !seen.contains(id)).cloned().collect(),
        None => Vec::new(),
    };
    if settings.startup_seen.as_ref() != Some(&now) {
        settings.startup_seen = Some(now);
        settings::save(ctx, settings);
    }
    new
}

/// Remove a built-in app; Guard watches that it does not come back.
pub fn remove_app(
    ctx: &Ctx,
    reg: &impl Registry,
    host: &impl Host,
    settings: &mut Settings,
    app: &apps::App,
) -> io::Result<()> {
    apps::remove(ctx, reg, host, app.id)?;
    settings.guard.apps.insert(app.id.to_string());
    settings::save(ctx, settings);
    history::add(ctx, Entry { what: app.name.into(), ..Entry::new("uninstall") });
    Ok(())
}

/// What "Apply recommendations" does on a PC of this class: tracking off everywhere, needless services off on a weak
/// or middling PC, visual effects off on a weak one. A restore point first. Returns the privacy items that stayed on.
pub fn apply_recommendations(
    ctx: &Ctx,
    reg: &impl Registry,
    host: &impl Host,
    settings: &mut Settings,
    class: Class,
) -> Vec<&'static Item> {
    restore_point::before(ctx, settings, reg, "recommendations");
    let failed = set_privacy(ctx, reg, host, settings, &privacy::ITEMS.each_ref(), true);
    let needless = |s: &&Service| match class {
        Class::Weak => s.advice != Advice::ByHand,
        Class::Mid => s.advice == Advice::Off,
        Class::Strong => false,
    };
    for s in services::SERVICES.iter().filter(needless).filter(|s| services::is_enabled(host, s.name) == Some(true)) {
        if let Err(e) = set_service(ctx, host, s, false) {
            ctx.log(&format!("recommendations: {}: {e}", s.name));
        }
    }
    if class == Class::Weak
        && let Err(e) = tuning::set_effects(ctx, reg, true)
    {
        ctx.log(&format!("recommendations: visual effects: {e}"));
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::host::StartType;
    use crate::host::fake::FakeHost;
    use crate::registry::{MemoryRegistry, Value};

    fn setup() -> (tempfile::TempDir, Ctx, MemoryRegistry, Settings) {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        (t, c, MemoryRegistry::default(), Settings { restore_point: false, ..Settings::default() })
    }

    #[test]
    fn recommendations_fit_the_pc() {
        for (class, sysmain, fax, effects) in [
            (Class::Strong, true, true, tuning::Effects::Balanced),
            (Class::Mid, true, false, tuning::Effects::Balanced),
            (Class::Weak, false, false, tuning::Effects::Fast),
        ] {
            let (_t, c, r, mut s) = setup();
            let h = FakeHost::default()
                .with_service("SysMain", StartType::Automatic)
                .with_service("Fax", StartType::Manual)
                .with_service("XblGameSave", StartType::Manual)
                .with_service("WSearch", StartType::Delayed)
                .with_service("XboxGipSvc", StartType::Manual);
            assert!(apply_recommendations(&c, &r, &h, &mut s, class).is_empty());
            assert_eq!(services::is_enabled(&h, "SysMain"), Some(sysmain), "{class:?}");
            assert_eq!(services::is_enabled(&h, "Fax"), Some(fax), "{class:?}");
            for name in ["XblGameSave", "XboxGipSvc", "WSearch"] {
                assert_eq!(services::is_enabled(&h, name), Some(true), "{class:?}: games and Start need {name}");
            }
            assert_eq!(tuning::effects(&r), effects);
            assert_eq!(s.guard.privacy.as_ref().unwrap().len(), privacy::ITEMS.len(), "Guard watches all of it now");
            let rows = history::load(&c);
            assert_eq!(rows.iter().filter(|e| e.kind == "privacy").count(), 1, "one line for one click");
            assert_eq!(settings::load(&c), s);
        }
    }

    #[test]
    fn one_switch_is_named_in_the_history() {
        let (_t, c, r, mut s) = setup();
        let item = privacy::item("adid").unwrap();
        assert!(set_privacy(&c, &r, &FakeHost::default(), &mut s, &[item], true).is_empty());
        let row = &history::load(&c)[0];
        assert_eq!((row.what.as_str(), row.on, row.n), ("adid", Some(true), Some(1)));
    }

    #[test]
    fn programs_that_added_themselves() {
        let (_t, c, r, mut s) = setup();
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let add = |name: &str| r.set(key, name, &Value::Text("x.exe".into())).unwrap();
        let entries = || startup::entries(&c, &r, &[]);
        add("Old");
        assert!(new_startup(&c, &mut s, &entries()).is_empty(), "the first look");
        add("New");
        assert_eq!(new_startup(&c, &mut s, &entries()), ["User|New"]);
        assert!(new_startup(&c, &mut s, &entries()).is_empty());
        set_startup(&c, &r, &entries()[0], false).unwrap();
        assert!(!entries()[0].enabled && history::load(&c)[0].kind == "startup");
    }

    #[test]
    fn a_removed_app_is_watched() {
        let (_t, c, r, mut s) = setup();
        let h = FakeHost::default().with_packages(&["Microsoft.BingNews"]);
        remove_app(&c, &r, &h, &mut s, apps::app("Microsoft.BingNews").unwrap()).unwrap();
        assert!(s.guard.apps.contains("Microsoft.BingNews") && h.packages().is_empty());
    }
}
