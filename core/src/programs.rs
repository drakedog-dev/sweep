//! Installed programs, as Windows lists them, and the apps from Microsoft Store.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::registry::{Registry, Value};
use crate::sys;

pub(crate) const SOURCES: [&str; 3] = [
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Program {
    /// Its key in the registry.
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub bytes: u64,
    /// `2026-11-14`, empty when unknown.
    pub date: String,
    /// Its folder, only if it exists.
    pub location: String,
    pub icon: String,
    pub uninstall: String,
    pub quiet_uninstall: String,
    /// It can be removed without its own windows.
    pub quiet: bool,
    pub msi: bool,
    pub no_remove: bool,
    pub urls: Vec<String>,
}

/// Programs the user can remove, by name. Windows components, updates and duplicates are left out.
pub fn installed(reg: &impl Registry) -> Vec<Program> {
    let mut seen = HashSet::new();
    let mut out: Vec<Program> = SOURCES
        .iter()
        .flat_map(|root| reg.subkeys(root).into_iter().map(move |k| format!(r"{root}\{k}")))
        .filter_map(|key| read(reg, key))
        .filter(|p| seen.insert((p.name.to_lowercase(), p.version.clone())))
        .collect();
    out.sort_by_cached_key(|p| p.name.to_lowercase());
    out
}

fn read(reg: &impl Registry, key: String) -> Option<Program> {
    let values = reg.values(&key);
    let get = |name: &str| values.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v);
    let text = |name: &str| get(name).and_then(Value::text).unwrap_or_default().trim().to_string();
    let is_one = |name: &str| get(name).and_then(Value::number) == Some(1);
    let (name, uninstall, quiet_uninstall) =
        (text("DisplayName"), text("UninstallString"), text("QuietUninstallString"));
    let update = ["update", "hotfix", "security update"].contains(&text("ReleaseType").to_lowercase().as_str());
    if name.is_empty() || is_one("SystemComponent") || !text("ParentKeyName").is_empty() || update {
        return None;
    }
    if uninstall.is_empty() && quiet_uninstall.is_empty() {
        return None;
    }
    let date = text("InstallDate");
    let date = if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..])
    } else {
        String::new()
    };
    let location =
        sys::expand_vars(&text("InstallLocation")).trim().trim_matches('"').trim_end_matches('\\').to_string();
    let command = uninstall.to_lowercase();
    let msi = is_one("WindowsInstaller") || command.contains("msiexec");
    let inno = command.find("unins").is_some_and(|at| {
        let rest = &command.as_bytes()[at + 5..];
        rest.len() >= 7 && rest[..3].iter().all(u8::is_ascii_digit) && rest[3..].starts_with(b".exe")
    });
    let mut icon = icon(&text("DisplayIcon"));
    if icon.is_empty() && msi {
        icon = msi_icon(reg, &key);
    }
    if icon.is_empty() {
        icon = own_program(&location, &name);
    }
    let mut program = Program {
        publisher: text("Publisher"),
        version: text("DisplayVersion"),
        bytes: get("EstimatedSize").and_then(Value::number).unwrap_or(0) * 1024,
        date,
        location: if !location.is_empty() && Path::new(&location).is_dir() { location } else { String::new() },
        icon,
        quiet: !quiet_uninstall.is_empty() || msi || inno,
        msi,
        no_remove: is_one("NoRemove"),
        urls: ["URLInfoAbout", "HelpLink", "URLUpdateInfo"].iter().map(|n| text(n)).filter(|u| !u.is_empty()).collect(),
        key,
        name,
        uninstall,
        quiet_uninstall,
    };
    if program.location.is_empty() {
        program.location = crate::uninstall::names::guessed_home(&program).unwrap_or_default();
    }
    Some(program)
}

/// The product code in `{...}` at the end of a key or in a command, the way Windows Installer writes it in its own keys:
/// parts one to three backwards, the rest in pairs of swapped digits.
pub fn installer_code(text: &str) -> Option<String> {
    let (_, code) = text.rsplit_once('{')?;
    let (code, _) = code.split_once('}')?;
    let code: Vec<char> = code.to_uppercase().chars().filter(char::is_ascii_hexdigit).collect();
    if code.len() != 32 {
        return None;
    }
    let mut packed: String = [&code[..8], &code[8..12], &code[12..16]].iter().flat_map(|p| p.iter().rev()).collect();
    packed.extend(code[16..].chunks(2).flat_map(|pair| pair.iter().rev()));
    Some(packed)
}

fn msi_icon(reg: &impl Registry, key: &str) -> String {
    let Some(packed) = installer_code(key) else { return String::new() };
    let places = [r"HKLM\SOFTWARE\Classes\Installer\Products", r"HKCU\Software\Microsoft\Installer\Products"];
    let found = places.iter().find_map(|p| reg.value(&format!(r"{p}\{packed}"), "ProductIcon"));
    found.and_then(|v| v.text().map(icon)).unwrap_or_default()
}

/// The program in its folder that is called like the entry; the only one there, if there is just one.
fn own_program(location: &str, name: &str) -> String {
    let letters = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let wanted = letters(name);
    if location.is_empty() || wanted.is_empty() {
        return String::new();
    }
    let helper = |n: &str| ["unins", "setup", "update", "crash", "helper", "install"].iter().any(|w| n.contains(w));
    let mut found: Vec<(String, PathBuf)> = [PathBuf::from(location), Path::new(location).join("bin")]
        .iter()
        .flat_map(|folder| fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .map(|p| (letters(&p.file_stem().unwrap_or_default().to_string_lossy()), p))
        .filter(|(n, _)| !helper(n))
        .collect();
    found.sort();
    let named = found.iter().filter(|(n, _)| n.len() > 2 && (wanted.contains(n) || n.contains(&wanted)));
    let best = named.max_by_key(|(n, _)| n.len()).or(if let [one] = found.as_slice() { Some(one) } else { None });
    best.map(|(_, p)| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `"C:\App\app.exe",0` is the first icon inside app.exe.
fn icon(value: &str) -> String {
    let path = sys::expand_vars(value);
    let mut path = path.trim().trim_matches('"');
    if let Some((file, number)) = path.rsplit_once(',')
        && number.trim().parse::<i32>().is_ok()
    {
        path = file.trim().trim_matches('"');
    }
    if !path.is_empty() && Path::new(path).exists() { path.to_string() } else { String::new() }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StoreApp {
    /// The package name, `SpotifyAB.SpotifyMusic`.
    pub name: String,
    pub folder: PathBuf,
    pub icon: Option<PathBuf>,
}

/// The apps in `packages` (from [`sys::store_packages`]) with their logos, by name.
pub fn store_apps(packages: Vec<(String, PathBuf)>) -> Vec<StoreApp> {
    let mut out: Vec<StoreApp> = packages
        .into_iter()
        .map(|(name, folder)| {
            let manifest = fs::read(folder.join("AppxManifest.xml")).map(|b| sys::decode_text(&b)).unwrap_or_default();
            let between = |a: &str, b: &str| {
                let found = manifest.split_once(a).and_then(|(_, rest)| rest.split_once(b));
                found.map(|(found, _)| found.trim().to_string())
            };
            let logos = [between("Square44x44Logo=\"", "\""), between("<Logo>", "</Logo>")];
            let icon = logos.into_iter().flatten().find_map(|logo| logo_file(&folder, &logo));
            StoreApp { name, folder, icon }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The real file behind a name in the manifest: `Assets\Logo.png` ships as `Logo.scale-200.png`, `Logo.targetsize-48.png`.
fn logo_file(folder: &Path, name: &str) -> Option<PathBuf> {
    let file = name.split(['\\', '/']).fold(folder.to_path_buf(), |p, part| p.join(part));
    if file.is_file() {
        return Some(file);
    }
    let start = format!("{}.", file.file_stem()?.to_string_lossy().to_lowercase());
    let end = format!(".{}", file.extension()?.to_string_lossy().to_lowercase());
    let number = |name: &str, key: &str| -> Option<i32> {
        let digits: String = name.split_once(key)?.1.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    // Sharp up to 200 %: the size nearest to 64 without a coloured plate, then the scale nearest to 200
    let score = |name: &str| match (number(name, "targetsize-"), number(name, "scale-")) {
        (Some(size), _) if name.contains("altform-unplated") => (0, (size - 64).abs()),
        (Some(size), _) if !name.contains("unplated") => (1, (size - 64).abs()),
        (Some(size), _) => (2, (size - 64).abs()),
        (None, Some(scale)) => (3, (scale - 200).abs()),
        (None, None) => (4, 0),
    };
    fs::read_dir(file.parent()?)
        .ok()?
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
        .filter(|(n, _)| n.starts_with(&start) && n.ends_with(&end) && !n.contains("contrast-"))
        .min_by_key(|(n, _)| score(n))
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::MemoryRegistry;

    #[test]
    fn only_programs_the_user_can_remove() {
        let r = MemoryRegistry::default();
        let add = |n: usize, key: &str, values: &[(&str, Value)]| {
            for (name, value) in values {
                r.set(&format!(r"{}\{key}", SOURCES[n]), name, value).unwrap();
            }
        };
        let t = |s: &str| Value::Text(s.into());
        let git = [
            ("DisplayName", t(" Git ")),
            ("UninstallString", t(r#""C:\Git\unins000.exe""#)),
            ("DisplayVersion", t("2.45")),
        ];
        add(0, "Git_is1", &git);
        add(
            0,
            "Git_is1",
            &[
                ("InstallDate", t("20261114")),
                ("EstimatedSize", Value::Number(1024)),
                ("HelpLink", t("https://git-scm.com")),
            ],
        );
        add(2, "Git_copy", &git);
        add(
            0,
            "Part",
            &[("DisplayName", t("Part")), ("UninstallString", t("x")), ("SystemComponent", Value::Number(1))],
        );
        add(
            0,
            "KB5",
            &[("DisplayName", t("Update")), ("UninstallString", t("x")), ("ReleaseType", t("Security Update"))],
        );
        add(1, "NoWay", &[("DisplayName", t("Cannot be removed"))]);
        add(1, "{GUID}", &[("DisplayName", t("App")), ("UninstallString", t("MsiExec.exe /X{GUID}"))]);
        let got = installed(&r);
        assert_eq!(got.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["App", "Git"]);
        assert!(got[0].msi && got[0].quiet);
        assert!(!got[1].msi && got[1].quiet, "Inno Setup can work silently");
        assert_eq!((got[1].date.as_str(), got[1].bytes), ("2026-11-14", 1 << 20));
        assert_eq!(got[1].urls, ["https://git-scm.com"]);
    }

    #[test]
    fn a_picture_where_the_entry_names_none() {
        let t = tempfile::tempdir().unwrap();
        let at = |n: &str| t.path().join(n).to_string_lossy().into_owned();
        for f in ["uninstall.exe", "obs64.exe", "obs-ffmpeg-mux.exe", "readme.txt", "chrome.ico"] {
            fs::write(t.path().join(f), "").unwrap();
        }
        let folder = t.path().to_string_lossy().into_owned();
        assert_eq!(own_program(&folder, "OBS Studio"), "", "two programs, and neither is called like the entry");
        assert_eq!(own_program(&folder, "OBS64 Studio"), at("obs64.exe"));
        fs::remove_file(t.path().join("obs64.exe")).unwrap();
        assert_eq!(own_program(&folder, "OBS Studio"), at("obs-ffmpeg-mux.exe"), "the only one");
        assert_eq!(own_program("", "OBS"), "");

        let r = MemoryRegistry::default();
        let packed = r"HKLM\SOFTWARE\Classes\Installer\Products\87654321CBA9FED0214365870921BADC";
        r.set(packed, "ProductIcon", &Value::Text(at("chrome.ico"))).unwrap();
        let key = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{12345678-9ABC-0DEF-1234-56789012ABCD}";
        assert_eq!(msi_icon(&r, key), at("chrome.ico"));
        assert_eq!(msi_icon(&r, r"HKLM\x\Git_is1"), "");
    }

    #[test]
    fn store_packages_with_their_logo() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("Spotify");
        fs::create_dir_all(app.join("Assets")).unwrap();
        fs::write(app.join("AppxManifest.xml"), r#"<Properties><Logo>Assets\Store.png</Logo></Properties><uap:VisualElements Square44x44Logo="Assets\Small.png"/>"#).unwrap();
        for f in [
            "Small.targetsize-16.png",
            "Small.targetsize-48_altform-unplated.png",
            "Small.scale-200.png",
            "Small.targetsize-64_contrast-black.png",
        ] {
            fs::write(app.join("Assets").join(f), "").unwrap();
        }
        let list = [("SpotifyAB.SpotifyMusic", app.clone()), ("Gone", t.path().join("nowhere"))];
        let got = store_apps(list.into_iter().map(|(n, f)| (n.to_string(), f)).collect());
        assert_eq!(got.len(), 2);
        assert!(got[0].name == "Gone" && got[0].icon.is_none());
        assert_eq!(got[1].name, "SpotifyAB.SpotifyMusic");
        assert!(got[1].icon.as_ref().unwrap().ends_with("Small.targetsize-48_altform-unplated.png"));
    }
}
