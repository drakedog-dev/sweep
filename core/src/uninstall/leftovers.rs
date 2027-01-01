//! What programs leave behind: folders, shortcuts, registry keys, startup entries, scheduled tasks and services.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::names;
use crate::games;
use crate::host::{self, Host};
use crate::keep::Keep;
use crate::programs::{self, Program};
use crate::regclean::{is_dead_command, is_gone, program_of};
use crate::registry::Registry;
use crate::shortcut::Target;
use crate::startup::shell_folder;
use crate::work::{self, Inside};
use crate::{Ctx, Env, fsx, shortcut, sys};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Folder,
    Shortcut,
    /// A registry key.
    Key,
    /// A startup entry: a value of a Run key, written `key\name`.
    Startup,
    Task,
    Service,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Leftover {
    pub kind: Kind,
    /// Surely the program's own. The rest only looks like it and is not ticked.
    #[serde(rename = "exact", serialize_with = "exact")]
    unsure: bool,
    /// The program's own, but with something in it that the user may have made. Not ticked either.
    pub personal: bool,
    pub path: String,
    pub bytes: u64,
}

fn exact<S: serde::Serializer>(unsure: &bool, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_bool(!unsure)
}

impl Leftover {
    pub fn is_exact(&self) -> bool {
        !self.unsure
    }
}

#[derive(Default)]
struct Pile(Vec<Leftover>);

impl Pile {
    fn add(&mut self, kind: Kind, path: impl Into<String>, exact: bool) {
        let path = path.into();
        if let Some(known) = self.0.iter_mut().find(|l| l.kind == kind && l.path.to_lowercase() == path.to_lowercase())
        {
            known.unsure &= !exact || known.personal;
            return;
        }
        let bytes = if matches!(kind, Kind::Folder | Kind::Shortcut) { fsx::size(Path::new(&path)) } else { 0 };
        self.0.push(Leftover { kind, unsure: !exact, personal: false, path, bytes });
    }

    fn mark_personal(&mut self, kind: Kind, path: &str) {
        for l in self.0.iter_mut().filter(|l| l.kind == kind && l.path.to_lowercase() == path.to_lowercase()) {
            (l.personal, l.unsure) = (true, true);
        }
    }

    /// In order, without folders that lie inside another folder of the list.
    fn done(mut self) -> Vec<Leftover> {
        let folders: Vec<(String, bool)> =
            self.0.iter().filter(|l| l.kind == Kind::Folder).map(|l| (l.path.clone(), l.unsure)).collect();
        self.0.retain(|l| {
            let covers =
                |(f, unsure): &(String, bool)| *f != l.path && *unsure == l.unsure && names::is_inside(&l.path, f);
            !matches!(l.kind, Kind::Folder | Kind::Shortcut) || !folders.iter().any(covers)
        });
        self.0.sort_by_cached_key(|l| (l.kind, l.unsure, l.path.to_lowercase()));
        self.0
    }
}

const RUN_KEYS: [&str; 4] = [
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
    r"HKCU\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
];
const SOFTWARE: [&str; 4] =
    [r"HKCU\Software", r"HKCU\Software\WOW6432Node", r"HKLM\SOFTWARE", r"HKLM\SOFTWARE\WOW6432Node"];
const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";

/// The Start menu of this user and of everyone, with everything in it, and the desktops, only what lies right there: folders
/// on a desktop are the user's.
fn places(reg: &impl Registry, names: [(&str, &str); 2]) -> Vec<PathBuf> {
    names.into_iter().filter_map(|(root, name)| shell_folder(reg, root, name)).collect()
}
const MENUS: [(&str, &str); 2] = [("HKCU", "Programs"), ("HKLM", "Common Programs")];
const DESKTOPS: [(&str, &str); 2] = [("HKCU", "Desktop"), ("HKLM", "Common Desktop")];

fn shortcuts(reg: &impl Registry) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let is_shortcut = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    for (place, deep) in
        places(reg, MENUS).iter().map(|p| (p, true)).chain(places(reg, DESKTOPS).iter().map(|p| (p, false)))
    {
        fsx::walk(place, &mut |path, md| {
            if md.is_file() && is_shortcut(path) {
                out.push(path.to_path_buf());
            }
            deep
        });
    }
    out
}

/// A folder of the Start menu with nothing but shortcuts in it.
fn only_shortcuts(folder: &Path) -> bool {
    let mut only = true;
    fsx::walk(folder, &mut |path, md| {
        let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        only &= md.is_dir() || matches!(end.as_str(), "lnk" | "url" | "ini");
        only
    });
    only
}

/// Somewhere near the top there is still a program to start.
fn has_program(folder: &Path) -> bool {
    let (top, mut found) = (folder.components().count(), false);
    fsx::walk(folder, &mut |path, md| {
        found |= md.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        !found && path.components().count() - top < 4
    });
    found
}

/// May this folder be taken for a leftover at all? Not when there is a project in it, not when it lies among the user's
/// files, and outside the usual places of programs not even when it holds a single document.
pub(super) fn may_go(env: &Env, folder: &Path) -> bool {
    let path = text(folder);
    let is_usual = || env.program_places().iter().any(|p| names::is_inside(&path, &text(p)));
    names::may_be_own_folder(env, &path)
        && match work::inside(folder) {
            Inside::Nothing | Inside::Perhaps => true,
            Inside::Documents => is_usual(),
            Inside::Project => false,
        }
}

fn subfolders(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Programs that a scheduled task starts.
fn commands(xml: &str) -> Vec<String> {
    let parts = xml.split("<Command>").skip(1).filter_map(|p| p.split_once("</Command>"));
    parts.map(|(command, _)| sys::expand_vars(&host::unescaped(command.trim()))).collect()
}

/// Services that are programs, with the command that starts them; drivers are left alone.
fn services(reg: &impl Registry) -> Vec<(String, String)> {
    let one = |name: String| {
        let key = format!(r"{SERVICES}\{name}");
        let is_program = reg.value(&key, "Type").and_then(|v| v.number()).is_some_and(|t| t & 0x30 != 0);
        let command = reg.value(&key, "ImagePath").filter(|_| is_program)?;
        Some((name, sys::expand_vars(command.text()?)))
    };
    reg.subkeys(SERVICES).into_iter().filter_map(one).collect()
}

/// Names of the services that live in the folder of the program.
pub(super) fn services_of(env: &Env, reg: &impl Registry, program: &Program) -> Vec<String> {
    let (mut found, home) = (services(reg), names::own_home(env, program));
    found.retain(|(_, command)| names::mentions(command, home));
    found.into_iter().map(|(name, _)| name).collect()
}

/// What Windows Installer remembers about a program. Its own removal takes these keys along; when they stay, the program
/// can be neither removed nor installed again.
fn installer_keys(reg: &impl Registry, program: &Program) -> Vec<String> {
    let code = programs::installer_code(&program.key).or_else(|| programs::installer_code(&program.uninstall));
    let Some(code) = code.filter(|_| program.msi) else { return Vec::new() };
    let users = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";
    let mut out: Vec<String> = [
        r"HKLM\SOFTWARE\Classes\Installer\Products",
        r"HKLM\SOFTWARE\Classes\Installer\Features",
        r"HKCU\Software\Microsoft\Installer\Products",
        r"HKCU\Software\Microsoft\Installer\Features",
    ]
    .map(|place| format!(r"{place}\{code}"))
    .into();
    out.extend(reg.subkeys(users).into_iter().map(|user| format!(r"{users}\{user}\Products\{code}")));
    out.retain(|key| reg.key_exists(key));
    out
}

/// What on the PC starts programs or points at them: read once, used for every program in question.
pub struct Traces {
    /// Shortcuts with the plain form of their name and their target.
    shortcuts: Vec<(PathBuf, String, Option<Target>)>,
    /// Folders of the Start menu.
    menus: Vec<PathBuf>,
    /// Scheduled tasks with the programs they start.
    tasks: Vec<(String, Vec<String>)>,
    services: Vec<(String, String)>,
}

impl Traces {
    pub fn read(reg: &impl Registry, host: &impl Host) -> Self {
        let shortcut = |file: PathBuf| {
            let name = names::plain(&file.file_stem().unwrap_or_default().to_string_lossy());
            let target = shortcut::read(&file);
            (file, name, target)
        };
        let task = |path: String| {
            let starts = host.task(&path).map(|xml| commands(&xml)).unwrap_or_default();
            (path, starts)
        };
        Self {
            shortcuts: shortcuts(reg).into_iter().map(shortcut).collect(),
            menus: places(reg, MENUS).iter().flat_map(|p| subfolders(p)).collect(),
            tasks: host.tasks().into_iter().map(task).collect(),
            services: services(reg),
        }
    }
}

/// Everything `program` left behind, or would leave. `others` are the programs that stay on the PC: what may be theirs
/// too is only offered, never ticked, and a folder that one of them lives in is not offered at all.
pub fn of(ctx: &Ctx, reg: &impl Registry, traces: &Traces, program: &Program, others: &[Program]) -> Vec<Leftover> {
    of_with(ctx, reg, traces, program, others, &is_gone)
}

fn of_with(
    ctx: &Ctx,
    reg: &impl Registry,
    traces: &Traces,
    program: &Program,
    others: &[Program],
    gone: &dyn Fn(&str) -> bool,
) -> Vec<Leftover> {
    let (env, keep) = (&ctx.env, Keep::load(ctx));
    let others: Vec<&Program> = others.iter().filter(|p| p.key != program.key).collect();
    let taken: BTreeSet<String> = others.iter().flat_map(|p| names::of(p)).collect();
    // The uninstaller of World of Warcraft lies in the folder of Battle.net, and a game may live in the folder of its launcher
    let is_home = |folder: &str| {
        let lives = |p: &&Program| !p.location.is_empty() && names::is_inside(&p.location, folder);
        others.iter().any(|p| lives(p) || names::mentions(&sys::expand_vars(&p.uninstall), folder))
    };
    let (own, publishers) = (names::of(program), names::publishers(program));
    let (full, in_publisher) = (names::full(program), names::in_publisher(program));
    // A name that only makes sense next to the publisher's says too little among the folders of all programs
    let sure = |name: &String| full.contains(name) && !taken.contains(name);
    // Saves and settings of a game lie outside its folder, under its name, in files called anything
    let (is_game, low) = (games::is_game(program), text(&env.user.join("AppData").join("LocalLow")));
    let location = names::own_home(env, program);
    if location.is_empty() && !program.location.is_empty() {
        ctx.log(&format!("uninstall {}: {} is not a folder of its own, left alone", program.name, program.location));
    }
    let mut out = Pile::default();

    let mut folder = |path: &Path, exact: bool, may_be_saves: bool| {
        if is_home(&text(path)) || keep.has(path) {
            return;
        }
        if !may_go(env, path) {
            ctx.log(&format!("uninstall {}: {} looks like somebody's work, left alone", program.name, path.display()));
            return;
        }
        let personal = may_be_saves || work::inside(path) != Inside::Nothing;
        out.add(Kind::Folder, text(path), exact && !personal);
        if personal {
            out.mark_personal(Kind::Folder, &text(path));
        }
    };
    if !location.is_empty() && Path::new(location).is_dir() {
        // Installed where the user wanted it: when the folder is not called like the program, it may be a folder of the
        // user that holds more than the program
        let is_usual = env.program_places().iter().any(|p| names::is_inside(location, &text(p)));
        let name = names::plain(names::last_part(location));
        let is_named = || names::in_publisher(&Program { location: String::new(), ..program.clone() }).contains(&name);
        let is_publishers = names::is_company(program, &name) && !is_named();
        // When the uninstaller of a game has done its work, what is left are saves, settings and add-ons
        let only_saves = is_game && !has_program(Path::new(location));
        folder(Path::new(location), (is_usual || is_named()) && !is_publishers, only_saves);
    }
    for place in env.program_places() {
        // Almost only games keep something in LocalLow
        let may_be_saves = is_game || names::is_inside(&text(&place), &low);
        for path in subfolders(&place) {
            let name = names::plain(names::last_part(&text(&path)));
            if own.contains(&name) {
                folder(&path, sure(&name), may_be_saves);
            } else if publishers.contains(&name) {
                // Publisher\Product: the publisher's folder itself stays
                for product in subfolders(&path) {
                    let name = names::plain(names::last_part(&text(&product)));
                    if in_publisher.contains(&name) {
                        folder(&product, !taken.contains(&name), may_be_saves);
                    }
                }
            } else if own.iter().any(|n| n.chars().count() >= 5 && name.starts_with(n.as_str())) {
                folder(&path, false, may_be_saves);
            }
        }
    }

    for base in SOFTWARE {
        // Many games keep their progress in the registry of the user
        let may_be_saves = is_game && base.starts_with("HKCU");
        let mut key = |key: String, exact: bool| {
            out.add(Kind::Key, &key, exact && !may_be_saves);
            if may_be_saves {
                out.mark_personal(Kind::Key, &key);
            }
        };
        for name in reg.subkeys(base) {
            let (path, name) = (format!(r"{base}\{name}"), names::plain(&name));
            if own.contains(&name) {
                key(path, sure(&name));
            } else if publishers.contains(&name) {
                for product in reg.subkeys(&path) {
                    let name = names::plain(&product);
                    if in_publisher.contains(&name) {
                        key(format!(r"{path}\{product}"), !taken.contains(&name));
                    }
                }
            }
        }
    }
    if !program.key.is_empty() && reg.key_exists(&program.key) {
        out.add(Kind::Key, &program.key, true); // the entry in "Installed apps" itself
    }
    for key in installer_keys(reg, program) {
        out.add(Kind::Key, key, true);
    }
    for key in RUN_KEYS {
        for (value, command) in reg.values(key) {
            let named = own.contains(&names::plain(&value));
            let points = command.text().is_some_and(|c| names::mentions(&sys::expand_vars(c), location));
            let alive = || command.text().is_some_and(|c| Path::new(&program_of(c)).is_file());
            if named || points {
                let sure = points || !taken.contains(&names::plain(&value)) && !alive();
                out.add(Kind::Startup, format!(r"{key}\{value}"), sure);
            }
        }
    }

    // A name of three letters says too little about a shortcut or a task
    let long: Vec<&String> = own.iter().filter(|n| n.chars().count() >= 4).collect();
    for (file, name, target) in &traces.shortcuts {
        let points = target.as_ref().is_some_and(|t| names::is_inside(&t.program, location));
        // Called like the program, but it opens a folder, a document or something else that is there
        let other = target.as_ref().is_some_and(|t| !t.is_program() || !gone(&t.program));
        if points || long.contains(&name) && !other {
            out.add(Kind::Shortcut, text(file), points || !taken.contains(name));
        }
    }
    for path in &traces.menus {
        let name = names::plain(names::last_part(&text(path)));
        if long.contains(&&name) && only_shortcuts(path) && !keep.has(path) {
            out.add(Kind::Folder, text(path), sure(&name));
        }
    }
    for (path, starts) in &traces.tasks {
        let points = starts.iter().any(|c| names::mentions(c, location));
        let name = names::plain(names::last_part(path));
        if points || (!is_windows_task(path) && long.iter().any(|n| name.starts_with(n.as_str()))) {
            out.add(Kind::Task, path, points);
        }
    }
    for (name, command) in &traces.services {
        if names::mentions(command, location) {
            out.add(Kind::Service, name, true);
        }
    }
    out.done()
}

fn is_windows_task(path: &str) -> bool {
    path.to_lowercase().starts_with(r"\microsoft\")
}

/// Traces of a program that is not on the PC any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gone {
    pub name: String,
    pub items: Vec<Leftover>,
}

impl Gone {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|l| l.bytes).sum()
    }
}

/// Programs that are gone and what is left of them, by name. Everything starts from something that points at a file
/// that surely does not exist: an entry in "Installed apps", a shortcut, a startup entry, a task, a service. Those are
/// ticked. Folders called like the program are offered next to them, and ticked only when Windows still has the entry
/// of the program: a folder with settings may also belong to a portable copy.
pub fn of_gone(ctx: &Ctx, reg: &impl Registry, traces: &Traces, installed: &[Program]) -> Vec<Gone> {
    of_gone_with(ctx, reg, traces, installed, &is_gone)
}

fn of_gone_with(
    ctx: &Ctx,
    reg: &impl Registry,
    traces: &Traces,
    installed: &[Program],
    gone: &dyn Fn(&str) -> bool,
) -> Vec<Gone> {
    let mut found: Vec<Trace> = Vec::new();
    let mut note = |name: String, kind: Kind, path: String| {
        let key = names::plain(&name);
        if key.chars().count() < 2 {
            return;
        }
        let at = found.iter().position(|t| t.key == key).unwrap_or_else(|| {
            found.push(Trace { key, name, listed: None, items: Vec::new() });
            found.len() - 1
        });
        found[at].items.push((kind, path));
    };

    let (dead, installed): (Vec<&Program>, Vec<&Program>) = installed.iter().partition(|p| is_dead(p, gone));
    for p in &dead {
        let name = names::of(p).into_iter().next().unwrap_or_else(|| p.name.clone());
        note(name, Kind::Key, p.key.clone());
    }
    for (file, _, target) in &traces.shortcuts {
        // Only programs leave traces: a folder or a document that is not there now is the user's business
        if let Some(target) = target.as_ref().filter(|t| t.is_program() && gone(&t.program)) {
            note(product(ctx, &target.program), Kind::Shortcut, text(file));
        }
    }
    for key in RUN_KEYS {
        for (value, command) in reg.values(key) {
            if let Some(command) = command.text().filter(|c| is_dead_command(c, gone)) {
                note(product(ctx, &program_of(command)), Kind::Startup, format!(r"{key}\{value}"));
            }
        }
    }
    for (path, starts) in traces.tasks.iter().filter(|(path, _)| !is_windows_task(path)) {
        if let Some(first) = starts.first().filter(|_| starts.iter().all(|c| is_dead_command(c, gone))) {
            note(product(ctx, &program_of(first)), Kind::Task, path.clone());
        }
    }
    for (name, command) in &traces.services {
        let program = program_of(command);
        if is_dead_command(command, gone) && !names::is_inside(&program, &ctx.env.windows.to_string_lossy()) {
            note(product(ctx, &program), Kind::Service, name.clone());
        }
    }
    for t in &mut found {
        t.listed = dead.iter().find(|p| names::of(p).contains(&t.key)).map(|p| (*p).clone());
    }

    let others: Vec<Program> = installed.into_iter().cloned().collect();
    let taken: BTreeSet<String> = others.iter().flat_map(names::of).collect();
    let mut out: Vec<Gone> = found
        .into_iter()
        .map(|t| {
            let mut pile = Pile::default();
            t.items.iter().for_each(|(kind, path)| pile.add(*kind, path.clone(), true));
            // An update may have moved the program: its shortcut is dead, its folders are not
            if !taken.contains(&t.key) {
                let program = t.listed.clone().unwrap_or(Program { name: t.key.clone(), ..Program::default() });
                for l in of_with(ctx, reg, traces, &program, &others, gone) {
                    let sure = l.is_exact() && t.listed.is_some();
                    pile.add(l.kind, l.path.clone(), sure);
                    if l.personal {
                        pile.mark_personal(l.kind, &l.path);
                    }
                }
            }
            Gone { name: t.listed.map_or(t.name, |p| p.name), items: pile.done() }
        })
        .collect();
    out.sort_by_cached_key(|g| g.name.to_lowercase());
    out
}

struct Trace {
    key: String,
    name: String,
    listed: Option<Program>,
    items: Vec<(Kind, String)>,
}

/// Windows lists it, but its folder, its uninstaller and its icon are gone.
fn is_dead(p: &Program, gone: &dyn Fn(&str) -> bool) -> bool {
    !p.msi && p.location.is_empty() && p.icon.is_empty() && is_dead_command(&p.uninstall, gone)
}

/// The product behind a path: `C:\Program Files\Foo\bin\foo.exe` is Foo, `C:\Games\Foo\foo.exe` too.
fn product(ctx: &Ctx, path: &str) -> String {
    // The home folder of the user is nobody's product
    let places = ctx.env.program_places().into_iter().chain([ctx.env.user.clone()]);
    let places: Vec<PathBuf> = places.filter(|p| !p.as_os_str().is_empty()).collect();
    let deepest = places.iter().map(|p| text(p)).filter(|p| names::is_inside(path, p)).max_by_key(String::len);
    let rest = deepest.as_ref().map_or(path, |p| &path[p.len()..]);
    let mut parts: Vec<&str> = rest.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    let file = parts.pop().unwrap_or_default();
    let parts: Vec<&str> = parts.into_iter().filter(|p| !names::is_shared(p) && !p.ends_with(':')).collect();
    let folder = match (&deepest, parts.as_slice()) {
        (_, []) => None,
        // Publisher\Product, when the publisher's folder still holds something else
        (Some(place), [publisher, product, ..]) if Path::new(place).join(publisher).is_dir() => Some(*product),
        // Among the user's folders the nearest one says the most
        (Some(place), [.., last]) if Path::new(place) == ctx.env.user => Some(*last),
        (Some(_), [first, ..]) => Some(*first),
        (None, [.., last]) => Some(*last),
    };
    folder.map_or_else(|| file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_string(), str::to_string)
}

/// The definition of a task with its name inside, so that it can be brought back.
pub(super) fn with_name(xml: &str, path: &str) -> String {
    if host::between(xml, "URI").is_some_and(|u| !u.is_empty()) {
        return xml.to_string();
    }
    let uri = format!("<URI>{}</URI>", host::escaped(path));
    if let Some(at) = xml.find("<RegistrationInfo>") {
        let at = at + "<RegistrationInfo>".len();
        return format!("{}{uri}{}", &xml[..at], &xml[at..]);
    }
    let info = format!("<RegistrationInfo>{uri}</RegistrationInfo>");
    if xml.contains("<RegistrationInfo />") {
        return xml.replacen("<RegistrationInfo />", &info, 1);
    }
    match xml.find("<Task").and_then(|at| xml[at..].find('>').map(|end| at + end + 1)) {
        Some(at) => format!("{}{info}{}", &xml[..at], &xml[at..]),
        None => xml.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Env;
    use crate::host::fake::FakeHost;
    use crate::registry::{MemoryRegistry, Value};

    pub fn value(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// A PC made of a folder, a registry in memory and tasks in memory.
    pub struct Pc {
        pub temp: tempfile::TempDir,
        pub ctx: Ctx,
        pub reg: MemoryRegistry,
        pub host: FakeHost,
    }

    impl Pc {
        pub fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let ctx = Ctx::at(Env::sandbox(temp.path()), temp.path().join("data")).unwrap();
            let reg = MemoryRegistry::default();
            for (root, name, folder) in [
                ("HKCU", "Programs", "Menu"),
                ("HKCU", "Desktop", "Desktop"),
                ("HKLM", "Common Programs", "CommonMenu"),
                ("HKLM", "Common Desktop", "CommonDesktop"),
            ] {
                let folder = temp.path().join(folder);
                fs::create_dir(&folder).unwrap();
                let key = format!(r"{root}\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders");
                reg.set(&key, name, &Value::Expand(text(&folder))).unwrap();
            }
            Self { temp, ctx, reg, host: FakeHost::default() }
        }

        pub fn traces(&self) -> Traces {
            Traces::read(&self.reg, &self.host)
        }

        pub fn folder(&self, path: &str) -> String {
            let folder = path.split('/').fold(self.temp.path().to_path_buf(), |p, part| p.join(part));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("file"), "12345").unwrap();
            text(&folder)
        }

        pub fn service(&self, name: &str, kind: u32, command: &str) {
            let key = format!(r"{SERVICES}\{name}");
            self.reg.set(&key, "Type", &Value::Number(kind)).unwrap();
            self.reg.set(&key, "ImagePath", &Value::Expand(command.into())).unwrap();
        }

        pub fn installed(&self, name: &str, publisher: &str, location: &str) -> Program {
            let key = format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{name}");
            self.reg.set(&key, "DisplayName", &value(name)).unwrap();
            let (name, publisher, location) = (name.into(), publisher.into(), location.into());
            Program { key, name, publisher, location, ..Program::default() }
        }

        fn short(&self, items: &[Leftover]) -> Vec<(Kind, bool, String)> {
            let root = text(self.temp.path());
            let short =
                |l: &Leftover| l.path.replace(&root, "").replace(['\\', '/'], "|").trim_matches('|').to_string();
            items.iter().map(|l| (l.kind, l.is_exact(), short(l))).collect()
        }
    }

    fn task(command: &str) -> String {
        format!("<Task><Actions><Exec><Command>{command}</Command></Exec></Actions></Task>")
    }

    #[test]
    fn everything_a_program_left() {
        let mut pc = Pc::new();
        let home = pc.folder("Program Files/Foo Soft/Foo Player");
        let foo = pc.installed("Foo Player 2.1 (x64)", "Foo Soft Ltd", &home);
        pc.folder("Program Files/Foo Soft/Other");
        pc.folder("Users/Test/AppData/Roaming/Foo Player");
        pc.folder("Users/Test/AppData/Local/FooPlayer Updater");
        pc.folder("Users/Test/AppData/Local/Foo Player Beta");
        pc.folder("ProgramData/Unrelated");
        fs::create_dir(pc.temp.path().join("Menu").join("Foo Player")).unwrap();
        fs::write(pc.temp.path().join("Menu").join("Foo Player").join("Site.url"), "x").unwrap();
        fs::write(pc.temp.path().join("Desktop").join("Foo Player.lnk"), "x").unwrap();
        fs::write(pc.temp.path().join("Desktop").join("Food.lnk"), "x").unwrap();
        let set = |key: &str, name: &str, v: &str| pc.reg.set(key, name, &value(v)).unwrap();
        set(r"HKCU\Software\Foo Player\Settings", "a", "b");
        set(r"HKLM\SOFTWARE\Foo\Foo Player", "a", "b");
        set(r"HKLM\SOFTWARE\Foo\Other", "a", "b");
        set(RUN_KEYS[0], "tray", &format!("\"{home}/tray.exe\" -x"));
        set(RUN_KEYS[0], "other", "C:\\Foo Player 2\\x.exe");
        pc.service("FooSvc", 0x10, &format!("\"{home}/svc.exe\""));
        pc.service("FooDriver", 1, &format!("{home}/driver.sys"));
        pc.host = pc.host.with_task(r"\Foo Player update", &task("C:\\x.exe"));
        pc.host = pc.host.with_task(r"\Nightly", &task(&format!("&quot;{home}/up.exe&quot;")));
        pc.host = pc.host.with_task(r"\Microsoft\Windows\Foo Player", &task("x.exe"));

        let got = pc.short(&of(&pc.ctx, &pc.reg, &pc.traces(), &foo, &[]));
        let s = |kind, exact, path: &str| (kind, exact, path.to_string());
        assert_eq!(
            got,
            [
                s(Kind::Folder, true, "Menu|Foo Player"),
                s(Kind::Folder, true, "Program Files|Foo Soft|Foo Player"),
                s(Kind::Folder, true, "Users|Test|AppData|Roaming|Foo Player"),
                s(Kind::Folder, false, "Users|Test|AppData|Local|Foo Player Beta"),
                s(Kind::Shortcut, true, "Desktop|Foo Player.lnk"),
                s(Kind::Key, true, "HKCU|Software|Foo Player"),
                s(Kind::Key, true, "HKLM|SOFTWARE|Foo|Foo Player"),
                s(Kind::Key, true, &foo.key.replace('\\', "|")),
                s(Kind::Startup, true, "HKCU|Software|Microsoft|Windows|CurrentVersion|Run|tray"),
                s(Kind::Task, true, "Nightly"),
                s(Kind::Task, false, "Foo Player update"),
                s(Kind::Service, true, "FooSvc"),
            ]
        );
    }

    #[test]
    fn a_launcher_goes_and_the_games_stay() {
        let pc = Pc::new();
        // Battle.net: the uninstaller of World of Warcraft is in its folder
        let agent = pc.folder("ProgramData/Battle.net/Agent");
        pc.folder("Users/Test/AppData/Local/Battle.net");
        let mut wow = pc.installed("World of Warcraft", "Blizzard Entertainment", &pc.folder("World of Warcraft"));
        wow.uninstall = format!("\"{agent}/Blizzard Uninstaller.exe\" --uid=wow");
        let home = pc.folder("Program Files (x86)/Battle.net");
        let mut battle = pc.installed("Battle.net", "Blizzard Entertainment", &home);
        battle.uninstall = format!("\"{agent}/Blizzard Uninstaller.exe\" --uid=battle.net");
        let folders = |program: &Program, others: &[Program]| {
            let mut found = pc.short(&of(&pc.ctx, &pc.reg, &pc.traces(), program, others));
            found.retain(|(kind, _, _)| *kind == Kind::Folder);
            found.into_iter().map(|(_, exact, path)| (exact, path)).collect::<Vec<_>>()
        };
        let s = |exact, path: &str| (exact, path.to_string());
        assert_eq!(
            folders(&battle, &[wow, battle.clone()]),
            [s(true, "Program Files (x86)|Battle.net"), s(true, "Users|Test|AppData|Local|Battle.net")]
        );
        // Epic Games Launcher calls the folder of all its games its own, and Windows does not know about them
        pc.folder("Program Files (x86)/Epic Games/Launcher");
        pc.folder("Program Files/Epic Games/Fortnite/FortniteGame");
        pc.folder("Program Files/Epic Games/Launcher");
        pc.folder("Users/Test/AppData/Local/Launcher");
        let home = text(&pc.temp.path().join("Program Files (x86)").join("Epic Games"));
        let epic = pc.installed("Epic Games Launcher", "Epic Games, Inc.", &home);
        assert_eq!(
            folders(&epic, &[]),
            [
                s(true, "Program Files (x86)|Epic Games|Launcher"),
                s(true, "Program Files|Epic Games|Launcher"),
                s(false, "Program Files (x86)|Epic Games"),
            ]
        );
        // Steam keeps the games in its own folder
        pc.folder("Program Files (x86)/Steam/steamapps/common/Portal 3");
        let home = text(&pc.temp.path().join("Program Files (x86)").join("Steam"));
        let steam = pc.installed("Steam", "Valve Corporation", &home);
        assert_eq!(folders(&steam, &[]), [s(false, "Program Files (x86)|Steam")]);
    }

    #[test]
    fn saves_of_a_game_are_never_ticked() {
        let pc = Pc::new();
        let home = pc.folder("SteamLibrary/steamapps/common/Hollow Knight");
        let mut game = pc.installed("Hollow Knight", "Team Cherry", &home);
        game.uninstall = r#""C:\Steam\steam.exe" steam://uninstall/367520"#.into();
        pc.folder("Users/Test/AppData/LocalLow/Team Cherry/Hollow Knight");
        pc.folder("Users/Test/AppData/Local/Hollow Knight");
        pc.reg.set(r"HKCU\Software\Team Cherry\Hollow Knight", "slot1", &value("x")).unwrap();
        pc.reg.set(r"HKLM\SOFTWARE\Team Cherry\Hollow Knight", "path", &value("x")).unwrap();
        let found = of(&pc.ctx, &pc.reg, &pc.traces(), &game, &[]);
        let ticked: Vec<&str> = found.iter().filter(|l| l.is_exact()).map(|l| l.path.as_str()).collect();
        assert_eq!(ticked, [game.key.as_str(), r"HKLM\SOFTWARE\Team Cherry\Hollow Knight"]);
        // Its folder holds no program any more, so what is left there was made by the user
        assert_eq!(found.iter().filter(|l| l.personal).count(), 4, "{found:?}");
        // The uninstaller did not work, and the game itself has to go
        fs::write(Path::new(&home).join("hollow_knight.exe"), "x").unwrap();
        let found = of(&pc.ctx, &pc.reg, &pc.traces(), &game, &[]);
        assert!(found.iter().any(|l| l.path == home && l.is_exact()), "{found:?}");
        // Other programs are as sure as before, except in LocalLow
        let tool = pc.installed("Foo Tool", "Team Cherry", "");
        pc.folder("Users/Test/AppData/LocalLow/Foo Tool");
        pc.folder("Users/Test/AppData/Roaming/Foo Tool");
        let found = of(&pc.ctx, &pc.reg, &pc.traces(), &tool, &[]);
        assert_eq!(found.iter().filter(|l| l.kind == Kind::Folder && l.is_exact()).count(), 1, "{found:?}");
    }

    /// Sweep 2.0.0 took the shortcut to a project for a trace of a program called like the folder around it.
    #[test]
    fn projects_and_shortcuts_to_them_are_nobodys_leftovers() {
        let pc = Pc::new();
        let root = pc.temp.path().to_path_buf();
        let gone = |p: &str| p.starts_with(&text(&root)) && !Path::new(p).exists();
        let link = |at: &str, to: &str, folder: bool| {
            let file = at.split('/').fold(root.clone(), |p, part| p.join(part));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, shortcut::tests::made(&text(&root.join(to)), folder)).unwrap();
        };
        // On the desktop: a folder that is there, a folder and a document that are not, a program that is not
        pc.folder("Users/Test/Documents/Codex/Умноград");
        link("Desktop/Умноград.lnk", "Users/Test/Documents/Codex/Умноград", true);
        link("Desktop/Moved.lnk", "Users/Test/Documents/Codex/Moved", true);
        link("Desktop/Plan.lnk", "Users/Test/Documents/Codex/Plan.docx", false);
        link("Desktop/Tool.lnk", "Tools/Codex/codex.exe", false);
        // Kept by the user in a folder of his own
        link("Desktop/Lessons/Old.lnk", "Akademy/construc.exe", false);
        pc.folder("Desktop/Codex");
        let got = of_gone_with(&pc.ctx, &pc.reg, &pc.traces(), &[], &gone);
        let brief: Vec<_> = got.iter().map(|g| (g.name.as_str(), pc.short(&g.items))).collect();
        assert_eq!(brief, [("Codex", vec![(Kind::Shortcut, true, "Desktop|Tool.lnk".to_string())])]);

        // The same names, now with an uninstalled program called Codex
        link("Desktop/Codex.lnk", "Users/Test/Documents/Codex", true);
        link("Menu/Codex/Codex.lnk", "Tools/Codex/codex.exe", false);
        pc.folder("Menu/Codex/mine");
        for project in ["Users/Test/AppData/Roaming/Codex", "Work/Codex"] {
            pc.folder(&format!("{project}/.git"));
        }
        let documents = pc.folder("Program Files/Codex");
        fs::write(Path::new(&documents).join("Budget.xlsx"), "x").unwrap();
        for location in ["Work/Codex", "Users/Test/Documents/Codex", "Program Files/Codex"] {
            let codex = pc.installed("Codex", "", &text(&location.split('/').fold(root.clone(), |p, x| p.join(x))));
            let got = of_with(&pc.ctx, &pc.reg, &pc.traces(), &codex, &[], &gone);
            let files: Vec<_> = pc.short(&got).into_iter().filter(|(kind, ..)| *kind != Kind::Key).collect();
            assert_eq!(
                files,
                [
                    (Kind::Folder, false, "Program Files|Codex".to_string()),
                    (Kind::Shortcut, true, "Menu|Codex|Codex.lnk".to_string()),
                ],
                "{location}"
            );
        }
        let mut found = of(&pc.ctx, &pc.reg, &pc.traces(), &pc.installed("Codex", "", ""), &[]);
        found.retain(|l| l.kind == Kind::Folder);
        fs::create_dir(Path::new(&documents).join(".git")).unwrap();
        let (session, job) = (crate::quarantine::new_session(&pc.ctx), crate::Job::silent());
        let done = super::super::remove::remove(&pc.ctx, &pc.reg, &pc.host, &found, "Codex", &session, &job);
        assert_eq!((done.items, done.failed.len()), (0, 1), "it became a project in the meantime");
    }

    #[test]
    fn what_another_program_uses_is_not_ticked() {
        let pc = Pc::new();
        let home = pc.folder("Program Files/Quill");
        let beta = pc.folder("Program Files/Quill/beta");
        pc.folder("Users/Test/AppData/Roaming/Quill");
        pc.reg.set(r"HKCU\Software\Quill", "a", &value("b")).unwrap();
        let quill = pc.installed("Quill", "", &home);
        let other = pc.installed("Quill 2", "", &beta);
        let got = pc.short(&of(&pc.ctx, &pc.reg, &pc.traces(), &quill, &[quill.clone(), other]));
        let paths: Vec<(bool, &str)> = got.iter().map(|(_, exact, p)| (*exact, p.as_str())).collect();
        assert_eq!(paths[0], (false, "Users|Test|AppData|Roaming|Quill"));
        assert!(!paths.iter().any(|(_, p)| p.starts_with("Program Files")), "the other one lives there: {paths:?}");
        assert!(paths.contains(&(false, r"HKCU|Software|Quill")));
    }

    #[test]
    fn a_folder_of_everyone_is_not_the_programs() {
        let pc = Pc::new();
        let roaming = text(&pc.ctx.env.app_data);
        pc.folder("Users/Test/AppData/Roaming/Else");
        let program = pc.installed("Something", "", &roaming);
        let got = of(&pc.ctx, &pc.reg, &pc.traces(), &program, &[]);
        assert_eq!(got.len(), 1, "only its entry in Windows: {got:?}");
    }

    #[test]
    fn programs_that_are_long_gone() {
        let mut pc = Pc::new();
        let root = text(pc.temp.path());
        let gone = |p: &str| p.starts_with(&root) && !Path::new(p).exists();
        pc.folder("Users/Test/AppData/Roaming/Old Game");
        pc.folder("Users/Test/AppData/Roaming/Listed");
        pc.folder("Program Files/Alive");
        pc.service("OldSvc", 0x10, &format!("{root}/Program Files/Old Game/bin/svc.exe -k"));
        pc.service("Driver", 1, &format!("{root}/Program Files/Old Game/driver.sys"));
        pc.reg.set(RUN_KEYS[0], "game", &value(&format!("\"{root}/Program Files/Old Game/run.exe\""))).unwrap();
        pc.reg.set(RUN_KEYS[0], "alive", &value(&format!("\"{root}/Program Files/Alive/moved.exe\""))).unwrap();
        pc.host = pc.host.with_task(r"\Game", &task(&format!("{root}/Program Files/Old Game/up.exe")));
        pc.host = pc.host.with_task(r"\Microsoft\X", &task(&format!("{root}/Program Files/Old Game/up.exe")));
        let mut listed = pc.installed("Listed 1.0", "", "");
        listed.uninstall = format!("{root}/Program Files/Listed/uninstall.exe /S");
        let alive = pc.installed("Alive", "", &text(&pc.temp.path().join("Program Files").join("Alive")));

        let got = of_gone_with(&pc.ctx, &pc.reg, &pc.traces(), &[listed.clone(), alive], &gone);
        let brief: Vec<_> = got.iter().map(|g| (g.name.as_str(), pc.short(&g.items))).collect();
        let run = "HKCU|Software|Microsoft|Windows|CurrentVersion|Run|";
        let s = |kind, exact, path: &str| (kind, exact, path.to_string());
        assert_eq!(
            brief,
            [
                ("Alive", vec![s(Kind::Startup, true, &format!("{run}alive"))]),
                (
                    "Listed 1.0",
                    vec![
                        s(Kind::Folder, true, "Users|Test|AppData|Roaming|Listed"),
                        s(Kind::Key, true, &listed.key.replace('\\', "|")),
                    ]
                ),
                (
                    "Old Game",
                    vec![
                        s(Kind::Folder, false, "Users|Test|AppData|Roaming|Old Game"),
                        s(Kind::Startup, true, &format!("{run}game")),
                        s(Kind::Task, true, "Game"),
                        s(Kind::Service, true, "OldSvc"),
                    ]
                ),
            ]
        );
        assert_eq!(got[1].bytes(), 5);
    }

    #[test]
    fn products_behind_paths() {
        let pc = Pc::new();
        pc.folder("Program Files/Google/Update");
        let root = text(pc.temp.path());
        for (path, name) in [
            ("Program Files/Foo/bin/foo.exe", "Foo"),
            ("Program Files/Google/Chrome/Application/chrome.exe", "Chrome"),
            ("Program Files/Vendor/Thing/x.exe", "Vendor"),
            ("Users/Test/AppData/Local/Programs/Tool/x.exe", "Tool"),
            ("Games/Quake/q.exe", "Quake"),
            ("Users/Test/Downloads/rufus-4.exe", "rufus-4"),
            ("Users/Test/Desktop/Tools/Rufus/rufus.exe", "Rufus"),
        ] {
            assert_eq!(product(&pc.ctx, &format!("{root}/{path}")), name, "{path}");
        }
        assert_eq!(product(&pc.ctx, r"D:\tool.exe"), "tool");
    }

    #[test]
    fn what_windows_installer_remembers() {
        let pc = Pc::new();
        let code = "{12345678-ABCD-EF01-2345-6789ABCDEF01}";
        let packed = "87654321DCBA10FE32547698BADCFE10";
        let product = format!(r"HKLM\SOFTWARE\Classes\Installer\Products\{packed}");
        let users = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18\Products";
        for key in [product.clone(), format!(r"{users}\{packed}"), format!(r"{users}\00000000000000000000000000000000")]
        {
            pc.reg.set(&key, "ProductName", &value("Foo")).unwrap();
        }
        let mut foo = pc.installed("Foo Player", "", "");
        foo.uninstall = format!("MsiExec.exe /I{code}");
        assert_eq!(of(&pc.ctx, &pc.reg, &pc.traces(), &foo, &[]).len(), 1, "not installed by Windows Installer");
        foo.msi = true;
        let got = of(&pc.ctx, &pc.reg, &pc.traces(), &foo, &[]);
        let keys: Vec<&str> = got.iter().filter(|l| l.is_exact()).map(|l| l.path.as_str()).collect();
        assert_eq!(keys, [product.as_str(), &format!(r"{users}\{packed}"), &foo.key]);
    }

    #[test]
    fn a_task_knows_its_name() {
        for xml in [
            "<Task a='b'><Triggers/></Task>",
            "<Task><RegistrationInfo><Author>x</Author></RegistrationInfo></Task>",
            "<Task><RegistrationInfo /></Task>",
        ] {
            assert_eq!(host::between(&with_name(xml, r"\A & B"), "URI"), Some(r"\A &amp; B"), "{xml}");
        }
        let has = r"<Task><RegistrationInfo><URI>\Own</URI></RegistrationInfo></Task>";
        assert_eq!(with_name(has, r"\Other"), has);
    }
}
