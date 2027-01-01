//! The nine kinds of junk Sweep cleans, what belongs to each, and the cleaning itself.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::games;
use crate::keep::Keep;
use crate::quarantine::{self, Moved};
use crate::registry::Registry;
use crate::wild::Pattern;
use crate::{Ctx, Env, Job, Text, firefox, fsx, sys, work};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Temp,
    Bin,
    Thumbs,
    #[serde(rename = "wu")]
    WindowsUpdate,
    Dumps,
    Logs,
    Cache,
    History,
    Cookies,
}

pub struct Category {
    pub kind: Kind,
    /// The name of its folder in quarantine, the same as in Sweep 1.x.
    pub id: &'static str,
    pub name: Text,
    pub hint: Text,
    /// Ticked unless the user decides otherwise.
    pub ticked: bool,
    /// Younger items stay: a running installer or program may still need what it unpacked today.
    pub min_age_days: u32,
    /// Cannot be returned from quarantine. The interface says so before the click.
    pub for_good: bool,
}

const fn cat(kind: Kind, id: &'static str, ticked: bool, min_age_days: u32, name: Text, hint: Text) -> Category {
    Category { kind, id, name, hint, ticked, min_age_days, for_good: matches!(kind, Kind::Bin) }
}

pub const CATEGORIES: [Category; 9] = [
    cat(
        Kind::Temp,
        "temp",
        true,
        1,
        Text::new("Временные файлы", "Temporary files"),
        Text::new(
            "Папки Temp пользователя и Windows, файлы старше суток. Проекты и документы остаются",
            "User and Windows Temp folders, files older than a day. Projects and documents stay",
        ),
    ),
    cat(
        Kind::Bin,
        "bin",
        false,
        0,
        Text::new("Корзина", "Recycle Bin"),
        Text::new("Очищается без карантина, вернуть будет нельзя", "Emptied without quarantine, cannot be undone"),
    ),
    cat(
        Kind::Thumbs,
        "thumbs",
        true,
        0,
        Text::new("Кэш эскизов Проводника", "Explorer thumbnail cache"),
        Text::new("Картинки предпросмотра, Windows создаёт их заново", "Preview images, Windows rebuilds them"),
    ),
    cat(
        Kind::WindowsUpdate,
        "wu",
        true,
        0,
        Text::new("Кэш обновлений Windows", "Windows Update cache"),
        Text::new("Установщики уже установленных обновлений", "Installers of updates already applied"),
    ),
    cat(
        Kind::Dumps,
        "dumps",
        true,
        0,
        Text::new("Отчёты о сбоях", "Crash reports"),
        Text::new("Файлы о сбоях программ, нужны только разработчикам", "Crash files, useful only to developers"),
    ),
    cat(
        Kind::Logs,
        "logs",
        true,
        30,
        Text::new("Старые журналы Windows", "Old Windows logs"),
        Text::new("Логи установки и обслуживания старше 30 дней", "Setup and servicing logs older than 30 days"),
    ),
    cat(
        Kind::Cache,
        "cache",
        true,
        0,
        Text::new("Кэш браузеров", "Browser caches"),
        Text::new(
            "Chrome, Edge, Firefox и другие браузеры на этом компьютере. Лучше их закрыть",
            "Chrome, Edge, Firefox and other browsers on this PC. Better close them first",
        ),
    ),
    cat(
        Kind::History,
        "history",
        false,
        0,
        Text::new("История браузеров", "Browser history"),
        Text::new(
            "Посещённые сайты, загрузки, подсказки адресной строки во всех браузерах. Пароли, закладки, автозаполнение \
             и открытые вкладки не трогаются. Закройте браузеры",
            "Visited sites, downloads list, address bar suggestions in every browser. Passwords, bookmarks, autofill and \
             open tabs stay. Close browsers first",
        ),
    ),
    cat(
        Kind::Cookies,
        "cookies",
        false,
        0,
        Text::new("Куки браузеров", "Browser cookies"),
        Text::new(
            "Выйдете из всех сайтов. По умолчанию выключено",
            "You will be signed out of all sites. Off by default",
        ),
    ),
];

/// Where browsers built on Chromium keep their profiles, inside `%LOCALAPPDATA%`.
const CHROMIUM: [&str; 8] = [
    r"Google\Chrome\User Data",
    r"Microsoft\Edge\User Data",
    r"Yandex\YandexBrowser\User Data",
    r"BraveSoftware\Brave-Browser\User Data",
    r"Vivaldi\User Data",
    r"Chromium\User Data",
    r"Opera Software\Opera Stable",
    r"Opera Software\Opera GX Stable",
];
const CHROMIUM_CACHE: [&str; 5] =
    [r"Cache\*", r"Code Cache\*", r"GPUCache\*", r"Service Worker\CacheStorage\*", r"Media Cache\*"];
/// History lives in these files of a profile. Passwords (Login Data), bookmarks, autofill and cards (Web Data),
/// extensions, settings and open tabs (Sessions) are never touched.
const CHROMIUM_HISTORY: [&str; 12] = [
    "History",
    "History-journal",
    "Visited Links",
    "Top Sites",
    "Top Sites-journal",
    "Shortcuts",
    "Shortcuts-journal",
    "Network Action Predictor",
    "Network Action Predictor-journal",
    "History Provider Cache",
    "Media History",
    "Media History-journal",
];

/// The places of a category. Empty for the Recycle Bin, which Windows empties itself.
pub fn patterns(env: &Env, kind: Kind) -> Vec<Pattern> {
    let local = |rest: &str| Pattern::new(&env.local_app_data, rest);
    let windows = |rest: &str| Pattern::new(&env.windows, rest);
    // Every browser keeps its profiles in subfolders, Opera keeps one right there
    let chromium = |files: &[&str]| -> Vec<Pattern> {
        CHROMIUM
            .iter()
            .flat_map(|b| files.iter().flat_map(move |f| [format!(r"{b}\*\{f}"), format!(r"{b}\{f}")]))
            .map(|p| local(&p))
            .collect()
    };
    match kind {
        Kind::Bin => Vec::new(),
        Kind::Temp => vec![Pattern::new(&env.temp, "*"), windows(r"Temp\*")],
        Kind::Thumbs => vec![local(r"Microsoft\Windows\Explorer\thumbcache_*.db")],
        Kind::WindowsUpdate => vec![windows(r"SoftwareDistribution\Download\*")],
        Kind::Dumps => vec![
            local(r"CrashDumps\*"),
            windows(r"Minidump\*"),
            Pattern::new(&env.program_data, r"Microsoft\Windows\WER\ReportQueue\*"),
            Pattern::new(&env.program_data, r"Microsoft\Windows\WER\ReportArchive\*"),
        ],
        Kind::Logs => vec![windows(r"Logs\CBS\*.log"), windows(r"Logs\DISM\*.log"), windows(r"Panther\*.log")],
        Kind::Cache => {
            let mut all = chromium(&CHROMIUM_CACHE);
            all.push(local(r"Mozilla\Firefox\Profiles\*\cache2\*"));
            all.push(local(r"Mozilla\Firefox\Profiles\*\startupCache\*"));
            all
        }
        Kind::History => chromium(&CHROMIUM_HISTORY),
        Kind::Cookies => {
            let mut all = chromium(&[r"Network\Cookies*"]);
            all.push(Pattern::new(&env.app_data, r"Mozilla\Firefox\Profiles\*\cookies.sqlite*"));
            all
        }
    }
}

/// What a category holds right now: files and folders that may go.
pub fn items(ctx: &Ctx, category: &Category, reg: &impl Registry) -> Vec<PathBuf> {
    if category.kind == Kind::WindowsUpdate
        && let Some(why) = windows_update_busy(reg)
    {
        ctx.log(&format!("junk: Windows Update cache kept, {why}"));
        return Vec::new();
    }
    let mut found = Vec::new();
    for p in patterns(&ctx.env, category.kind) {
        if p.is_safe() {
            found.extend(p.expand());
        } else {
            ctx.log(&format!("junk: pattern skipped, its folder is unknown: {}\\{}", p.base.display(), p.rest));
        }
    }
    let keep = Keep::load(ctx);
    found.retain(|p| !keep.has(p));
    // A link frees nothing, and moving it would break whatever it was made for
    found.retain(|p| std::fs::symlink_metadata(p).is_ok_and(|m| !m.is_symlink()));
    if category.min_age_days > 0 {
        let age = Duration::from_secs(u64::from(category.min_age_days) * 86400);
        let limit = SystemTime::now().checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH);
        found.retain(|p| fsx::older_than(p, limit));
    }
    if category.kind == Kind::Temp {
        // Some people unpack an archive there and go on working in it. Recordings and the like are mostly left by programs,
        // but they get a month
        let month = SystemTime::now().checked_sub(Duration::from_secs(30 * 86400)).unwrap_or(SystemTime::UNIX_EPOCH);
        found.retain(|p| match work::inside(p) {
            work::Inside::Nothing => true,
            work::Inside::Perhaps => fsx::older_than(p, month),
            _ => false,
        });
        found.retain(|p| !games::holds_shaders(p));
        // Some programs unpack themselves there and go on for days
        found.retain(|p| fsx::running_from(p).is_none());
    }
    let pending = sys::pending_renames(reg);
    found.retain(|p| !waits_for_restart(p, &pending));
    found.sort();
    found.dedup();
    found
}

/// Windows will replace or delete this file, or something in this folder, at the next restart.
fn waits_for_restart(path: &Path, pending: &std::collections::HashSet<String>) -> bool {
    if pending.is_empty() {
        return false;
    }
    let path = path.to_string_lossy().to_lowercase();
    let inside = format!("{path}\\");
    pending.iter().any(|x| *x == path || x.starts_with(&inside))
}

/// Why the Windows Update cache must stay for now.
fn windows_update_busy(reg: &impl Registry) -> Option<&'static str> {
    if sys::update_waits_for_restart(reg) {
        return Some("an update waits for a restart");
    }
    let running = sys::process_names();
    let installing = ["tiworker.exe", "musnotificationux.exe", "wuauclt.exe"].iter().any(|p| running.contains(*p));
    installing.then_some("Windows is installing updates")
}

/// How much cleaning a category would free. Changes nothing.
pub fn scan(ctx: &Ctx, category: &Category, reg: &impl Registry) -> u64 {
    look(ctx, category, reg).bytes
}

/// What a category holds, for the list and the pane next to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub bytes: u64,
    pub files: u64,
    /// The same bytes by place, a browser or a folder; the largest first.
    pub parts: Vec<(Text, u64)>,
}

/// Everything a cleaning of this category would take, history of Firefox included.
pub fn files(ctx: &Ctx, category: &Category, reg: &impl Registry) -> Vec<PathBuf> {
    let mut found = items(ctx, category, reg);
    if category.kind == Kind::History {
        found.extend(firefox::databases(ctx));
    }
    found
}

/// Look through a category. Changes nothing.
pub fn look(ctx: &Ctx, category: &Category, reg: &impl Registry) -> Look {
    let mut look = Look::default();
    if category.kind == Kind::Bin {
        let bin = sys::recycle_bin(None);
        (look.bytes, look.files) = (bin.bytes, bin.items);
        return look;
    }
    for path in &files(ctx, category, reg) {
        let (bytes, files) = fsx::measure(path);
        look.bytes += bytes;
        look.files += files;
        if let Some(place) = place(&ctx.env, category.kind, path) {
            match look.parts.iter_mut().find(|(name, _)| *name == place) {
                Some((_, sum)) => *sum += bytes,
                None => look.parts.push((place, bytes)),
            }
        }
    }
    look.parts.retain(|(_, bytes)| *bytes > 0);
    look.parts.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    look
}

/// Names of the browsers, by a part of the path of their profiles.
const BROWSERS: [(&str, Text); 9] = [
    (r"google\chrome", Text::same("Chrome")),
    (r"microsoft\edge", Text::same("Edge")),
    (r"yandexbrowser", Text::new("Яндекс Браузер", "Yandex Browser")),
    (r"brave-browser", Text::same("Brave")),
    (r"vivaldi", Text::same("Vivaldi")),
    (r"chromium", Text::same("Chromium")),
    (r"opera gx stable", Text::same("Opera GX")),
    (r"opera stable", Text::same("Opera")),
    (r"mozilla\firefox", Text::same("Firefox")),
];

/// Which browser or folder a found item belongs to. Only for kinds that gather from several places.
fn place(env: &Env, kind: Kind, path: &Path) -> Option<Text> {
    match kind {
        Kind::Temp if path.starts_with(&env.windows) => Some(Text::new("Папка Temp Windows", "Windows Temp folder")),
        Kind::Temp => Some(Text::new("Ваша папка Temp", "Your Temp folder")),
        Kind::Dumps if path.starts_with(&env.windows) => Some(Text::new("Сбои Windows", "Windows crashes")),
        Kind::Dumps if path.starts_with(&env.local_app_data) => Some(Text::new("Сбои программ", "Program crashes")),
        Kind::Dumps => Some(Text::new("Отчёты об ошибках", "Error reports")),
        Kind::Cache | Kind::History | Kind::Cookies => {
            let path = path.to_string_lossy().to_lowercase().replace('/', r"\");
            BROWSERS.iter().find(|(part, _)| path.contains(part)).map(|(_, name)| *name)
        }
        _ => None,
    }
}

/// Clean a category: everything goes to quarantine, except the Recycle Bin, which is emptied for good.
pub fn clean(ctx: &Ctx, category: &Category, session: &str, reg: &impl Registry, job: &Job) -> std::io::Result<Moved> {
    if category.kind == Kind::Bin {
        let bin = sys::recycle_bin(None);
        sys::empty_recycle_bin(None)?;
        return Ok(Moved { bytes: bin.bytes, items: bin.items as usize, ..Moved::default() });
    }
    let items = items(ctx, category, reg);
    if category.kind != Kind::WindowsUpdate {
        let mut done = quarantine::stash(ctx, session, category.id, &items, job)?;
        if category.kind == Kind::History {
            done += clean_firefox(ctx, session);
        }
        return Ok(done);
    }
    if items.is_empty() {
        return Ok(Moved::default());
    }
    // The service keeps its folder open. It is started again only if it was running, also when moving fails
    let was_running = sys::stop_service("wuauserv").unwrap_or_else(|e| {
        ctx.log(&format!("junk: the Windows Update service was not stopped: {e}"));
        false
    });
    let done = quarantine::stash(ctx, session, category.id, &items, job);
    if was_running && let Err(e) = sys::start_service("wuauserv") {
        ctx.log(&format!("junk: the Windows Update service was not started again: {e}"));
    }
    done
}

fn clean_firefox(ctx: &Ctx, session: &str) -> Moved {
    let mut done = Moved::default();
    let databases = firefox::databases(ctx);
    if databases.is_empty() {
        return done;
    }
    if firefox::is_running() {
        ctx.log("junk: Firefox is open, its history was skipped");
        done.skipped = databases.len();
        return done;
    }
    for db in databases {
        match firefox::clean(ctx, &db, session) {
            Ok(bytes) => {
                done.bytes += bytes;
                done.items += 1;
            }
            Err(e) => {
                ctx.log(&format!("firefox {}: {e}", db.display()));
                done.skipped += 1;
            }
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quarantine::{new_session, restore};
    use crate::registry::{MemoryRegistry, Value};
    use std::fs;

    const DAY: u64 = 86400;

    fn setup() -> (tempfile::TempDir, Ctx) {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        (t, c)
    }

    fn put(path: PathBuf, text: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn age(path: &Path, days: u64) {
        let time = SystemTime::now() - Duration::from_secs(days * DAY);
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    fn category(kind: Kind) -> &'static Category {
        CATEGORIES.iter().find(|c| c.kind == kind).unwrap()
    }

    #[test]
    fn every_place_is_safe_and_the_icon_cache_is_not_among_them() {
        let (_t, c) = setup();
        for cat in &CATEGORIES {
            for p in patterns(&c.env, cat.kind) {
                assert!(p.is_safe(), "{p:?}");
                assert!(!p.rest.to_lowercase().contains("iconcache"));
            }
            // without the folders of Windows nothing is looked for, instead of looking from the root of the drive
            assert!(patterns(&Env::default(), cat.kind).iter().all(|p| !p.is_safe()));
        }
        let kept = ["login data", "web data", "bookmarks", "preferences", "sessions", "extensions"];
        for p in patterns(&c.env, Kind::History).iter().chain(&patterns(&c.env, Kind::Cache)) {
            assert!(!kept.iter().any(|k| p.rest.to_lowercase().ends_with(k)), "{p:?}");
        }
    }

    #[test]
    fn todays_temporary_files_and_those_waiting_for_a_restart_stay() {
        let (_t, c) = setup();
        let old = put(c.env.temp.join("old.tmp"), "12345");
        let fresh = put(c.env.temp.join("fresh.tmp"), "1");
        let waits = put(c.env.temp.join("waits.tmp"), "1");
        let win = put(c.env.windows.join("Temp/w.tmp"), "123");
        for p in [&old, &waits, &win] {
            age(p, 3);
        }
        let reg = MemoryRegistry::default();
        let list = vec![format!(r"\??\{}", waits.display()), String::new()];
        reg.set(
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager",
            "PendingFileRenameOperations",
            &Value::Multi(list),
        )
        .unwrap();
        let temp = category(Kind::Temp);
        let mut expected = vec![old.clone(), win.clone()];
        expected.sort();
        assert_eq!(items(&c, temp, &reg), expected);
        assert_eq!(scan(&c, temp, &reg), 8);
        let s = new_session(&c);
        let done = clean(&c, temp, &s, &reg, &Job::silent()).unwrap();
        assert_eq!((done.bytes, done.items), (8, 2));
        assert!(!old.exists() && fresh.exists() && waits.exists());
        assert_eq!(restore(&c, &s).unwrap().items, 2);
        assert!(old.exists() && win.exists());
    }

    #[test]
    fn projects_and_documents_in_temp_stay() {
        let (_t, c) = setup();
        put(c.env.temp.join("installer/deep/setup.dll"), "12345");
        put(c.env.temp.join("loose.tmp"), "x");
        for kept in ["site/.git/HEAD", "unpacked/lesson/Plan.docx", "Report.xlsx"] {
            put(c.env.temp.join(kept), "x");
        }
        let temp = Category { ..cat(Kind::Temp, "temp", true, 0, Text::new("", ""), Text::new("", "")) };
        let got = items(&c, &temp, &MemoryRegistry::default());
        assert_eq!(got, [c.env.temp.join("installer"), c.env.temp.join("loose.tmp")]);
    }

    #[test]
    fn browsers_lose_history_and_keep_everything_else() {
        let (_t, c) = setup();
        let chrome = c.env.local_app_data.join("Google/Chrome/User Data/Default");
        let opera = c.env.local_app_data.join("Opera Software/Opera Stable");
        for profile in [&chrome, &opera] {
            for f in
                ["History", "Visited Links", "Login Data", "Web Data", "Bookmarks", "Sessions/Session_1", "Cache/f_1"]
            {
                put(profile.join(f), "1234");
            }
        }
        let s = new_session(&c);
        let reg = MemoryRegistry::default();
        assert_eq!(scan(&c, category(Kind::History), &reg), 16);
        clean(&c, category(Kind::History), &s, &reg, &Job::silent()).unwrap();
        for profile in [&chrome, &opera] {
            assert!(!profile.join("History").exists() && !profile.join("Visited Links").exists());
            for f in ["Login Data", "Web Data", "Bookmarks", "Sessions/Session_1", "Cache/f_1"] {
                assert!(profile.join(f).exists(), "{f}");
            }
        }
        assert_eq!(restore(&c, &s).unwrap().items, 4);
    }

    #[test]
    fn a_look_says_where_it_comes_from() {
        let (_t, c) = setup();
        let reg = MemoryRegistry::default();
        put(c.env.local_app_data.join("Google/Chrome/User Data/Default/Cache/f_1"), "12345");
        put(c.env.local_app_data.join("Google/Chrome/User Data/Default/Cache/sub/f_2"), "12345");
        put(c.env.local_app_data.join("Opera Software/Opera GX Stable/Cache/f_1"), "123");
        put(c.env.local_app_data.join("Mozilla/Firefox/Profiles/x.default/cache2/f_1"), "12");
        let got = look(&c, category(Kind::Cache), &reg);
        assert_eq!((got.bytes, got.files), (15, 4));
        let parts: Vec<_> = got.parts.iter().map(|(name, bytes)| (name.en, *bytes)).collect();
        assert_eq!(parts, [("Chrome", 10), ("Opera GX", 3), ("Firefox", 2)]);
        for p in [c.env.temp.join("a.tmp"), c.env.windows.join("Temp/b.tmp")] {
            age(&put(p, "1234"), 3);
        }
        let got = look(&c, category(Kind::Temp), &reg);
        assert_eq!((got.bytes, got.parts.len()), (8, 2));
    }

    #[test]
    fn the_update_cache_waits_for_the_restart() {
        let (_t, c) = setup();
        put(c.env.windows.join("SoftwareDistribution/Download/a.cab"), "12");
        let reg = MemoryRegistry::default();
        let wu = category(Kind::WindowsUpdate);
        if windows_update_busy(&reg).is_none() {
            assert_eq!(scan(&c, wu, &reg), 2); // on a real PC an update may be installing right now
        }
        reg.set(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
            "",
            &Value::Number(1),
        )
        .unwrap();
        assert_eq!(scan(&c, wu, &reg), 0);
    }

    #[cfg(unix)]
    #[test]
    fn links_in_temp_are_left_alone() {
        let (t, c) = setup();
        let outside = put(t.path().join("documents/file"), "12345");
        fs::create_dir_all(&c.env.temp).unwrap();
        std::os::unix::fs::symlink(outside.parent().unwrap(), c.env.temp.join("link")).unwrap();
        let mut temp = Category { ..cat(Kind::Temp, "temp", true, 0, Text::new("", ""), Text::new("", "")) };
        temp.min_age_days = 0;
        assert!(items(&c, &temp, &MemoryRegistry::default()).is_empty());
    }
}
