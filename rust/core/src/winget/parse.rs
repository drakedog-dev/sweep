//! Reading what winget prints. It has no machine-readable output for most commands and its words are translated,
//! so only the shape is used: a header, a line of dashes, columns; "Found <name> [<id>]"; links.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex_lite::Regex;

pub const SOURCE: &str = "winget";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| unreachable!("{pattern}: {e}"))
}

static URL: LazyLock<Regex> = LazyLock::new(|| regex(r"https?://\S+"));
static SHA: LazyLock<Regex> = LazyLock::new(|| regex(r"\b[0-9a-fA-F]{64}\b"));
static FOUND: LazyLock<Regex> = LazyLock::new(|| regex(r"\s(.+?)\s+\[([^\]\s]+)\]\s*$"));
static NOTES_URL: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)release|changelog|change-log|whatsnew|whats-new|news|history|/blog/"));
static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| regex(r"^[^:]{1,40}:\s*(https?://\S+|\S+)$"));

pub fn shortened(s: &str) -> bool {
    s.ends_with('…') || s.ends_with("...")
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 8 && line.bytes().all(|b| b == b'-')
}

fn is_spinner(word: &str) -> bool {
    matches!(word, "-" | "\\" | "|" | "/")
}

fn has_digit(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
}

/// The screen has a table, whatever is in it.
pub fn has_table(lines: &[String]) -> bool {
    lines.iter().any(|l| is_rule(l))
}

/// Header and rows of every table: a header line, a line of dashes, then rows up to an empty line.
fn tables(lines: &[String]) -> Vec<(&str, &[String])> {
    let mut out = Vec::new();
    let mut i = 1;
    while i < lines.len() {
        if is_rule(&lines[i]) && !lines[i - 1].trim().is_empty() {
            let body = &lines[i + 1..];
            let len = body.iter().position(|l| l.trim().is_empty() || is_rule(l)).unwrap_or(body.len());
            out.push((lines[i - 1].as_str(), &body[..len]));
            i += len;
        }
        i += 1;
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeRow {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
}

/// One row, read from the right: the last columns never contain spaces, the name may. Works whatever the language
/// of the headers and however wide the name column is.
fn upgrade_row(line: &str, columns: usize) -> Option<UpgradeRow> {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    let source = if columns >= 5 { words.pop()? } else { SOURCE };
    if words.len() < 4 || !source.eq_ignore_ascii_case(SOURCE) {
        return None;
    }
    let available = words.pop()?;
    let mut version = words.pop()?.to_string();
    if matches!(words.last(), Some(&"<" | &">")) {
        version = format!("{} {version}", words.pop()?);
    }
    let id = words.pop()?;
    if words.is_empty() || !has_digit(available) || (!id.contains('.') && !shortened(id)) {
        return None;
    }
    Some(UpgradeRow { name: words.join(" "), id: id.into(), version, available: available.into() })
}

/// Rows of every table in `winget upgrade`: the second one lists packages that need to be named explicitly.
pub fn upgrades(lines: &[String]) -> Vec<UpgradeRow> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (header, body) in tables(lines) {
        let columns = header.split_whitespace().filter(|w| !is_spinner(w)).count();
        out.extend(body.iter().filter_map(|l| upgrade_row(l, columns)).filter(|r| seen.insert(r.id.clone())));
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SearchRow {
    pub name: String,
    pub id: String,
    pub version: String,
}

/// `winget search`: Name, Id, Version, then an optional Match ("Tag: video") and Source column. The columns after
/// Version are cut off by their place in the header, the rest is read from the right.
pub fn search(lines: &[String]) -> Vec<SearchRow> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (header, body) in tables(lines) {
        let header: Vec<char> = header.chars().collect();
        let mut starts = Vec::new();
        for (i, c) in header.iter().enumerate() {
            if !c.is_whitespace() && (i == 0 || header[i - 1].is_whitespace()) {
                let word: String = header[i..].iter().take_while(|c| !c.is_whitespace()).collect();
                if !is_spinner(&word) {
                    starts.push(i);
                }
            }
        }
        if starts.len() < 3 {
            continue;
        }
        let cut = starts.get(3).copied().unwrap_or(usize::MAX);
        for line in body {
            let line: String = line.chars().take(cut).collect();
            let mut words: Vec<&str> = line.split_whitespace().collect();
            let (Some(version), Some(id)) = (words.pop(), words.pop()) else { continue };
            let name = words.join(" ").trim_end_matches(['…', '.', ' ']).to_string();
            if name.is_empty() || !id.contains('.') || shortened(id) || !seen.insert(id.to_string()) {
                continue;
            }
            out.push(SearchRow { name, id: id.into(), version: version.into() });
        }
    }
    out
}

/// What the catalogue says about one package.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub homepage: String,
    /// Where the installer is downloaded from: the vendor's own address.
    pub installer: String,
    /// The catalogue knows the checksum of the installer.
    pub sha256: bool,
    pub notes: String,
    pub notes_url: String,
    pub urls: Vec<String>,
}

/// `winget show`. The first link is the publisher's site, the last one the installer; Version and Publisher are always
/// the first two fields after "Found <name> [<id>]".
pub fn show(lines: &[String]) -> Package {
    let lines: Vec<&str> = lines.iter().map(String::as_str).filter(|l| !l.trim().is_empty()).collect();
    let mut p = Package::default();
    let after = |l: &str| l.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let head = lines.iter().take(6).position(|l| FOUND.is_match(l));
    if let Some(head) = head {
        p.name = FOUND.captures(lines[head]).map(|c| c[1].trim().to_string()).unwrap_or_default();
        let mut fields = lines[head + 1..].iter().filter(|l| !l.starts_with(' '));
        if let (Some(version), Some(publisher)) = (fields.next(), fields.next()) {
            let version = after(version);
            if has_digit(&version) {
                (p.version, p.publisher) = (version, after(publisher));
            }
        }
    }
    p.urls = lines
        .iter()
        .flat_map(|l| URL.find_iter(l))
        .map(|m| m.as_str().trim_end_matches([')', '.', ',', ';']).to_string())
        .collect();
    if let [first, .., last] | [first @ last] = p.urls.as_slice() {
        (p.homepage, p.installer) = (first.clone(), last.clone());
        let others = &p.urls[..p.urls.len() - 1];
        p.notes_url = others.iter().find(|u| NOTES_URL.is_match(u)).cloned().unwrap_or_default();
    }
    p.sha256 = lines.iter().any(|l| SHA.is_match(l));
    p.notes = release_notes(&lines[head.map_or(0, |h| h + 1)..]);
    p
}

/// The indented block that consists of sentences: tags are single words, documentation and installer are "key: value".
fn release_notes(lines: &[&str]) -> String {
    let mut i = 0;
    while i < lines.len() {
        let title = !lines[i].starts_with(' ') && lines[i].trim_end().ends_with(':');
        i += 1;
        if !title {
            continue;
        }
        let len = lines[i..].iter().position(|l| !l.starts_with(' ')).unwrap_or(lines.len() - i);
        let block: Vec<&str> = lines[i..i + len].iter().map(|l| l.trim()).collect();
        let sentences = block.iter().filter(|l| l.split_whitespace().count() >= 3 && !KEY_VALUE.is_match(l)).count();
        if !block.is_empty() && sentences >= (block.len() / 2).max(1) {
            let text: Vec<&str> = block.iter().map(|l| l.trim_start_matches(['-', '*', '•']).trim_start()).collect();
            return text.join("\n").chars().take(1200).collect();
        }
        i += len;
    }
    String::new()
}

/// The version next to the id in `winget list`; empty when winget does not see the program.
pub fn listed_version(lines: &[String], id: &str) -> String {
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(at) = words.iter().position(|w| *w == id) else { continue };
        match &words[at + 1..] {
            [sign @ ("<" | ">"), version, ..] => return format!("{sign} {version}"),
            [version, ..] => return version.to_string(),
            [] => {}
        }
    }
    String::new()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::winget::screen;

    pub fn fixture(name: &str) -> Vec<String> {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        screen::lines(&std::fs::read_to_string(path).unwrap())
    }

    #[test]
    fn an_english_table() {
        let rows = upgrades(&fixture("winget-upgrade-en.txt"));
        assert_eq!(rows.len(), 24);
        let first = UpgradeRow {
            name: "7-Zip 26.04 (x64)".into(),
            id: "7zip.7zip".into(),
            version: "26.04".into(),
            available: "26.05".into(),
        };
        assert_eq!(rows[0], first);
        let conda = rows.iter().find(|r| r.id == "Anaconda.Miniconda3").unwrap();
        assert_eq!((conda.version.as_str(), conda.available.as_str()), ("py314_26.9.3-0", "py314_26.9.4-0"));
        assert!(!rows.iter().any(|r| r.name.contains("upgrades")), "the footer is not a program");
    }

    #[test]
    fn a_table_with_the_source_column() {
        let rows = upgrades(&fixture("winget-upgrade-all-en.txt"));
        assert_eq!(rows.len(), 24);
        assert!(shortened(&rows.iter().find(|r| r.id == "ImageMagick.ImageMagick").unwrap().name));
    }

    #[test]
    fn a_russian_table_and_the_second_one_after_it() {
        let rows = upgrades(&fixture("winget-upgrade-ru.txt"));
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        let expected =
            ["7zip.7zip", "Microsoft.VCRedist.2015+.x6…", "Yandex.Browser", "Python.Launcher", "Discord.Discord"];
        assert_eq!(ids, expected);
        assert_eq!((rows[2].name.as_str(), rows[3].version.as_str()), ("Яндекс Браузер", "< 3.14.7"));
    }

    #[test]
    fn nothing_to_update() {
        let lines = fixture("winget-upgrade-none-en.txt");
        assert!(upgrades(&lines).is_empty() && !has_table(&lines));
    }

    #[test]
    fn a_package_card() {
        let p = show(&fixture("winget-show-en.txt"));
        assert_eq!((p.name.as_str(), p.version.as_str(), p.publisher.as_str()), ("7-Zip", "26.05", "Igor Pavlov"));
        assert_eq!(p.homepage, "https://7-zip.org/");
        assert_eq!(p.installer, "https://github.com/ip7z/7zip/releases/download/26.05/7z2605-x64.exe");
        assert_eq!(p.notes_url, "https://github.com/ip7z/7zip/releases/tag/26.05");
        assert!(p.sha256);
        assert_eq!(
            p.notes,
            "Improved code for unpacking Z archives and Mach-O files.\nSome bugs and vulnerabilities were fixed."
        );
        assert_eq!(show(&[]), Package::default());
    }

    #[test]
    fn search_results() {
        let rows = search(&fixture("winget-search-en.txt"));
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["VideoLAN.VLC", "MPC-BE.MPC-BE", "clsid2.mpc-hc", "VideoLAN.VLC.Nightly"], "no Store ids");
        assert_eq!((rows[0].name.as_str(), rows[0].version.as_str()), ("VLC media player", "3.0.21"));
        assert_eq!((rows[2].name.as_str(), rows[3].version.as_str()), ("Media Player Classic Home Cin", "4.0.0-dev"));
    }

    #[test]
    fn the_installed_version() {
        let list = |row: &str| vec!["Name  Id  Version".to_string(), "-".repeat(20), row.to_string()];
        assert_eq!(listed_version(&list("7-Zip 23 (x64)  7zip.7zip  23.01"), "7zip.7zip"), "23.01");
        assert_eq!(listed_version(&list("Python  Python.Launcher  < 3.14.7  3.14.8"), "Python.Launcher"), "< 3.14.7");
        assert_eq!(listed_version(&list("7-Zip 23 (x64)  7zip.7zip"), "7zip.7zip"), "");
        assert_eq!(listed_version(&["nothing found".into()], "7zip.7zip"), "");
    }
}
