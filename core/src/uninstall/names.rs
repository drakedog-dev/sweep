//! What a program's folders and registry keys may be called, and which folders are never a program's own.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex_lite::Regex;

use crate::Env;
use crate::programs::Program;
use crate::regclean::program_of;

/// Names shared by many products: a folder or key called like this is never removed as a whole.
#[rustfmt::skip]
const SHARED: [&str; 86] = [
    "microsoft", "windows", "common files", "microsoft shared", "windowsapps", "installer", "package cache", "packages",
    "programs", "temp", "intel", "nvidia", "nvidia corporation", "amd", "realtek", "google", "mozilla", "adobe", "apple",
    "apple computer inc", "classes", "policies", "wow6432node", "clients", "registeredapplications", "software", "system",
    "update", "updates", "app", "apps", "tools", "utilities", "games", "users", "public", "default", "data", "cache", "logs",
    "config", "plugins", "crashdumps", "microsoft corporation", "windows defender", "windows nt", "internet explorer",
    "windowspowershell", "dotnet", "reference assemblies", "msbuild", "uninstall information", "modifiablewindowsapps",
    "steamapps", "nuget", "npm", "pip", "python", "java", "desktop", "documents", "downloads", "pictures", "music", "videos",
    "start menu", "startup", "local", "roaming", "locallow", "appdata", "program files", "program files x86", "programdata",
    "bin", "x64", "x86", "application", "steam library", "setup", "uninstall", "drivers", "fonts", "help", "office", "server",
];

/// Folders with names like these say nothing about the program: `Rockstar Games\Launcher`, `VALORANT\live`.
#[rustfmt::skip]
const PLAIN_WORDS: [&str; 24] = [
    "launcher", "client", "live", "game", "connect", "release", "current", "engine", "content", "runtime", "service",
    "services", "common", "shared", "core", "main", "program", "retail", "win64", "win32", "desktop app", "player", "browser",
    "editor",
];
/// How companies end their names.
#[rustfmt::skip]
const COMPANY: [&str; 21] = [
    "inc", "incorporated", "llc", "ltd", "limited", "gmbh", "corp", "corporation", "co", "company", "ab", "ag", "bv", "b v",
    "oy", "as", "sa", "srl", "s r o", "sro", "ооо",
];

/// Lower case, with everything between letters and digits turned into one space.
pub fn plain(text: &str) -> String {
    let spaced: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_shared(name: &str) -> bool {
    SHARED.contains(&plain(name).as_str())
}

/// The last part of a path, whichever way its slashes lean.
pub fn last_part(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default()
}

/// Is this enough of a name to look for it among the folders of all programs?
fn tells(name: &str) -> bool {
    let two_letters = name.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 2);
    name.chars().count() >= 3 && !is_shared(name) && two_letters
}

/// The product without version and bitness, and the name of its own folder.
pub fn full(program: &Program) -> BTreeSet<String> {
    static RUBBISH: LazyLock<[Regex; 4]> = LazyLock::new(|| {
        [
            r"\(.*?\)",
            r"(?i)\b(x64|x86|64-bit|32-bit|64 bit|32 bit|win64|win32)\b",
            r"(?i)\bv?\d+(\.\d+)+\b",
            r"\s\d+\s*$",
        ]
        .map(|r| Regex::new(r).expect("a valid pattern"))
    });
    let mut name = program.name.clone();
    for pattern in RUBBISH.iter() {
        name = pattern.replace_all(name.trim(), " ").into_owned();
    }
    let name = Some(plain(&name)).filter(|n| !n.is_empty()).unwrap_or_else(|| plain(&program.name));
    let folder = plain(last_part(&program.location));
    // Epic Games Launcher says that it lives in `Epic Games`, and so do all the games
    let is_own = !PLAIN_WORDS.contains(&folder.as_str()) && !is_company(program, &folder);
    let mut out = BTreeSet::from([name]);
    out.extend(is_own.then_some(folder));
    out.retain(|n| tells(n));
    out
}

/// What its folder may be called in the folder of its publisher: "Google Chrome" also lives in Google\Chrome.
pub fn in_publisher(program: &Program) -> BTreeSet<String> {
    let mut out = full(program);
    for publisher in publishers(program) {
        let short: Vec<String> = out
            .iter()
            .filter_map(|n| n.strip_prefix(&publisher)?.strip_prefix(' '))
            .filter(|rest| tells(rest))
            .map(str::to_string)
            .collect();
        out.extend(short);
    }
    out
}

/// All names its folders and keys may carry.
pub fn of(program: &Program) -> BTreeSet<String> {
    let mut out = in_publisher(program);
    out.retain(|n| !PLAIN_WORDS.contains(&n.as_str()));
    out
}

/// The publisher as it stands in the entry, and the same without "LLC" and the like.
fn company(program: &Program) -> [String; 2] {
    let full = plain(&program.publisher);
    let mut short = full.as_str();
    while let Some(rest) = COMPANY.iter().find_map(|c| short.strip_suffix(c)?.strip_suffix(' ')) {
        short = rest;
    }
    [full.clone(), short.to_string()]
}

/// A folder called like this is the company's, with everything the company has made.
pub fn is_company(program: &Program, folder: &str) -> bool {
    company(program).iter().any(|c| c == folder)
}

/// The publisher's folder: its name, or only the first word of it.
pub fn publishers(program: &Program) -> BTreeSet<String> {
    let [full, short] = company(program);
    let first = full.split(' ').next().unwrap_or_default().to_string();
    [full, short, first].into_iter().filter(|p| p.chars().count() >= 3).collect()
}

/// Case does not matter, and some programs write their paths with the slashes of other systems.
fn comparable(text: &str) -> String {
    text.to_lowercase().replace('/', "\\")
}

/// `path` is `folder` or lies inside it.
pub fn is_inside(path: &str, folder: &str) -> bool {
    let (path, folder) = (comparable(path), comparable(folder));
    let folder = folder.trim_end_matches('\\');
    !folder.is_empty() && path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// A command line names something inside `folder`.
pub fn mentions(command: &str, folder: &str) -> bool {
    let (command, folder) = (comparable(command), comparable(folder));
    let folder = folder.trim_end_matches('\\');
    let ends = |at: usize| command[at + folder.len()..].chars().next().is_none_or(|c| matches!(c, '\\' | '"'));
    !folder.is_empty() && command.match_indices(folder).any(|(at, _)| ends(at))
}

/// A folder that may belong to one program: never a drive, a Windows or user folder, or a place where many programs live.
pub fn may_be_own_folder(env: &Env, path: &str) -> bool {
    let normal = |p: &str| p.split(['\\', '/']).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\\").to_lowercase();
    let path = normal(path);
    let parts: Vec<&str> = path.split('\\').collect();
    if parts.len() < 2 || parts.contains(&"..") || (parts.len() == 3 && parts[1] == "users") {
        return false;
    }
    let drive = parts[0];
    let system = ["users", "program files", "program files (x86)", "programdata", "windows"];
    if system.iter().any(|s| path == format!("{drive}\\{s}")) || is_shared(parts[parts.len() - 1]) {
        return false;
    }
    let user = normal(&env.user.to_string_lossy());
    let mut personal = env.personal.iter().map(|p| normal(&p.to_string_lossy()));
    // What lies there belongs to the user, whoever has made it
    if personal.any(|p| !p.is_empty() && !is_inside(&user, &p) && (is_inside(&path, &p) || is_inside(&p, &path))) {
        return false;
    }
    let windows = normal(&env.windows.to_string_lossy());
    let places = env.program_places().into_iter().chain([env.user.clone(), env.temp.clone()]);
    !is_inside(&path, &windows) && !places.map(|p| normal(&p.to_string_lossy())).any(|p| is_inside(&p, &path))
}

/// The folder a program lives in, or nothing when it names one that belongs to others too: some say `C:\Program Files`.
pub fn own_home<'a>(env: &Env, program: &'a Program) -> &'a str {
    let home = program.location.trim_end_matches(['\\', '/']);
    if may_be_own_folder(env, home) { home } else { "" }
}

/// Many programs do not say where they live. Then it is the folder called like the program on the way to its uninstaller
/// or its picture.
pub fn guessed_home(program: &Program) -> Option<String> {
    let names = of(program);
    [&program.uninstall, &program.quiet_uninstall, &program.icon].into_iter().find_map(|command| {
        let path = program_of(command);
        let parts: Vec<&str> = path.split(['\\', '/']).collect();
        let is_user = |n: usize| n == 2 && parts[1].eq_ignore_ascii_case("users");
        let fits = |n: &usize| !is_user(*n) && names.contains(&plain(parts[*n]));
        let n = (1..parts.len().saturating_sub(1)).find(fits)?;
        Some(parts[..=n].join(std::path::MAIN_SEPARATOR_STR)).filter(|folder| Path::new(folder).is_dir())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, publisher: &str, location: &str) -> Program {
        Program { name: name.into(), publisher: publisher.into(), location: location.into(), ..Program::default() }
    }

    #[test]
    fn names_of_a_program() {
        for (name, publisher, location, expected) in [
            ("7-Zip 24.08 (x64)", "Igor Pavlov", r"C:\Program Files\7-Zip\", vec!["7 zip"]),
            (
                "Google Chrome",
                "Google LLC",
                r"C:\Program Files\Google\Chrome\Application",
                vec!["chrome", "google chrome"],
            ),
            ("WinRAR 7.11 (64-разрядная)", "win.rar GmbH", "", vec!["winrar"]),
            ("Яндекс", "ООО «ЯНДЕКС»", r"C:\Users\a\AppData\Local\Yandex\YandexBrowser\Application", vec!["яндекс"]),
            ("Python 3.12.10 (64-bit)", "Python Software Foundation", "", vec![]),
            ("Java 8 Update 401", "Oracle", "", vec!["java 8 update"]),
            (
                "NVIDIA App 11.0.5.245",
                "NVIDIA Corporation",
                r"C:\Program Files\NVIDIA Corporation\NVIDIA app",
                vec!["nvidia app"],
            ),
            ("X 2", "", "", vec![]),
        ] {
            assert_eq!(of(&program(name, publisher, location)).into_iter().collect::<Vec<_>>(), expected, "{name}");
        }
        assert!(publishers(&program("a", "Google LLC", "")).contains("google"));
        assert!(publishers(&program("a", "Epic Games, Inc.", "")).contains("epic games"));
        let epic = program("Epic Games Launcher", "Epic Games, Inc.", r"C:\Program Files (x86)\Epic Games");
        assert!(!of(&epic).contains("epic games"), "that is where the games are");
        assert!(!of(&epic).contains("launcher") && in_publisher(&epic).contains("launcher"));
        let opera = program("Opera Stable 115.0.5322.77", "Opera Software", r"C:\Users\a\AppData\Local\Programs\Opera");
        assert!(of(&opera).contains("opera"), "the first word of the company is the name of its program");
        let rockstar =
            program("Rockstar Games Launcher", "Rockstar Games", r"C:\Program Files\Rockstar Games\Launcher");
        assert!(!of(&rockstar).contains("launcher") && in_publisher(&rockstar).contains("launcher"));
    }

    #[test]
    fn paths_and_commands() {
        assert!(is_inside(r"C:\Program Files\App\x.exe", r"c:\program files\app\"));
        assert!(
            is_inside("C:/Program Files/App/x.exe", r"C:\Program Files\App") && mentions("C:/App/x.exe -a", r"C:\App")
        );
        assert!(is_inside(r"C:\App", r"C:\App") && !is_inside(r"C:\App2\x.exe", r"C:\App") && !is_inside(r"C:\x", ""));
        assert!(mentions(r#""C:\App\x.exe" -tray"#, r"C:\App") && mentions(r"rundll32 C:\APP\a.dll,Run", r"C:\App"));
        assert!(!mentions(r#""C:\App 2\x.exe""#, r"C:\App") && !mentions("anything", ""));
    }

    #[test]
    fn a_home_that_the_program_did_not_name() {
        let t = tempfile::tempdir().unwrap();
        let at = |parts: &str| parts.split('/').fold(t.path().to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(at("Program Files/Foo Soft/Foo Player/bin")).unwrap();
        let mut foo = program("Foo Player 2.1 (x64)", "Foo Soft Ltd", "");
        foo.uninstall = format!("\"{}\" /x", at("Program Files/Foo Soft/Foo Player/bin/uninst.exe").display());
        let home = at("Program Files/Foo Soft/Foo Player").to_string_lossy().into_owned();
        assert_eq!(guessed_home(&foo), Some(home));
        foo.uninstall = at("Program Files/Common Files/Setup/{12}/setup.exe").to_string_lossy().into_owned();
        assert_eq!(guessed_home(&foo), None);
        // Somebody's user name is the name of the program
        let mut ann = program("Ann", "", "");
        ann.uninstall = r"C:\Users\Ann\Downloads\remove.exe".into();
        assert_eq!(guessed_home(&ann), None);
    }

    #[test]
    fn folders_that_are_nobodys() {
        let windows_pc = Env {
            local_app_data: r"C:\Users\Ann\AppData\Local".into(),
            app_data: r"C:\Users\Ann\AppData\Roaming".into(),
            program_data: r"C:\ProgramData".into(),
            windows: r"C:\Windows".into(),
            temp: r"C:\Users\Ann\AppData\Local\Temp".into(),
            user: r"C:\Users\Ann".into(),
            program_files: vec![r"C:\Program Files".into(), r"D:\Programs".into()],
            // Somebody has made the home folder itself the desktop: that must not make all programs personal
            personal: vec![r"C:\Users\Ann\Documents".into(), r"E:\Ann\Photos\".into(), r"C:\Users\Ann".into()],
        };
        for no in [
            r"C:\",
            "C:",
            "",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\SysWOW64\App",
            r"C:\Users",
            r"C:\Users\Ann",
            r"C:\Users\Bob\",
            r"C:\Users\Ann\AppData",
            r"C:\Users\Ann\AppData\Local",
            r"C:\Users\Ann\Desktop",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Program Files\Common Files",
            r"C:\Program Files\Google",
            r"D:\Programs",
            r"D:\Games",
            r"C:\App\..\Windows",
            r"C:\Users\Ann\Documents\Codex",
            r"C:\Users\Ann\Documents\Codex\Site",
            r"E:\Ann\Photos",
            r"E:\Ann",
        ] {
            assert!(!may_be_own_folder(&windows_pc, no), "{no}");
            assert_eq!(own_home(&windows_pc, &program("X", "", no)), "", "{no}");
        }
        for yes in [
            r"C:\Program Files\7-Zip",
            r"C:\Program Files\Google\Chrome",
            r"D:\Games\Quake",
            r"C:\Users\Ann\AppData\Local\Discord",
            r"C:\SweepTestApp",
        ] {
            assert!(may_be_own_folder(&windows_pc, yes), "{yes}");
        }
    }
}
