//! Guard: big updates of Windows quietly switch tracking back on and bring back promoted apps. Sweep remembers what the
//! user chose, looks at it after sign-in and once a day, and either puts it back or asks.

use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Deserializer, Serialize};

use crate::host::{self, Host, OwnTask};
use crate::registry::Registry;
use crate::{Ctx, apps, ctx, pc, privacy, settings};

/// The word that makes Sweep look without a window: `sweep.exe --guard`.
pub const LOOK: &str = "--guard";
const KEEP: usize = 20;
/// Two looks a day for a month.
const LOOKS: usize = 60;

/// Part of the settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub enabled: bool,
    /// Put things back without asking.
    pub auto: bool,
    /// Privacy items the user switched off; `None` until Sweep has looked for the first time.
    pub privacy: Option<BTreeSet<String>>,
    /// Built-in apps the user removed.
    pub apps: BTreeSet<String>,
    pub last_run: String,
    pub last_build: String,
    /// What Windows brought back, newest first.
    pub events: Vec<Event>,
    /// When Guard looked and how many things had come back, newest first.
    pub looks: Vec<Look>,
    /// What waits for the user's answer.
    #[serde(deserialize_with = "not_empty")]
    pub pending: Option<Drift>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// Local time, `2026-12-27T12:00:03`.
    pub t: String,
    pub back: usize,
}

/// What Windows has switched back on since the user's choice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Drift {
    pub privacy: Vec<String>,
    pub apps: Vec<String>,
    pub build: String,
}

impl Drift {
    pub fn count(&self) -> usize {
        self.privacy.len() + self.apps.len()
    }
}

/// Sweep 1.x writes `{}` when nothing waits.
fn not_empty<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Drift>, D::Error> {
    Ok(Option::<Drift>::deserialize(from)?.filter(|d| d.count() > 0))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub t: String,
    /// It came with an update of Windows.
    pub build_changed: bool,
    pub fixed: bool,
    #[serde(flatten)]
    pub drift: Drift,
}

/// One look.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    pub drift: Drift,
    pub build_changed: bool,
}

/// The first start with Guard: what is off now is what the user wants.
pub fn first_look(state: &mut State, reg: &impl Registry) {
    if state.privacy.is_none() {
        let off = privacy::ITEMS.iter().filter(|i| privacy::is_protected(i, reg));
        state.privacy = Some(off.map(|i| i.id.to_string()).collect());
    }
}

/// The user switched a privacy item: Guard watches exactly what they chose.
pub fn remember(state: &mut State, item: &str, protect: bool) {
    let watched = state.privacy.get_or_insert_default();
    if protect {
        watched.insert(item.to_string());
    } else {
        watched.remove(item);
    }
}

/// What has come back. Changes nothing in Windows.
pub fn look(ctx: &Ctx, state: &mut State, reg: &impl Registry, host: &impl Host) -> Found {
    let watched = |id: &str| state.privacy.as_ref().is_some_and(|p| p.contains(id));
    let back = privacy::ITEMS.iter().filter(|i| watched(i.id) && !privacy::is_protected(i, reg));
    let privacy = back.map(|i| i.id.to_string()).collect();
    let mut apps = Vec::new();
    if !state.apps.is_empty() {
        for app in apps::present(reg, host) {
            if !app.opens.is_empty() && state.apps.remove(app.id) {
                // Chosen to open files again (videos in Media Player, say): the user wants it now
                ctx.log(&format!("guard: {} opens {:?} now, no longer removed", app.id, app.opens));
            } else if state.apps.contains(app.id) {
                apps.push(app.id.to_string());
            }
        }
    }
    let build = pc::windows_build(reg);
    let build_changed = !state.last_build.is_empty() && build != state.last_build;
    Found { drift: Drift { privacy, apps, build }, build_changed }
}

/// Put things back the way the user had them. Returns what did not work.
pub fn fix(ctx: &Ctx, drift: &Drift, reg: &impl Registry, host: &impl Host) -> Vec<String> {
    let mut failed = Vec::new();
    for item in drift.privacy.iter().filter_map(|id| privacy::item(id)) {
        privacy::set(ctx, reg, host, item, true);
        if !privacy::is_protected(item, reg) {
            failed.push(item.id.to_string());
        }
    }
    let opened = if drift.apps.is_empty() { Default::default() } else { apps::opened_by(reg) };
    for id in &drift.apps {
        if opened.contains_key(&id.to_lowercase()) {
            continue; // removing it would reset what opens these files
        }
        if let Err(e) = apps::remove(ctx, reg, host, id) {
            ctx.log(&format!("guard: {id}: {e}"));
            failed.push(id.clone());
        }
    }
    failed
}

/// What Guard may put back without asking, and what only the user knows. An app that is there again although Windows was
/// not updated since the last look was most likely installed by the user: nobody wants it to disappear every noon.
pub fn without_asking(found: &Found) -> (Found, Drift) {
    if found.build_changed {
        return (found.clone(), Drift::default());
    }
    let (Drift { privacy, apps, build }, build_changed) = (found.drift.clone(), found.build_changed);
    let asked = Drift { privacy: Vec::new(), apps, build: build.clone() };
    (Found { drift: Drift { privacy, apps: Vec::new(), build }, build_changed }, asked)
}

/// The user wants it the way it is now: Guard does not watch these any more.
pub fn leave(state: &mut State, drift: &Drift) {
    if let Some(watched) = &mut state.privacy {
        watched.retain(|id| !drift.privacy.contains(id));
    }
    state.apps.retain(|id| !drift.apps.contains(id));
    state.pending = None;
}

/// The user has been told about this and has not answered yet.
pub fn is_known(state: &State, drift: &Drift) -> bool {
    state.pending.as_ref().is_some_and(|p| (&p.privacy, &p.apps) == (&drift.privacy, &drift.apps))
}

/// Write the look down.
pub fn record(state: &mut State, found: &Found, fixed: bool) {
    state.last_run = settings::now();
    state.last_build.clone_from(&found.drift.build);
    state.looks.insert(0, Look { t: state.last_run.clone(), back: found.drift.count() });
    state.looks.truncate(LOOKS);
    let known = is_known(state, &found.drift);
    let drifted = found.drift.count() > 0;
    if drifted && (!known || fixed) {
        let event =
            Event { t: state.last_run.clone(), build_changed: found.build_changed, fixed, drift: found.drift.clone() };
        state.events.insert(0, event);
        state.events.truncate(KEEP);
    }
    state.pending = (drifted && !fixed).then(|| found.drift.clone());
}

fn task() -> String {
    format!(r"\{} Guard", ctx::DATA_NAME)
}

/// The scheduled task is there and switched on.
pub fn is_scheduled(host: &impl Host) -> bool {
    host.task(&task()).is_some_and(|xml| !host::is_switched_off(&xml))
}

/// The task starts this program: a portable Sweep may have been moved to another folder.
pub fn starts(host: &impl Host, program: &str) -> bool {
    host.task(&task()).is_some_and(|xml| host::is_up_to_date(&xml, program))
}

/// Three minutes after sign-in and every day at noon, with administrator rights.
pub fn schedule(host: &impl Host, program: &str, on: bool) -> io::Result<()> {
    let name = task();
    if !on {
        return if host.task(&name).is_some() { host.delete_task(&name) } else { Ok(()) };
    }
    let user = host::current_user();
    let triggers = format!(
        "<LogonTrigger><UserId>{}</UserId><Delay>PT3M</Delay></LogonTrigger>\
         <CalendarTrigger><StartBoundary>2026-01-01T12:00:00</StartBoundary>\
         <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger>",
        host::escaped(&user)
    );
    let own = OwnTask { program, arguments: LOOK, user: &user, admin: true, triggers: &triggers, minutes: 4 * 60 };
    host.save_task(&name, &own.xml())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::host::fake::FakeHost;
    use crate::registry::{MemoryRegistry, Value};

    const BUILD: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";

    #[test]
    fn windows_brings_things_back() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let (r, h) = (MemoryRegistry::default(), FakeHost::default());
        let set = |id: &str, on| privacy::set(&c, &r, &h, privacy::item(id).unwrap(), on);
        r.set(BUILD, "CurrentBuild", &Value::Text("26100".into())).unwrap();
        set("adid", true);

        let mut s = State::default();
        first_look(&mut s, &r);
        assert_eq!(s.privacy.as_ref().unwrap().iter().collect::<Vec<_>>(), ["adid"]);
        set("tips", true);
        first_look(&mut s, &r);
        assert_eq!(s.privacy.as_ref().unwrap().len(), 1, "only the first look decides");
        remember(&mut s, "tips", true);
        remember(&mut s, "copilot", true);
        remember(&mut s, "copilot", false);
        s.apps.insert("king.com.CandyCrushSaga".into());

        let found = look(&c, &mut s, &r, &h);
        assert_eq!(found.drift.count(), 0);
        record(&mut s, &found, false);
        assert!(s.events.is_empty() && s.pending.is_none() && !s.last_run.is_empty());
        assert_eq!(s.looks.len(), 1);

        // an update of Windows
        r.set(BUILD, "CurrentBuild", &Value::Text("26200".into())).unwrap();
        set("tips", false);
        let h = h.with_packages(&["king.com.CandyCrushSaga", "Microsoft.BingNews"]);
        let found = look(&c, &mut s, &r, &h);
        assert_eq!((found.drift.privacy.as_slice(), found.drift.apps.len()), (["tips".to_string()].as_slice(), 1));
        assert!(found.build_changed);
        record(&mut s, &found, false);
        let again = look(&c, &mut s, &r, &h);
        record(&mut s, &again, false);
        assert_eq!((s.events.len(), s.pending.as_ref().map(Drift::count)), (1, Some(2)), "the same news only once");

        let mut left = s.clone();
        leave(&mut left, &found.drift);
        assert!(left.pending.is_none() && look(&c, &mut left, &r, &h).drift.count() == 0, "left the way it is");
        assert!(left.privacy.as_ref().unwrap().contains("adid"), "the rest is still watched");

        assert!(fix(&c, &found.drift, &r, &h).is_empty());
        assert_eq!(h.packages(), ["Microsoft.BingNews"], "an app nobody removed stays");
        record(&mut s, &found, true);
        assert!(s.pending.is_none() && s.events[0].fixed);
        assert_eq!(look(&c, &mut s, &r, &h).drift.count(), 0);
    }

    #[test]
    fn an_app_the_user_installed_again_is_asked_about() {
        let drift = Drift { privacy: vec!["tips".into()], apps: vec!["Microsoft.GamingApp".into()], build: "1".into() };
        let (own, asked) = without_asking(&Found { drift: drift.clone(), build_changed: true });
        assert_eq!((own.drift.count(), asked.count()), (2, 0), "Windows was updated and brought both back");
        let (own, asked) = without_asking(&Found { drift, build_changed: false });
        assert_eq!((own.drift.apps.len(), own.drift.privacy.len()), (0, 1));
        assert_eq!((asked.apps.len(), asked.privacy.len()), (1, 0));
    }

    #[test]
    fn an_app_that_opens_files_again_is_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        let h = FakeHost::default().with_packages(&["Microsoft.ZuneMusic"]);
        let text = |s: &str| Value::Text(s.into());
        let choice = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.mp4\UserChoice";
        r.set(choice, "ProgId", &text("AppX1")).unwrap();
        r.set(r"HKCU\Software\Classes\AppX1\Application", "AppUserModelID", &text("Microsoft.ZuneMusic_8!A")).unwrap();
        let mut s = State { apps: ["Microsoft.ZuneMusic".to_string()].into(), ..State::default() };
        assert_eq!(look(&c, &mut s, &r, &h).drift.count(), 0);
        assert!(s.apps.is_empty());
        let drift = Drift { apps: vec!["Microsoft.ZuneMusic".into()], ..Drift::default() };
        assert!(fix(&c, &drift, &r, &h).is_empty());
        assert_eq!(h.packages().len(), 1);
    }

    #[test]
    fn its_scheduled_task() {
        let h = FakeHost::default();
        assert!(!is_scheduled(&h));
        schedule(&h, r"C:\Program Files\Sweep\sweep.exe", true).unwrap();
        assert!(is_scheduled(&h));
        let xml = h.task(&task()).unwrap();
        assert!(starts(&h, r"C:\Program Files\Sweep\sweep.exe") && !starts(&h, r"D:\sweep.exe"));
        h.save_task(&task(), &xml.replace("PT4H", "PT10M")).unwrap();
        assert!(
            !starts(&h, r"C:\Program Files\Sweep\sweep.exe"),
            "the one of Sweep 2.3 has no time to wait for a game"
        );
        assert!(xml.contains("<Delay>PT3M</Delay>") && xml.contains("<Arguments>--guard</Arguments>"));
        schedule(&h, "", false).unwrap();
        schedule(&h, "", false).unwrap();
        assert!(!is_scheduled(&h));
    }
}
