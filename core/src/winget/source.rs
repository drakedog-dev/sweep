//! Is this update the right one, and does it come from its maker? Anybody can propose an entry for the catalogue, so Sweep
//! wants a proof of its own before it touches a program: either the maker is on the list below and the download comes from
//! the address that is known to be his, or the installed program itself names the site the download comes from. Without a
//! proof nothing is offered. Rather fewer updates, but each of them the right one.

use std::collections::BTreeSet;

use serde::Serialize;

use super::identity::{self, Relation};
use super::parse::{Package, shortened};
use crate::programs::Program;

/// Why an update can be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Proof {
    /// The maker and his address are on Sweep's own list.
    Listed,
    /// The installed program names the site the download comes from.
    SameSite,
}

/// Why it is not offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Doubt {
    /// Microsoft Store updates it; the installer from the website would be a second copy.
    Store,
    /// It updates itself, together with Windows or with a program of its own for that.
    Itself,
    /// Windows' list has no program for it.
    Nobody,
    /// A fork or another edition: FlClash X and FlClash, a program and its beta.
    Edition,
    /// The new version is a trial one.
    Early,
    /// The same name from another author.
    Author,
    /// The names are not the same.
    Name,
    /// Another line of the same program, Python 3.12 and 3.14, or another language.
    Line,
    /// The download does not come from an address that is known to be the maker's.
    Address,
    /// The catalogue gave no address or no checksum, or the connection is not encrypted.
    Unchecked,
}

/// Makers and where they publish, as [`owner`] names it. An id that ends with `.*` stands for everything of one maker.
/// Left out on purpose: programs whose catalogue entry leads to a mirror of somebody else (IrfanView, MSI Afterburner,
/// HWiNFO).
const MAKERS: &[(&str, &[&str])] = &[
    ("Apple.*", &["apple.com", "cdn-apple.com"]),
    ("Autodesk.*", &["autodesk.com"]),
    ("CPUID.*", &["cpuid.com"]),
    ("Corsair.*", &["corsair.com"]),
    ("Dell.*", &["dell.com"]),
    ("EclipseAdoptium.*", &["github.com/adoptium"]),
    ("Elgato.*", &["elgato.com"]),
    ("Google.*", &["google.com", "gvt1.com", "github.com/google"]),
    ("HP.*", &["hp.com"]),
    ("Intel.*", &["intel.com", "github.com/intel"]),
    ("JetBrains.*", &["jetbrains.com", "github.com/jetbrains"]),
    ("KDE.*", &["kde.org", "github.com/kde"]),
    ("Lenovo.*", &["lenovo.com"]),
    ("Logitech.*", &["logi.com", "logitech.com"]),
    (
        "Microsoft.*",
        &[
            "microsoft.com",
            "github.com/microsoft",
            "github.com/powershell",
            "github.com/azure",
            "github.com/dotnet",
            "sysinternals.com",
            "static.microsoft",
            "azcliprod.blob.core.windows.net",
        ],
    ),
    ("Mozilla.*", &["mozilla.net", "mozilla.org"]),
    ("Nvidia.*", &["nvidia.com"]),
    ("OpenVPNTechnologies.*", &["openvpn.org", "openvpn.net"]),
    ("Opera.*", &["opera.com"]),
    ("Proton.*", &["proton.me", "protondownload.com"]),
    ("Python.*", &["python.org"]),
    ("Samsung.*", &["samsung.com"]),
    ("VideoLAN.*", &["videolan.org"]),
    ("Zoom.*", &["zoom.us"]),
    ("7zip.7zip", &["github.com/ip7z"]),
    ("Adobe.Acrobat.Reader.32-bit", &["adobe.com"]),
    ("Adobe.Acrobat.Reader.64-bit", &["adobe.com"]),
    ("AgileBits.1Password", &["1password.com"]),
    ("Amazon.AWSCLI", &["awscli.amazonaws.com"]),
    ("Amazon.SAM-CLI", &["github.com/aws"]),
    ("Anthropic.Claude", &["claude.ai"]),
    ("AntibodySoftware.WizTree", &["diskanalyzer.com"]),
    ("AnyDesk.AnyDesk", &["anydesk.com"]),
    ("Anysphere.Cursor", &["cursor.com"]),
    ("Apache.OpenOffice", &["apache.org"]),
    ("ArduinoSA.IDE.stable", &["github.com/arduino"]),
    ("Audacity.Audacity", &["github.com/audacity"]),
    ("AutoHotkey.AutoHotkey", &["github.com/autohotkey"]),
    ("Balena.Etcher", &["github.com/balena-io"]),
    ("Bitwarden.Bitwarden", &["github.com/bitwarden"]),
    ("BlenderFoundation.Blender", &["blender.org"]),
    ("Brave.Brave", &["github.com/brave"]),
    ("calibre.calibre", &["calibre-ebook.com"]),
    ("Cloudflare.Warp", &["cloudflareclient.com"]),
    ("clsid2.mpc-hc", &["github.com/clsid2"]),
    ("CrystalDewWorld.CrystalDiskInfo", &["sourceforge.net/crystaldiskinfo"]),
    ("CrystalDewWorld.CrystalDiskMark", &["sourceforge.net/crystaldiskmark"]),
    ("darktable.darktable", &["github.com/darktable-org"]),
    ("Daum.PotPlayer", &["daumcdn.net"]),
    ("DBeaver.DBeaver.Community", &["github.com/dbeaver"]),
    ("Discord.Discord", &["discordapp.net"]),
    ("Ditto.Ditto", &["github.com/sabrogden"]),
    ("Docker.DockerDesktop", &["docker.com"]),
    ("DominikReichl.KeePass", &["sourceforge.net/keepass"]),
    ("dotPDN.PaintDotNet", &["github.com/paintdotnet"]),
    ("Dropbox.Dropbox", &["dropboxstatic.com"]),
    ("DuongDieuPhap.ImageGlass", &["github.com/d2phap"]),
    ("ElectronicArts.EADesktop", &["origin-a.akamaihd.net"]),
    ("Element.Element", &["element.io"]),
    ("EpicGames.EpicGamesLauncher", &["epicgames-download1.akamaized.net"]),
    ("FastStone.Viewer", &["faststonesoft.net"]),
    ("Figma.Figma", &["figma.com"]),
    ("File-New-Project.EarTrumpet", &["eartrumpet.app"]),
    ("Flow-Launcher.Flow-Launcher", &["github.com/flow-launcher"]),
    ("Foxit.FoxitReader", &["foxitsoftware.com"]),
    ("geeksoftwareGmbH.PDF24Creator", &["pdf24.org"]),
    ("GIMP.GIMP", &["gimp.org"]),
    ("GIMP.GIMP.3", &["gimp.org"]),
    ("Giorgiotani.Peazip", &["github.com/peazip"]),
    ("Git.Git", &["github.com/git-for-windows"]),
    ("GitHub.cli", &["github.com/cli"]),
    ("GitHub.GitHubDesktop", &["desktop.githubusercontent.com"]),
    ("GitHub.GitLFS", &["github.com/git-lfs"]),
    ("GodotEngine.GodotEngine", &["github.com/godotengine"]),
    ("GOG.Galaxy", &["gog.com"]),
    ("GoLang.Go", &["go.dev"]),
    ("Greenshot.Greenshot", &["github.com/greenshot"]),
    ("HandBrake.HandBrake", &["github.com/handbrake"]),
    ("IDRIX.VeraCrypt", &["github.com/veracrypt"]),
    ("ImageMagick.ImageMagick", &["github.com/imagemagick"]),
    ("Inkscape.Inkscape", &["inkscape.org"]),
    ("Insecure.Nmap", &["nmap.org"]),
    ("JAMSoftware.TreeSize.Free", &["jam-software.de"]),
    ("Joplin.Joplin", &["github.com/laurent22"]),
    ("JRSoftware.InnoSetup", &["github.com/jrsoftware"]),
    ("KeePassXCTeam.KeePassXC", &["github.com/keepassxreboot"]),
    ("Kitware.CMake", &["github.com/kitware"]),
    ("LLVM.LLVM", &["github.com/llvm"]),
    ("M2Team.NanaZip", &["github.com/m2team"]),
    ("Malwarebytes.Malwarebytes", &["mbamupdates.com"]),
    ("MediaArea.MediaInfo.GUI", &["mediaarea.net"]),
    ("Meltytech.Shotcut", &["github.com/mltframework"]),
    ("Mojang.MinecraftLauncher", &["mojang.com"]),
    ("MoritzBunkus.MKVToolNix", &["mkvtoolnix.download"]),
    ("MPC-BE.MPC-BE", &["github.com/aleksoid1978"]),
    ("mpv.net", &["github.com/mpvnet-player"]),
    ("Mumble.Mumble.Client", &["github.com/mumble-voip"]),
    ("Nextcloud.NextcloudDesktop", &["github.com/nextcloud-releases"]),
    ("nomacs.nomacs", &["github.com/nomacs"]),
    ("Notepad++.Notepad++", &["github.com/notepad-plus-plus"]),
    ("Notion.Notion", &["notion-static.com"]),
    ("Obsidian.Obsidian", &["github.com/obsidianmd"]),
    ("OBSProject.OBSStudio", &["github.com/obsproject"]),
    ("Ollama.Ollama", &["github.com/ollama"]),
    ("ONLYOFFICE.DesktopEditors", &["github.com/onlyoffice"]),
    ("OpenAI.ChatGPT", &["oaistatic.com"]),
    ("OpenJS.NodeJS.LTS", &["nodejs.org"]),
    ("OpenShot.OpenShot", &["github.com/openshot"]),
    ("OpenWhisperSystems.Signal", &["signal.org"]),
    ("Oracle.JavaRuntimeEnvironment", &["oracle.com"]),
    ("Oracle.VirtualBox", &["virtualbox.org"]),
    ("Overwolf.CurseForge", &["overwolf.com"]),
    ("Parsec.Parsec", &["parsec.app"]),
    ("PDFsam.PDFsam", &["github.com/torakiki"]),
    ("PeterPawlowski.foobar2000", &["foobar2000.org"]),
    ("Playnite.Playnite", &["github.com/josefnemec"]),
    ("Plex.Plex", &["plex.tv"]),
    ("Postman.Postman", &["pstmn.io"]),
    ("PrismLauncher.PrismLauncher", &["github.com/prismlauncher"]),
    ("PuTTY.PuTTY", &["the.earth.li"]),
    ("qBittorrent.qBittorrent", &["github.com/qbittorrent"]),
    ("Rakuten.Viber", &["viber.com"]),
    ("RARLab.WinRAR", &["rarlab.com"]),
    ("RaspberryPiFoundation.RaspberryPiImager", &["github.com/raspberrypi"]),
    ("rocksdanister.LivelyWallpaper", &["github.com/rocksdanister"]),
    ("Rufus.Rufus", &["github.com/pbatard"]),
    ("Rustlang.Rustup", &["rust-lang.org"]),
    ("ShareX.ShareX", &["github.com/sharex"]),
    ("SlackTechnologies.Slack", &["slack-edge.com"]),
    ("Spotify.Spotify", &["scdn.co"]),
    ("SublimeHQ.SublimeText.4", &["sublimetext.com"]),
    ("SumatraPDF.SumatraPDF", &["sumatrapdfreader.org"]),
    ("Syncthing.Syncthing", &["github.com/syncthing"]),
    ("Tailscale.Tailscale", &["tailscale.com"]),
    ("TeamSpeakSystems.TeamSpeakClient", &["teamspeak-services.com"]),
    ("TeamViewer.TeamViewer", &["teamviewer.com"]),
    ("TechPowerUp.GPU-Z", &["techpowerup.com"]),
    ("Telegram.TelegramDesktop", &["github.com/telegramdesktop"]),
    ("TheDocumentFoundation.LibreOffice", &["documentfoundation.org"]),
    ("TorProject.TorBrowser", &["torproject.org"]),
    ("Transmission.Transmission", &["github.com/transmission"]),
    ("Ubisoft.Connect", &["ubi.com"]),
    ("Unity.UnityHub", &["unity3d.com"]),
    ("Valve.Steam", &["steamstatic.com"]),
    ("Ventoy.Ventoy", &["github.com/ventoy"]),
    ("Vivaldi.Vivaldi", &["vivaldi.com"]),
    ("voidtools.Everything", &["voidtools.com"]),
    ("Winamp.Winamp", &["winamp.com"]),
    ("WinDirStat.WinDirStat", &["github.com/windirstat"]),
    ("WinSCP.WinSCP", &["sourceforge.net/winscp"]),
    ("WireGuard.WireGuard", &["wireguard.com"]),
    ("WiresharkFoundation.Wireshark", &["wireshark.org"]),
    ("XBMCFoundation.Kodi", &["kodi.tv"]),
    ("XnSoft.XnViewMP", &["xnview.com"]),
];

/// These look after themselves, and a second hand only disturbs them.
const ITSELF: [&str; 7] = [
    "Microsoft.Edge",
    "Microsoft.EdgeWebView2Runtime",
    "Microsoft.OneDrive",
    "Microsoft.Teams",
    "Microsoft.AppInstaller",
    "Microsoft.VisualStudio.*",
    "Valve.Steam",
];

/// Names that Windows shows for an entry of the catalogue that is called something else.
const ALSO: [(&str, &str); 6] = [
    ("Microsoft.DotNet.DesktopRuntime.*", "Microsoft Windows Desktop Runtime"),
    ("Microsoft.DotNet.AspNetCore.*", "Microsoft ASP.NET Core Shared Framework"),
    ("DominikReichl.KeePass", "KeePass Password Safe"),
    ("Oracle.JavaRuntimeEnvironment", "Java Update"),
    ("Oracle.VirtualBox", "Oracle VM VirtualBox"),
    ("OpenVPNTechnologies.OpenVPNConnect", "OpenVPN Connect"),
];

const TRIAL: [&str; 9] = ["alpha", "beta", "canary", "dev", "insider", "insiders", "nightly", "preview", "rc"];

/// Under these everybody gets a name of his own, so the whole name says whose it is.
const SHARED: [&str; 30] = [
    "akamaihd.net",
    "akamaized.net",
    "amazonaws.com",
    "appspot.com",
    "azureedge.net",
    "azurewebsites.net",
    "b-cdn.net",
    "backblazeb2.com",
    "blogspot.com",
    "cloudfront.net",
    "digitaloceanspaces.com",
    "earth.li",
    "fastly.net",
    "firebaseapp.com",
    "githubusercontent.com",
    "gitlab.io",
    "googleapis.com",
    "herokuapp.com",
    "itch.io",
    "myqcloud.com",
    "narod.ru",
    "netlify.app",
    "pages.dev",
    "r2.dev",
    "ucoz.ru",
    "vercel.app",
    "web.app",
    "windows.net",
    "wixsite.com",
    "wordpress.com",
];

/// Who stands behind an address: `7-zip.org`, `github.com/ip7z`, `sourceforge.net/winscp`. `None` when it says nothing
/// about that.
pub fn owner(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) || labels.iter().all(|l| l.parse::<u8>().is_ok()) {
        return None;
    }
    let mut folders = path.split(['/', '?', '#']).filter(|f| !f.is_empty()).map(str::to_lowercase);
    if let Some(name) = host.strip_suffix(".github.io") {
        return Some(format!("github.com/{name}"));
    }
    match host {
        "raw.githubusercontent.com" => return folders.next().map(|name| format!("github.com/{name}")),
        "github.com" | "gitlab.com" | "codeberg.org" | "bitbucket.org" | "gitee.com" => {
            return folders.next().map(|name| format!("{host}/{name}"));
        }
        "sourceforge.net" | "downloads.sourceforge.net" => {
            let projects = folders.next().is_some_and(|f| ["projects", "project", "p"].contains(&f.as_str()));
            return folders.next().filter(|_| projects).map(|name| format!("sourceforge.net/{name}"));
        }
        _ => {}
    }
    if let Some(name) = host.strip_suffix(".sourceforge.net").or(host.strip_suffix(".sourceforge.io")) {
        return Some(format!("sourceforge.net/{}", name.split('.').next()?));
    }
    if SHARED.iter().any(|s| host.ends_with(s)) {
        return Some(host.to_string());
    }
    // `name.co.uk`, `name.com.br`
    let end = &labels[labels.len().saturating_sub(2)..];
    let double =
        end[1].len() == 2 && ["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go"].contains(&end[0]);
    let keep = if double { 3 } else { 2 };
    Some(labels[labels.len().saturating_sub(keep)..].join("."))
}

fn fits(pattern: &str, id: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(start) => {
            id.len() >= start.len() && id.is_char_boundary(start.len()) && id[..start.len()].eq_ignore_ascii_case(start)
        }
        None => id.eq_ignore_ascii_case(pattern),
    }
}

/// Whether this is an address of the maker; `None` when he is not on the list, or publishes some things elsewhere and
/// this may be one of them.
fn listed(id: &str, from: &str) -> Option<bool> {
    let (pattern, owners) = MAKERS.iter().find(|(pattern, _)| fits(pattern, id))?;
    let there = owners.contains(&from);
    (there || !pattern.ends_with('*')).then_some(there)
}

/// The download is encrypted, has a checksum and an address that says whose it is.
fn download(package: &Package) -> Result<String, Doubt> {
    if !package.sha256 || !package.installer.starts_with("https://") {
        return Err(Doubt::Unchecked);
    }
    owner(&package.installer).ok_or(Doubt::Address)
}

/// May this package be installed on a PC that does not have it? Here no program can speak for the address: the maker is on
/// the list, or the download comes from the site the catalogue names as his.
pub fn may_install(id: &str, package: &Package) -> Result<Proof, Doubt> {
    let from = download(package)?;
    if let Some(there) = listed(id, &from) {
        return if there { Ok(Proof::Listed) } else { Err(Doubt::Address) };
    }
    // When the card names only the download, that is also the first link in it
    let home = Some(&package.homepage).filter(|h| **h != package.installer).and_then(|h| owner(h));
    if home.is_some_and(|o| o == from) { Ok(Proof::SameSite) } else { Err(Doubt::Address) }
}

/// May this package replace the installed program?
pub fn may_update(id: &str, available: &str, program: Option<&Program>, package: &Package) -> Result<Proof, Doubt> {
    if ITSELF.iter().any(|p| fits(p, id)) {
        return Err(Doubt::Itself);
    }
    let program = program.ok_or(Doubt::Nobody)?;
    let (mine, theirs) = (identity::owners(&program.urls), identity::owners(&package.urls));
    if !mine.is_empty() && !theirs.is_empty() && mine.is_disjoint(&theirs) {
        return Err(Doubt::Author);
    }
    let has = |text: &str, word: &str| text.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| w == word);
    // A stable version is never turned into a trial one. The name does not always say it, but the id or the version does
    if TRIAL.iter().any(|t| has(id, t) && !has(&program.name, t)) {
        return Err(Doubt::Edition);
    }
    if TRIAL.iter().any(|t| has(available, t) && !has(&program.name, t) && !has(&program.version, t)) {
        return Err(Doubt::Early);
    }
    let also = ALSO.iter().any(|(p, name)| fits(p, id) && identity::relation(&program.name, name) == Relation::Same);
    match identity::relation(&program.name, &package.name) {
        Relation::Same => {}
        _ if also => {}
        Relation::Unknown if same_letters(&program.name, &package.name) => {}
        Relation::Edition => return Err(Doubt::Edition),
        _ => return Err(Doubt::Name),
    }
    if another_line(program, &package.name) || another_language(&program.name, &package.name) {
        return Err(Doubt::Line);
    }
    let from = download(package)?;
    if let Some(there) = listed(id, &from) {
        return if there { Ok(Proof::Listed) } else { Err(Doubt::Address) };
    }
    let own: BTreeSet<String> = program.urls.iter().filter_map(|u| owner(u)).collect();
    if !own.contains(&from) {
        return Err(Doubt::Address);
    }
    if same_maker(&program.publisher, &package.publisher) { Ok(Proof::SameSite) } else { Err(Doubt::Author) }
}

/// Names that consist of numbers and letters only: 1Password, foobar2000.
fn same_letters(installed: &str, catalogue: &str) -> bool {
    let plain = |name: &str| -> String {
        identity::clean_title(name).to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
    };
    let (a, b) = (plain(installed), plain(catalogue));
    !a.is_empty() && a == b
}

fn numbers(name: &str) -> Vec<String> {
    let name = identity::without_brackets(name);
    let words = name.split(|c: char| !c.is_alphanumeric() && c != '.').map(|w| w.trim_matches('.'));
    let words = words.map(|w| w.strip_prefix(['v', 'V']).unwrap_or(w));
    words.filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || c == '.')).map(str::to_string).collect()
}

/// The catalogue means version 3.14 of something that lives next to 3.12, and the installed one is the other.
fn another_line(program: &Program, catalogue: &str) -> bool {
    if shortened(catalogue) {
        return false;
    }
    let mut mine = numbers(&program.name);
    mine.push(program.version.trim_start_matches(['v', 'V']).to_string());
    let begins =
        |long: &str, short: &str| long == short || long.strip_prefix(short).is_some_and(|r| r.starts_with('.'));
    numbers(catalogue).iter().any(|n| !mine.iter().any(|m| begins(m, n) || begins(n, m)))
}

/// Firefox in Russian is not replaced by the one in English: `(x64 ru)` and `(en-US)`.
fn another_language(installed: &str, catalogue: &str) -> bool {
    let languages = |name: &str| -> BTreeSet<String> {
        let inside = name.split(['(', '[']).skip(1).filter_map(|part| part.split([')', ']']).next());
        let is = |w: &&str| {
            let (first, rest) = w.split_once('-').unwrap_or((w, "XX"));
            let small = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase());
            small(first) && rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_uppercase())
        };
        inside.flat_map(|p| p.split_whitespace()).filter(is).map(str::to_string).collect()
    };
    let (a, b) = (languages(installed), languages(catalogue));
    !a.is_empty() && !b.is_empty() && a.is_disjoint(&b)
}

/// The version in the catalogue is newer than the one that is really there. winget lists some programs again and again,
/// because it cannot read their version.
pub fn is_newer(available: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).filter_map(|n| n.parse().ok()).collect()
    };
    let (mut a, mut b) = (parts(available), parts(current));
    if a.is_empty() || b.is_empty() {
        return available != current;
    }
    let long = a.len().max(b.len());
    a.resize(long, 0);
    b.resize(long, 0);
    match a.iter().zip(&b).find(|(a, b)| a != b) {
        // Python 3.12.10 is 3.12.10150.0 in the list of Windows
        Some((a, b)) if *b >= 1000 && *a < 1000 => *a > b / 1000,
        Some((a, b)) => a > b,
        None => false,
    }
}

/// `Zoom Communications, Inc.` and `Zoom Video Communications`.
fn same_maker(a: &str, b: &str) -> bool {
    const LEGAL: [&str; 24] = [
        "inc",
        "llc",
        "ltd",
        "gmbh",
        "corp",
        "corporation",
        "company",
        "co",
        "limited",
        "sa",
        "ag",
        "srl",
        "bv",
        "ab",
        "oy",
        "sro",
        "the",
        "and",
        "team",
        "project",
        "software",
        "foundation",
        "contributors",
        "developers",
    ];
    let words = |s: &str| -> BTreeSet<String> {
        let s = s.to_lowercase();
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 1 && !LEGAL.contains(w))
            .map(str::to_string)
            .collect()
    };
    let (a, b) = (words(a), words(b));
    a.is_empty()
        || b.is_empty()
        || !a.is_disjoint(&b)
        || a.iter()
            .any(|x| b.iter().any(|y| x.len().min(y.len()) > 3 && (x.contains(y.as_str()) || y.contains(x.as_str()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, version: &str, publisher: &str, site: &str) -> Program {
        let (name, version, publisher) = (name.into(), version.into(), publisher.into());
        Program { name, version, publisher, urls: vec![site.into()], ..Program::default() }
    }

    fn package(name: &str, publisher: &str, home: &str, installer: &str) -> Package {
        Package {
            name: name.into(),
            publisher: publisher.into(),
            homepage: home.into(),
            installer: installer.into(),
            sha256: true,
            urls: vec![home.into(), installer.into()],
            ..Package::default()
        }
    }

    #[test]
    fn who_stands_behind_an_address() {
        for (url, expected) in [
            ("https://www.7-zip.org/a/7z.exe", Some("7-zip.org")),
            ("https://download.videolan.org/vlc.exe", Some("videolan.org")),
            ("https://github.com/ip7z/7zip/releases/x.exe", Some("github.com/ip7z")),
            ("https://raw.githubusercontent.com/Foo/bar/x.exe", Some("github.com/foo")),
            ("https://foo.github.io/bar/", Some("github.com/foo")),
            ("https://sourceforge.net/projects/WinSCP/files/x.exe/download", Some("sourceforge.net/winscp")),
            ("https://winscp.sourceforge.io/", Some("sourceforge.net/winscp")),
            ("https://dl.example.co.uk/x.exe", Some("example.co.uk")),
            ("https://bucket.s3.amazonaws.com/x.exe", Some("bucket.s3.amazonaws.com")),
            ("https://user:word@example.com:8443/x", Some("example.com")),
            ("https://github.com/", None),
            ("https://sourceforge.net/x.exe", None),
            ("https://192.168.0.1/x.exe", None),
            ("https://localhost/x.exe", None),
            ("x.exe", None),
        ] {
            assert_eq!(owner(url).as_deref(), expected, "{url}");
        }
    }

    #[test]
    fn a_maker_from_the_list() {
        let seven = program("7-Zip 23.01 (x64)", "23.01", "Igor Pavlov", "");
        let at = |installer: &str| package("7-Zip", "Igor Pavlov", "https://7-zip.org/", installer);
        let may = |p: &Package| may_update("7zip.7zip", "26.07", Some(&seven), p);
        let good = at("https://github.com/ip7z/7zip/releases/download/26.07/7z2607-x64.exe");
        assert_eq!((may(&good), may_install("7zip.7zip", &good)), (Ok(Proof::Listed), Ok(Proof::Listed)));
        // The same entry after somebody has changed the address
        let bad = at("https://7-zip.org.example.com/7z.exe");
        assert_eq!((may(&bad), may_install("7zip.7zip", &bad)), (Err(Doubt::Address), Err(Doubt::Address)));
        assert_eq!(may(&at("http://github.com/ip7z/7zip/x.exe")), Err(Doubt::Unchecked), "not encrypted");
        assert_eq!(may(&Package { sha256: false, ..good.clone() }), Err(Doubt::Unchecked), "no checksum");
        assert_eq!(may(&Package::default()), Err(Doubt::Name), "the catalogue did not answer");
        assert_eq!(may_update("7zip.7zip", "26.07", None, &good), Err(Doubt::Nobody));
    }

    #[test]
    fn a_program_that_names_the_site_itself() {
        let tool = program("Some Tool 1.2", "1.2", "Some Maker Ltd.", "http://www.tool.example/help");
        let new = |home: &str, installer: &str| package("Some Tool", "Some Maker", home, installer);
        let may = |p: &Package| may_update("Maker.Tool", "1.3", Some(&tool), p);
        assert_eq!(may(&new("https://tool.example/", "https://dl.tool.example/tool.exe")), Ok(Proof::SameSite));
        // What the catalogue says about itself proves nothing for a program that is there
        let other = new("https://other.example/", "https://other.example/tool.exe");
        assert_eq!(may(&other), Err(Doubt::Address));
        assert_eq!(may_install("Maker.Tool", &other), Ok(Proof::SameSite));
        let mirror = new("https://tool.example/", "https://mirror.example/tool.exe");
        assert_eq!((may(&mirror), may_install("Maker.Tool", &mirror)), (Err(Doubt::Address), Err(Doubt::Address)));
        let alone = new("https://x.example/t.exe", "https://x.example/t.exe");
        assert_eq!(may_install("Maker.Tool", &alone), Err(Doubt::Address), "a download does not vouch for itself");
        let stranger =
            Package { publisher: "Nobody Known".into(), ..new("https://tool.example/", "https://tool.example/t.exe") };
        assert_eq!(may(&stranger), Err(Doubt::Author));
    }

    #[test]
    fn another_program_is_never_an_update() {
        let fork = program("FlClashX, версия 0.4.2", "0.4.2", "pluralplay", "https://github.com/pluralplay/FlClashX");
        let original = package(
            "FlClash",
            "chen08209",
            "https://github.com/chen08209",
            "https://github.com/chen08209/FlClash/releases/x.exe",
        );
        assert_eq!(may_update("chen08209.FlClash", "0.8", Some(&fork), &original), Err(Doubt::Author));
        let quiet = Program { urls: Vec::new(), ..fork };
        assert_eq!(may_update("chen08209.FlClash", "0.8", Some(&quiet), &original), Err(Doubt::Edition));
        let python = |v: &str| program(&format!("Python {v} (64-bit)"), v, "Python Software Foundation", "");
        let new = |line: &str| {
            package(
                &format!("Python {line}"),
                "Python Software Foundation",
                "https://python.org",
                "https://www.python.org/p.exe",
            )
        };
        let may = |v: &str, line: &str| may_update(&format!("Python.Python.{line}"), "9", Some(&python(v)), &new(line));
        assert_eq!((may("3.12.4", "3.12"), may("3.12.4", "3.14")), (Ok(Proof::Listed), Err(Doubt::Line)));
        let fox = |name: &str| program(name, "150.0", "Mozilla", "https://www.mozilla.org");
        let new = package("Mozilla Firefox (en-US)", "Mozilla", "https://mozilla.org", "https://cdn.mozilla.net/f.exe");
        let may = |name: &str| may_update("Mozilla.Firefox", "162.0", Some(&fox(name)), &new);
        assert_eq!(may("Mozilla Firefox (x64 en-US)"), Ok(Proof::Listed));
        assert_eq!(may("Mozilla Firefox (x64 ru)"), Err(Doubt::Line), "a Russian one does not become English");
    }

    #[test]
    fn trial_versions_and_those_that_update_themselves() {
        let git = program("GitHub Desktop", "3.4", "GitHub, Inc.", "https://desktop.github.com");
        let new = package(
            "GitHub Desktop",
            "GitHub, Inc.",
            "https://github.com",
            "https://desktop.githubusercontent.com/x.exe",
        );
        let may = |id: &str, version: &str| may_update(id, version, Some(&git), &new);
        assert_eq!(may("GitHub.GitHubDesktop", "4.0.1"), Ok(Proof::Listed));
        assert_eq!(may("GitHub.GitHubDesktop.Beta", "4.0.1"), Err(Doubt::Edition));
        assert_eq!(may("GitHub.GitHubDesktop", "4.1.0-beta2"), Err(Doubt::Early));
        assert_eq!(may("Microsoft.Edge", "160"), Err(Doubt::Itself));
        assert_eq!(may("microsoft.visualstudio.2022.community", "18"), Err(Doubt::Itself));
    }

    #[test]
    fn names_that_differ_and_mean_the_same() {
        let may = |id: &str, mine: &str, version: &str, theirs: &str, from: &str| {
            let p = program(mine, version, "", "");
            may_update(id, "99", Some(&p), &package(theirs, "", "https://x.example", from))
        };
        let microsoft = "https://download.microsoft.com/x.exe";
        for (id, mine, version, theirs, from) in [
            (
                "Microsoft.DotNet.DesktopRuntime.8",
                "Microsoft Windows Desktop Runtime - 8.0.11 (x64)",
                "8.0.11.34221",
                "Microsoft .NET Windows Desktop Runtime 8.0",
                microsoft,
            ),
            (
                "Microsoft.DotNet.AspNetCore.8",
                "Microsoft ASP.NET Core 8.0.34 - Shared Framework (x64)",
                "8.0.34",
                "Microsoft ASP.NET Core Runtime 8.0",
                microsoft,
            ),
            (
                "Microsoft.VCRedist.2015+.x64",
                "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810",
                "14.40.33810.0",
                "Microsoft Visual C++ v14 Redistributable (x64)",
                microsoft,
            ),
            (
                "DominikReichl.KeePass",
                "KeePass Password Safe 2.55",
                "2.55",
                "KeePass",
                "https://sourceforge.net/projects/keepass/files/x.exe/download",
            ),
            (
                "PeterPawlowski.foobar2000",
                "foobar2000 v2.1.2 (x64)",
                "2.1.2",
                "foobar2000",
                "https://www.foobar2000.org/x.exe",
            ),
            (
                "Telegram.TelegramDesktop",
                "Telegram Desktop",
                "5.9.0",
                "Telegram Desktop",
                "https://github.com/telegramdesktop/tdesktop/x.exe",
            ),
        ] {
            assert_eq!(may(id, mine, version, theirs, from), Ok(Proof::Listed), "{mine}");
        }
        let old = "Microsoft Visual C++ 2010  x64 Redistributable - 10.0.40219";
        let new = "Microsoft Visual C++ v14 Redistributable (x64)";
        assert_eq!(may("Microsoft.VCRedist.2015+.x64", old, "10.0.40219", new, microsoft), Err(Doubt::Line));
        let pro = may(
            "Adobe.Acrobat.Reader.64-bit",
            "Adobe Acrobat (64-bit)",
            "24",
            "Adobe Acrobat Reader (64-bit)",
            microsoft,
        );
        assert_eq!(pro, Err(Doubt::Name), "Acrobat Pro has the same name in Windows as the reader");
    }

    #[test]
    fn newer_versions() {
        assert!(is_newer("3.12.11", "3.12.10150.0"));
        for (new, old) in
            [("26.07", "23.01"), ("3.0.10", "3.0.9"), ("1.2.1", "1.2"), ("2.55.0.3", "2.55.0.2"), ("2", "")]
        {
            assert!(is_newer(new, old) && !is_newer(old, new) || old.is_empty(), "{new} {old}");
        }
        for (same, old) in [("1.2", "1.2.0"), ("3.14.7", "3.14.8"), ("v1.2", "1.2"), ("3.12.10", "3.12.10150.0")] {
            assert!(!is_newer(same, old), "{same} {old}");
        }
    }

    #[test]
    fn the_list_is_in_order() {
        let mut seen = BTreeSet::new();
        for (id, owners) in MAKERS {
            assert!(seen.insert(id.to_lowercase()), "{id} twice");
            assert!(!owners.is_empty() && owners.iter().all(|o| *o == o.to_lowercase() && !o.contains("://")), "{id}");
        }
        for offer in &crate::catalog::PROGRAMS {
            assert!(
                MAKERS.iter().any(|(p, _)| fits(p, offer.id)),
                "{} is offered, its maker is not on the list",
                offer.id
            );
        }
    }
}
