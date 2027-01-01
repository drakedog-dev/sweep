//! Folders of programs and games, wherever they are installed, and how games differ from other programs.
//!
//! A game keeps its caches, its settings, the add-ons of the user and a record of its own files in its folder: World of
//! Warcraft in `D:\World of Warcraft` is no place to look for junk. Its saves lie in AppData under its name, and it is
//! often removed by Steam or another launcher, which goes on running afterwards.

use std::collections::HashSet;
use std::path::Path;

use crate::programs::Program;
use crate::registry::Registry;
use crate::uninstall::names;
use crate::{Env, programs, regclean, sys};

/// Files that only a program has, by extension.
const PROGRAM_FILES: [&str; 6] = ["exe", "dll", "ocx", "jar", "pak", "asar"];
/// What lies at the top of a program or a game whose files begin deeper, and the marks that launchers leave.
#[rustfmt::skip]
const MARKS: [&str; 19] = [
    "bin", "bin32", "bin64", "binaries", "win32", "win64", "x64", "x86", "_commonredist", "__installer", "__redist",
    ".build.info", ".product.db", ".egstore", "_retail_", "_classic_", "steam_appid.txt", "libraryfolder.vdf",
    "launcher_profiles.json",
];
/// Folders full of games: whatever lies there belongs to one of them.
#[rustfmt::skip]
const LIBRARIES: [&str; 16] = [
    "games", "игры", "my games", "steamapps", "steamlibrary", "epic games", "xboxgames", "windowsapps", "wpsystem",
    "battle.net", "riot games", "rockstar games", "ea games", "origin games", "gog games", "ubisoft games",
];
/// Pictures of effects that a graphics driver has worked out for games. Without them every game stutters until they are
/// made again, so they are not junk even in the Temp folder.
const SHADERS: [&str; 7] = ["nv_cache", "dxcache", "dxccache", "glcache", "vkcache", "d3dscache", "shadercache"];

/// Something called like this lies directly in the folder of a program or a game.
pub fn marks_program(name: &str) -> bool {
    let name = name.to_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, e)| e);
    PROGRAM_FILES.contains(&end) || MARKS.contains(&name.as_str()) || name.starts_with("goggame-")
}

/// A folder where launchers or the user keep games.
pub fn is_library(name: &str) -> bool {
    LIBRARIES.contains(&name.to_lowercase().as_str())
}

/// The cache of shaders, or the folder of a graphics driver around it.
pub fn holds_shaders(folder: &Path) -> bool {
    let is = |p: &Path| SHADERS.contains(&p.file_name().unwrap_or_default().to_string_lossy().to_lowercase().as_str());
    let inside = || std::fs::read_dir(folder).into_iter().flatten().flatten().any(|e| is(&e.path()));
    folder.is_dir() && (is(folder) || inside())
}

/// Folders of all installed programs, as Windows lists them.
pub struct Homes(HashSet<String>);

impl Homes {
    #[cfg(test)]
    pub fn none() -> Self {
        Self::of(&[])
    }

    #[cfg(test)]
    pub fn of(folders: &[std::path::PathBuf]) -> Self {
        Self(folders.iter().map(|f| plain(&f.to_string_lossy())).collect())
    }

    pub fn read(env: &Env, reg: &impl Registry) -> Self {
        let keys = programs::SOURCES
            .iter()
            .flat_map(|root| reg.subkeys(root).into_iter().map(move |k| format!(r"{root}\{k}")));
        let location = |key: String| {
            let value = reg.value(&key, "InstallLocation")?;
            Some(sys::expand_vars(value.text()?).trim().trim_matches('"').to_string())
        };
        // A program that names the whole drive or the documents of the user does not make them its own
        Self(keys.filter_map(location).filter(|p| names::may_be_own_folder(env, p)).map(|p| plain(&p)).collect())
    }

    pub fn has(&self, folder: &Path) -> bool {
        !self.0.is_empty() && self.0.contains(&plain(&folder.to_string_lossy()))
    }
}

fn plain(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Is this a game, as far as its entry tells? Then what it has outside its folder may be saves and settings.
pub fn is_game(program: &Program) -> bool {
    let (key, command) = (program.key.to_lowercase(), plain(&program.uninstall));
    // Blizzard removes its launcher the same way as its games
    if names::plain(&program.name) == "battle net" {
        return false;
    }
    let words = ["blizzard uninstaller", "--uninstall-product", "uninstall_game", r"\eainstaller\", "goggame"];
    // The launcher of Battle.net lives in `Battle.net`, a game in a folder of it. The folder is not known when it is gone
    let started = regclean::program_of(&program.uninstall);
    let in_library = |path: &str| path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).skip(1).any(is_library);
    names::last_part(&key).starts_with("steam app ")
        || removed_by_launcher(program)
        || words.iter().any(|w| command.contains(w))
        || in_library(&program.location)
        || in_library(started.rsplit_once(['\\', '/']).map_or("", |(folder, _)| folder))
}

/// The command in the entry only tells a launcher to remove the game: Steam, Ubisoft Connect, Riot, Rockstar. The launcher
/// asks the user, does it in its own time and goes on running, or it was running before.
pub fn removed_by_launcher(program: &Program) -> bool {
    let command = program.uninstall.to_lowercase();
    let started = regclean::program_of(&command);
    ["steam://", "uplay://", "origin2://", "goggalaxy://", "com.epicgames.launcher://"]
        .iter()
        .any(|l| command.contains(l))
        || command.contains("--uninstall-product=")
        || names::last_part(&started) == "launcher.exe" && command.contains("-uninstall=")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{MemoryRegistry, Value};

    fn program(key: &str, location: &str, uninstall: &str) -> Program {
        Program { key: key.into(), location: location.into(), uninstall: uninstall.into(), ..Program::default() }
    }

    #[test]
    fn what_makes_a_folder_a_program() {
        for yes in
            ["Wow.exe", "World of Warcraft Launcher.exe", ".build.info", "Binaries", "UnityPlayer.DLL", "data.pak"]
        {
            assert!(marks_program(yes), "{yes}");
        }
        for yes in ["goggame-1207658924.info", "server.jar", "bin", ".egstore", "_retail_"] {
            assert!(marks_program(yes), "{yes}");
        }
        for no in ["Plan.docx", "film.mkv.part", "old.log", "photos", "executive.txt", "exe", "robin"] {
            assert!(!marks_program(no), "{no}");
        }
        assert!(is_library("Games") && is_library("Игры") && is_library("XboxGames") && !is_library("Games of 2019"));
    }

    #[test]
    fn games_and_those_who_remove_them() {
        let steam = r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/730"#;
        for (key, location, command, launcher) in [
            (r"HKLM\X\Uninstall\Steam App 730", r"D:\Steam\steamapps\common\Game", steam, true),
            (r"HKLM\X\Uninstall\Uplay Install 635", r"D:\U\R6", r#""C:\U\upc.exe" uplay://uninstall/635"#, true),
            (
                r"HKCU\X\Uninstall\Riot Game valorant.live",
                r"C:\Riot Games\VALORANT\live",
                r#""C:\Riot Games\Riot Client\RiotClientServices.exe" --uninstall-product=valorant --uninstall-patchline=live"#,
                true,
            ),
            (r"HKLM\X\Uninstall\{1}", r"D:\GTA", r#""C:\R\Launcher\Launcher.exe" -uninstall=gta5"#, true),
            (
                r"HKLM\X\Uninstall\World of Warcraft",
                r"D:\World of Warcraft",
                r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --lang=ruRU --uid=wow"#,
                false,
            ),
            (r"HKLM\X\Uninstall\Quake_is1", r"D:\Games\Quake", r#""D:\Games\Quake\unins000.exe""#, false),
            (r"HKLM\X\Uninstall\Moved_is1", "", r#""E:\Games\Moved\unins000.exe""#, false),
        ] {
            let p = program(key, location, command);
            assert!(is_game(&p), "{key}");
            assert_eq!(removed_by_launcher(&p), launcher, "{key}");
        }
        for (key, location, command) in [
            (r"HKLM\X\Uninstall\7-Zip", r"C:\Program Files\7-Zip", r"C:\Program Files\7-Zip\Uninstall.exe"),
            (r"HKLM\X\Uninstall\Steam", r"C:\Program Files (x86)\Steam", r"C:\Program Files (x86)\Steam\uninstall.exe"),
            (r"HKLM\X\Uninstall\Foo", r"C:\Foo", r#"C:\Foo\launcher.exe /x"#),
            (r"HKLM\X\Uninstall\Web", "", r#"C:\b.exe --uninstall --app-url=https://uninstall.example"#),
        ] {
            let p = program(key, location, command);
            assert!(!is_game(&p) && !removed_by_launcher(&p), "{key}");
        }
    }

    #[test]
    fn homes_of_programs() {
        let r = MemoryRegistry::default();
        let add = |name: &str, location: &str| {
            let key = format!(r"{}\{name}", programs::SOURCES[0]);
            r.set(&key, "InstallLocation", &Value::Text(location.into())).unwrap();
        };
        add("a", "\"D:\\World of Warcraft\\\"");
        add("b", r"D:\");
        add("c", r"C:\Users\Ann\Documents\Thing");
        add("d", "D:/Emulators/Foo/");
        let env =
            Env { user: r"C:\Users\Ann".into(), personal: vec![r"C:\Users\Ann\Documents".into()], ..Env::default() };
        let homes = Homes::read(&env, &r);
        assert!(homes.has(Path::new(r"d:\world of warcraft")) && homes.has(Path::new(r"D:\Emulators\Foo")));
        assert!(!homes.has(Path::new(r"D:\")) && !homes.has(Path::new(r"C:\Users\Ann\Documents\Thing")));
        assert!(!Homes::none().has(Path::new(r"D:\World of Warcraft")));
    }

    #[test]
    fn shaders_are_no_junk() {
        let t = tempfile::tempdir().unwrap();
        let folder = |path: &str| {
            let folder = path.split('/').fold(t.path().to_path_buf(), |p, part| p.join(part));
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        folder("NVIDIA Corporation/NV_Cache");
        assert!(holds_shaders(&t.path().join("NVIDIA Corporation")) && holds_shaders(&folder("D3DSCache")));
        assert!(!holds_shaders(&folder("NVIDIA installer/Display.Driver")) && !holds_shaders(&t.path().join("none")));
    }
}
