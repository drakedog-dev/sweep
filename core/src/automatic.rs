//! What Sweep does without its window, started by the scheduled tasks the user switched on.

use std::time::Duration;

use crate::host::Host;
use crate::quarantine::Moved;
use crate::registry::Registry;
use crate::{Ctx, Job, Lang, guard, history, junk, quarantine, settings, sys};

/// A game or a film on the whole screen is not disturbed: what the scheduled tasks start waits until it is over, three hours
/// at most.
pub fn wait_for_the_screen(ctx: &Ctx) {
    wait_while(&sys::is_screen_taken, Duration::from_secs(20), 3 * 180, ctx);
}

fn wait_while(taken: &dyn Fn() -> bool, pause: Duration, times: usize, ctx: &Ctx) {
    let waited = (0..times).take_while(|_| taken()).inspect(|_| std::thread::sleep(pause)).count();
    if waited > 0 {
        ctx.log(&format!("something took the whole screen, waited {} s", waited as u64 * pause.as_secs()));
    }
}

/// `sweep.exe --auto`: the weekly cleaning, with the ticks of the Junk page. The Recycle Bin is never emptied here:
/// it does not go through quarantine.
pub fn clean(ctx: &Ctx, reg: &impl Registry) -> Moved {
    let settings = settings::load(ctx);
    let session = quarantine::new_session(ctx);
    let mut done = Moved::default();
    for c in junk::CATEGORIES.iter().filter(|c| !c.for_good && *settings.junk.get(c.id).unwrap_or(&c.ticked)) {
        match junk::clean(ctx, c, &session, reg, &Job::silent()) {
            Ok(moved) => done += moved,
            Err(e) => ctx.log(&format!("weekly cleaning: {}: {e}", c.id)),
        }
    }
    if settings.auto_purge {
        quarantine::purge(ctx, Some(quarantine::KEEP));
    }
    if done.items > 0 {
        let freed = Some(done.bytes as f64);
        history::add(ctx, history::Entry { freed, session: session.clone(), ..history::Entry::new("clean") });
    }
    ctx.log(&format!("weekly cleaning {session}: {} files, {} bytes", done.items, done.bytes));
    done
}

/// What to tell the user in a Windows notification; a click opens Guard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: &'static str,
    pub text: String,
}

/// `sweep.exe --guard`: a look at what Windows has brought back.
pub fn watch(ctx: &Ctx, reg: &impl Registry, host: &impl Host) -> Option<Notice> {
    let mut settings = settings::load(ctx);
    if !settings.guard.enabled {
        return None;
    }
    let found = guard::look(ctx, &mut settings.guard, reg, host);
    let lang = if settings.lang == "en" { Lang::En } else { Lang::Ru };
    let notice = act(ctx, &mut settings.guard, reg, host, found, sys::is_admin(), lang);
    settings::save(ctx, &settings);
    notice
}

/// Puts back what may be put back without asking, writes the look down and says what has happened.
fn act(
    ctx: &Ctx,
    state: &mut guard::State,
    reg: &impl Registry,
    host: &impl Host,
    found: guard::Found,
    admin: bool,
    lang: Lang,
) -> Option<Notice> {
    let (own, asked) = guard::without_asking(&found);
    let may = state.auto && admin && own.drift.count() > 0;
    let fixed = may && guard::fix(ctx, &own.drift, reg, host).is_empty();
    ctx.log(&format!("guard: {found:?}, fixed: {fixed}"));
    // One question is asked once, not at every look
    if !fixed {
        let news = found.drift.count() > 0 && !guard::is_known(state, &found.drift);
        guard::record(state, &found, false);
        return news.then(|| notice(lang, &found, false));
    }
    let known = guard::is_known(state, &asked);
    guard::record(state, &own, true);
    if asked.count() == 0 {
        return Some(notice(lang, &own, true));
    }
    state.pending = Some(asked.clone());
    Some(match known {
        true => notice(lang, &own, true),
        false => notice(lang, &guard::Found { drift: asked, build_changed: false }, false),
    })
}

fn notice(lang: Lang, found: &guard::Found, fixed: bool) -> Notice {
    let (n, build) = (found.drift.count(), &found.drift.build);
    let text = match (lang, fixed) {
        (Lang::Ru, true) => format!("Windows вернула то, что вы отключили (пунктов: {n}). Sweep снова всё отключил."),
        (Lang::Ru, false) => {
            format!("Windows вернула то, что вы отключили (пунктов: {n}). Нажмите, чтобы вернуть как было.")
        }
        (Lang::En, true) => {
            format!("Windows brought back what you disabled ({n} items). Sweep switched it off again.")
        }
        (Lang::En, false) => format!("Windows brought back what you disabled ({n} items). Click to put it back."),
    };
    let after = match lang {
        _ if !found.build_changed => String::new(),
        Lang::Ru => format!("После обновления Windows до сборки {build}. "),
        Lang::En => format!("After the Windows update to build {build}. "),
    };
    Notice { title: if lang == Lang::Ru { "Sweep: Страж" } else { "Sweep Guard" }, text: after + &text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::FakeHost;
    use crate::registry::MemoryRegistry;
    use crate::{Env, privacy};

    #[test]
    fn a_game_is_not_disturbed() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let looks = std::cell::Cell::new(0);
        let for_three_looks = || looks.replace(looks.get() + 1) < 3;
        wait_while(&for_three_looks, Duration::ZERO, 10, &c);
        assert_eq!(looks.get(), 4, "until it is over");
        looks.set(0);
        wait_while(&|| looks.replace(looks.get() + 1) < 99, Duration::ZERO, 10, &c);
        assert_eq!(looks.get(), 10, "but not for ever");
    }

    #[test]
    fn guard_asks_before_it_removes_an_app_again() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        let h = FakeHost::default().with_packages(&["Microsoft.GamingApp"]);
        let mut s = guard::State { auto: true, ..guard::State::default() };
        guard::remember(&mut s, "adid", true);
        s.apps.insert("Microsoft.GamingApp".into());
        let look = |s: &mut guard::State, build_changed| {
            let found = guard::Found { build_changed, ..guard::look(&c, s, &r, &h) };
            act(&c, s, &r, &h, found, true, Lang::En)
        };
        let said = look(&mut s, false).unwrap();
        assert!(privacy::is_protected(privacy::item("adid").unwrap(), &r), "the switch goes back by itself");
        assert_eq!(h.packages(), ["Microsoft.GamingApp"], "the app waits for an answer");
        assert!(said.text.contains("Click") && s.pending.as_ref().unwrap().apps.len() == 1 && s.events[0].fixed);
        assert!(look(&mut s, false).is_none(), "one question is asked once");
        assert!(look(&mut s, true).unwrap().text.contains("switched it off again"));
        assert!(h.packages().is_empty() && s.pending.is_none(), "after an update of Windows nobody has to ask");
        assert!(look(&mut s, false).is_none());
    }

    #[test]
    fn the_weekly_cleaning_keeps_to_the_ticks() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 86400);
        std::fs::create_dir_all(&c.env.temp).unwrap();
        let file = c.env.temp.join("old.tmp");
        let make = || {
            std::fs::write(&file, "12345").unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        };
        make();
        let mut s = settings::Settings::default();
        s.junk.insert("temp".into(), false);
        settings::save(&c, &s);
        clean(&c, &MemoryRegistry::default());
        assert!(file.exists() && history::load(&c).is_empty(), "unticked by the user");
        s.junk.clear();
        settings::save(&c, &s);
        assert_eq!(clean(&c, &MemoryRegistry::default()).bytes, 5);
        assert!(!file.exists());
        assert_eq!(history::load(&c)[0].kind, "clean");
    }

    #[test]
    fn guard_speaks_only_when_there_is_something_to_say() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let (r, h) = (MemoryRegistry::default(), FakeHost::default());
        let mut s = settings::Settings::default();
        s.guard.privacy = Some(["adid".to_string()].into());
        settings::save(&c, &s);
        assert!(watch(&c, &r, &h).is_none(), "it is off");
        s.guard.enabled = true;
        settings::save(&c, &s);
        let said = watch(&c, &r, &h).unwrap();
        assert!(said.text.starts_with("Windows вернула") && said.text.contains("пунктов: 1"));
        assert_eq!(settings::load(&c).guard.pending.unwrap().privacy, ["adid"]);
        privacy::set(&c, &r, &h, privacy::item("adid").unwrap(), true);
        assert!(watch(&c, &r, &h).is_none());
        assert!(settings::load(&c).guard.pending.is_none());
    }
}
