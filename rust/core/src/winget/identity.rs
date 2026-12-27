//! Is the catalogue entry really the installed program?
//!
//! winget links an installed program to a catalogue entry by its installer code or by its name. A fork that kept the
//! original installer code (FlClash X, a fork of FlClash) is then offered the original program as an "update".

use std::collections::BTreeSet;

use serde::Serialize;

use super::parse::shortened;
use crate::programs::{Program, StoreApp};

const NOISE: [&str; 28] = [
    "x64",
    "x86",
    "x32",
    "amd64",
    "arm64",
    "win64",
    "win32",
    "bit",
    "64bit",
    "32bit",
    "windows",
    "win",
    "for",
    "the",
    "version",
    "setup",
    "installer",
    "edition",
    "app",
    "stable",
    "release",
    "user",
    "machine",
    "only",
    "and",
    "версия",
    "для",
    "бит",
];
const EDITION: [&str; 27] = [
    "x",
    "pro",
    "plus",
    "lite",
    "next",
    "ce",
    "beta",
    "preview",
    "nightly",
    "dev",
    "canary",
    "insider",
    "insiders",
    "mod",
    "fork",
    "community",
    "enterprise",
    "portable",
    "classic",
    "legacy",
    "ultimate",
    "premium",
    "alpha",
    "reborn",
    "unofficial",
    "debug",
    "rc",
];

fn is_letter(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || ('а'..='я').contains(&c) || c == 'ё'
}

/// Text without what is in round and square brackets.
fn without_brackets(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['(', '[']) {
        let close = if rest[at..].starts_with('(') { ')' } else { ']' };
        let Some(end) = rest[at..].find(close) else { break };
        out.push_str(&rest[..at]);
        out.push(' ');
        rest = &rest[at + end + 1..];
    }
    out + rest
}

/// The words of a name that say which program it is: no numbers, no "x64", no "for Windows".
fn words(name: &str) -> Vec<String> {
    let name = without_brackets(&name.to_lowercase());
    let cut = shortened(name.trim_end());
    let mut out: Vec<String> = name
        .split(|c: char| !is_letter(c) && !matches!(c, '+' | '#' | '.'))
        .map(|w| w.trim_start_matches(|c| !is_letter(c)).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if cut {
        out.pop(); // the last word is not whole
    }
    out.iter()
        .map(|w| w.trim_end_matches('.').to_string())
        .filter(|w| !w.bytes().any(|b| b.is_ascii_digit()) && !NOISE.contains(&w.as_str()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// Another edition or a fork: FlClash X and FlClash.
    Edition,
    Partial,
    Different,
    Unknown,
}

pub fn relation(installed: &str, catalogue: &str) -> Relation {
    let (a, b) = (words(installed), words(catalogue));
    if a.is_empty() || b.is_empty() {
        return Relation::Unknown;
    }
    let (joined_a, joined_b) = (a.concat(), b.concat());
    let (a, b): (BTreeSet<&str>, BTreeSet<&str>) =
        (a.iter().map(String::as_str).collect(), b.iter().map(String::as_str).collect());
    if joined_a == joined_b || a == b {
        return Relation::Same;
    }
    let adds_edition = |x: &str, y: &str| x.strip_prefix(y).is_some_and(|rest| EDITION.contains(&rest));
    if adds_edition(&joined_a, &joined_b)
        || adds_edition(&joined_b, &joined_a)
        || a.symmetric_difference(&b).any(|w| EDITION.contains(w))
    {
        return Relation::Edition;
    }
    if a.is_disjoint(&b) { Relation::Different } else { Relation::Partial }
}

/// GitHub accounts the links point to.
pub fn owners<'a>(urls: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    const NOT_ACCOUNTS: [&str; 6] = ["orgs", "user-attachments", "sponsors", "apps", "settings", "marketplace"];
    urls.into_iter()
        .filter_map(|u| {
            let rest = u.strip_prefix("https://").or(u.strip_prefix("http://"))?;
            let rest = rest.strip_prefix("www.").unwrap_or(rest).strip_prefix("github.com/")?;
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            Some(name.to_lowercase())
        })
        .filter(|n| !n.is_empty() && !NOT_ACCOUNTS.contains(&n.as_str()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Suspect {
    Edition,
    Owner,
}

/// Why the catalogue entry looks like another program than the installed one.
pub fn suspect(
    installed: &str,
    catalogue: &str,
    mine: &BTreeSet<String>,
    theirs: &BTreeSet<String>,
) -> Option<Suspect> {
    if !mine.is_empty() && !theirs.is_empty() && mine.is_disjoint(theirs) {
        return Some(Suspect::Owner);
    }
    (relation(installed, catalogue) == Relation::Edition).then_some(Suspect::Edition)
}

fn letters(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| is_letter(*c)).collect()
}

/// The entry in Windows' list for a row of winget's table, which takes its names from there.
pub fn find_program<'a>(name: &str, version: &str, programs: &'a [Program]) -> Option<&'a Program> {
    let cut = shortened(name.trim_end());
    let want = letters(name);
    if want.is_empty() {
        return None;
    }
    let pick = |fits: &dyn Fn(&str) -> bool| -> Vec<&'a Program> {
        programs.iter().filter(|p| fits(&letters(&p.name))).collect()
    };
    let long = |s: &str| s.chars().count() > 3;
    let mut hits = if cut { Vec::new() } else { pick(&|n| n == want) };
    if hits.is_empty() && long(&want) {
        hits = pick(&|n| n.starts_with(&want));
    }
    if hits.is_empty() && !cut {
        hits = pick(&|n| long(n) && want.starts_with(n));
    }
    hits.iter().find(|p| !p.version.is_empty() && p.version == version).or(hits.first()).copied()
}

/// "FlClashX, версия 0.4.2" is "FlClashX": the version is shown next to the name anyway.
pub fn clean_title(name: &str) -> String {
    let name = name.trim_end_matches(['…', '.', ' ']);
    let starts_version = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    for i in 1..parts.len() {
        let word = parts[i].trim_matches(',').to_lowercase();
        let next = parts.get(i + 1).copied().unwrap_or_default();
        let labelled = ["version", "versión", "версия", "вер.", "v"].contains(&word.as_str()) && starts_version(next);
        let joined = word.strip_prefix('v').is_some_and(starts_version);
        let bare = i == parts.len() - 1
            && word.contains('.')
            && word.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if labelled || joined || bare {
            parts.truncate(i);
            break;
        }
    }
    let title = parts.join(" ").trim_matches([' ', ',', '-']).to_string();
    if title.is_empty() { name.to_string() } else { title }
}

/// The Store app of a row that Windows' own list does not have.
pub fn find_store_app<'a>(title: &str, id: &str, apps: &'a [StoreApp]) -> Option<&'a StoreApp> {
    let from_title = letters(&words(title).into_iter().filter(|w| w != "microsoft").collect::<String>());
    let from_id = letters(id.rsplit('.').next().unwrap_or_default());
    let keys: Vec<String> = [from_title, from_id].into_iter().filter(|k| k.chars().count() >= 4).collect();
    apps.iter().filter(|a| keys.iter().any(|k| letters(&a.name).contains(k))).min_by_key(|a| a.name.len())
}

/// Lower case, letters, digits and "+" (so Notepad++ is not Notepad), without the word "microsoft".
fn compact(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| is_letter(*c) || *c == '+').collect::<String>().replace("microsoft", "")
}

/// Only words that a Store listing adds to a program's own name: SpotifyMusic, TelegramDesktop.
fn only_extras(rest: &str) -> bool {
    const EXTRAS: [&str; 8] = ["music", "desktop", "app", "for", "windows", "pc", "workplace", "client"];
    rest.is_empty() || EXTRAS.iter().any(|w| rest.strip_prefix(w).is_some_and(only_extras))
}

/// Readable name of the Store app that is this program. The part after the publisher must start with the program's
/// whole name and add only listing words: a wrong hit would hide a program from installing.
pub fn store_twin(name: &str, apps: &[StoreApp]) -> Option<String> {
    let want = compact(name);
    if want.chars().count() < 4 {
        return None;
    }
    let title = |package: &str| package.split_once('.').map_or(package, |(_, rest)| rest).to_string();
    apps.iter()
        .filter(|a| {
            let names = [a.name.clone(), title(&a.name), a.name.rsplit('.').next().unwrap_or_default().to_string()];
            names.iter().any(|n| compact(n).strip_prefix(&want).is_some_and(only_extras))
        })
        .min_by_key(|a| a.name.len())
        .map(|a| title(&a.name))
}

/// The installer is an MSIX package, the same kind the Store installs.
pub fn is_msix(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default().to_lowercase();
    [".msix", ".msixbundle", ".appx", ".appxbundle"].iter().any(|e| path.ends_with(e))
}

/// `7-zip.org`; for GitHub also whose it is: `github.com/notepad-plus-plus`.
pub fn host(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else { return String::new() };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default().to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    match path.split('/').next() {
        Some(owner) if host == "github.com" && !owner.is_empty() => format!("{host}/{owner}"),
        _ => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, version: &str) -> Program {
        Program { name: name.into(), version: version.into(), ..Program::default() }
    }

    fn apps(names: &[&str]) -> Vec<StoreApp> {
        names.iter().map(|n| StoreApp { name: n.to_string(), ..StoreApp::default() }).collect()
    }

    #[test]
    fn a_fork_is_not_the_original() {
        for (a, b) in [("FlClash X", "FlClash"), ("FlClashX", "FlClash"), ("PowerShell 7-x64", "PowerShell Preview")] {
            assert_eq!(relation(a, b), Relation::Edition, "{a} / {b}");
        }
        for (a, b) in [
            ("7-Zip 23.01 (x64)", "7-Zip"),
            ("PowerShell 7-x64", "PowerShell"),
            ("Opera Stable 115.0", "Opera"),
            ("Mozilla Firefox (x64 ru)", "Mozilla Firefox"),
            ("Notepad++ (64-bit x64)", "Notepad++"),
            ("Python 3.12.4 (64-bit)", "Python 3.12"),
        ] {
            assert_eq!(relation(a, b), Relation::Same, "{a} / {b}");
        }
        assert_eq!(relation("Adobe Acrobat (64-bit)", "Adobe Acrobat Reader DC"), Relation::Partial);
        assert_eq!(relation("Git", "Krita"), Relation::Different);
        assert_eq!(relation("2024", "Krita"), Relation::Unknown);
    }

    #[test]
    fn another_author_is_suspect() {
        let set = |u: &str| owners(&[u.to_string()]);
        let (a, b) = (set("https://github.com/someone/tool"), set("https://www.github.com/Someone-Else/tool"));
        assert_eq!(suspect("Some Tool", "Some Tool", &a, &b), Some(Suspect::Owner));
        assert_eq!(suspect("Some Tool", "Some Tool", &a, &a), None);
        assert_eq!(suspect("Some Tool", "Some Tool", &a, &set("https://tool.org")), None);
        assert!(set("https://github.com/orgs/x").is_empty() && set("https://github.com/").is_empty());
    }

    #[test]
    fn rows_find_their_programs() {
        let list = [
            program("7-Zip 23.01 (x64)", "23.01"),
            program("Git", "2.45"),
            program("Python Launcher", "3.12.10"),
            program("Microsoft Visual C++ 2015-2022 Redistributable (x86)", "14.38"),
            program("Microsoft Visual C++ 2015-2022 Redistributable (x64)", "14.40"),
        ];
        let found = |name: &str, version: &str| find_program(name, version, &list).map(|p| p.version.clone());
        assert_eq!(found("7-Zip 23.01 (x64)", "23.01").as_deref(), Some("23.01"));
        assert_eq!(found("Python Launcher", "< 3.14.7").as_deref(), Some("3.12.10"));
        assert_eq!(found("Microsoft Visual C++ 2015-2022 Redistributable…", "14.40").as_deref(), Some("14.40"));
        assert_eq!(found("Krita", "5.2"), None);
        assert_eq!(found("Gi…", "1"), None, "too little is left of the name");
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("FlClashX, версия 0.4.2"), "FlClashX");
        assert_eq!(clean_title("Notepad++ v8.6.9"), "Notepad++");
        assert_eq!(clean_title("Opera Stable 115.0.1"), "Opera Stable");
        assert_eq!(clean_title("VLC media player"), "VLC media player");
        assert_eq!(clean_title("Python 3"), "Python 3");
    }

    #[test]
    fn rows_find_their_store_apps() {
        let list = apps(&[
            "Microsoft.DesktopAppInstaller",
            "MSTeams",
            "MicrosoftTeams",
            "OpenAI.ChatGPT-Desktop",
            "Microsoft.WindowsTerminalPreview",
            "Microsoft.WindowsTerminal",
            "Microsoft.GitHub",
        ]);
        let found =
            |title: &str, id: &str| find_store_app(title, id, &list).map(|a| a.name.clone()).unwrap_or_default();
        assert_eq!(found("App Installer", "Microsoft.AppInstaller"), "Microsoft.DesktopAppInstaller");
        assert_eq!(found("Microsoft Teams", "Microsoft.Teams"), "MSTeams");
        assert_eq!(found("ChatGPT", "OpenAI.ChatGPT"), "OpenAI.ChatGPT-Desktop");
        assert_eq!(found("Windows Terminal", "Microsoft.WindowsTerminal"), "Microsoft.WindowsTerminal");
        assert_eq!(found("Git", "Git.Git"), "");
    }

    #[test]
    fn a_program_that_is_already_here_from_the_store() {
        let list = apps(&[
            "SpotifyAB.SpotifyMusic",
            "TelegramMessengerLLP.TelegramDesktop",
            "5319275A.WhatsAppDesktop",
            "Microsoft.WindowsNotepad",
            "OperaSoftware.OperaGX",
            "ValveCorporation.SteamLink",
            "Microsoft.PowerToys",
            "PythonSoftwareFoundation.Python.3.12",
            "Microsoft.WindowsTerminal",
            "AppleInc.iTunes",
        ]);
        for (name, twin) in [
            ("Spotify", "SpotifyMusic"),
            ("Telegram", "TelegramDesktop"),
            ("WhatsApp", "WhatsAppDesktop"),
            ("PowerToys", "PowerToys"),
            ("Windows Terminal", "WindowsTerminal"),
            ("Python 3.12", "Python.3.12"),
            ("iTunes", "iTunes"),
        ] {
            assert_eq!(store_twin(name, &list).as_deref(), Some(twin), "{name}");
        }
        for name in ["Git", "Notepad++", "Opera", "Steam"] {
            assert_eq!(store_twin(name, &list), None, "{name}");
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(host("https://github.com/ip7z/7zip/releases/x.exe"), "github.com/ip7z");
        assert_eq!(host("https://www.7-zip.org/a/7z.exe"), "7-zip.org");
        assert_eq!((host("nonsense").as_str(), host("").as_str()), ("", ""));
        assert!(is_msix("https://x/y/App.MSIXBUNDLE?sig=1") && !is_msix("https://x/setup.exe"));
    }
}
