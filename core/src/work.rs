//! What people make themselves: projects, documents, recordings, saved games, bookmarks. None of it is junk, wherever it
//! lies and whatever it is called.

use std::path::Path;

use crate::fsx;

/// Only a project has them, at any depth.
const PROJECT: [&str; 13] = [
    ".git",
    ".hg",
    ".svn",
    ".vs",
    ".vscode",
    ".idea",
    "cargo.toml",
    "go.mod",
    "pubspec.yaml",
    "platformio.ini",
    "project.godot",
    "claude.md",
    "agents.md",
];
const PROJECT_FILES: [&str; 12] = [
    "sln",
    "slnx",
    "csproj",
    "vbproj",
    "fsproj",
    "vcxproj",
    "uproject",
    "code-workspace",
    "prproj",
    "aep",
    "drp",
    "ipynb",
];
/// A finished program may carry these too, but they lie at the top of a project.
const MANIFESTS: [&str; 19] = [
    "package.json",
    "tsconfig.json",
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "composer.json",
    "gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "cmakelists.txt",
    "makefile",
    "dockerfile",
    "docker-compose.yml",
    "compose.yaml",
    ".gitignore",
    ".editorconfig",
];
/// Without PDF, pictures and texts: programs bring plenty of those themselves.
#[rustfmt::skip]
const DOCUMENTS: [&str; 41] = [
    "doc", "docx", "docm", "odt", "rtf", "pages", "xls", "xlsx", "xlsm", "xlsb", "ods", "numbers", "ppt", "pptx", "pptm",
    "odp", "vsdx", "mpp", "accdb", "mdb", "one", "psd", "psb", "ai", "indd", "cdr", "xcf", "kra", "clip", "afphoto",
    "afdesign", "afpub", "fig", "sketch", "blend", "dwg", "rvt", "skp", "flp", "als", "cpr",
];
/// Recordings, saved games, mail, keys: a program may bring some of them, but they may as well be the user's.
#[rustfmt::skip]
const PERSONAL_FILES: [&str; 32] = [
    "mp4", "mov", "mkv", "avi", "wmv", "webm", "flac", "m4a", "aup3", "heic", "raw", "cr2", "cr3", "nef", "arw", "dng", "sav",
    "save", "savegame", "ess", "fos", "rpgsave", "wld", "pst", "ost", "eml", "kdbx", "kdb", "ppk", "gpg", "ovpn", "epub",
];
/// The same for folders, and for files of browsers. Games keep saves, add-ons and settings of the user in such folders, and
/// a launcher may have whole games in its own.
#[rustfmt::skip]
const PERSONAL: [&str; 39] = [
    "saves", "save", "savegame", "savegames", "saved games", "save games", "saved", "savedata", "save data", "gamesaves",
    "worlds", "players", "characters", "replays", "screenshots", "recordings", "captures", "wtf", "addons", "mods",
    "resourcepacks", "shaderpacks", "steamapps", ".egstore", "projects", "my projects", "workspace", "workspaces", "notes",
    "userdata", "user data", "tdata", "bookmarks", "places.sqlite", "logins.json", "key4.db", "wallet.dat", "profiles",
    "my games",
];
/// How deep the signs of a project are looked for: repositories lie near the top.
const DEPTH: usize = 3;

/// Folders with many things in them. Something of a project lying there does not make them one.
#[rustfmt::skip]
const PLACES: [&str; 17] = [
    "desktop", "documents", "downloads", "pictures", "music", "videos", "onedrive", "dropbox", "google drive",
    "рабочий стол", "документы", "загрузки", "изображения", "картинки", "музыка", "видео", "мои документы",
];

fn lower(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

/// Something called like this lies at the top of a project.
pub fn marks_project(name: &str) -> bool {
    let name = name.to_lowercase();
    is_project(&name) || MANIFESTS.contains(&name.as_str())
}

fn is_project(name: &str) -> bool {
    PROJECT.contains(&name) || PROJECT_FILES.contains(&extension(name))
}

fn is_document(name: &str) -> bool {
    // `~$report.docx` is a trace of Word, not a document
    !name.starts_with("~$") && DOCUMENTS.contains(&extension(name))
}

/// Downloads, Documents, OneDrive - Company and their like, or the home folder of somebody.
pub fn is_place(folder: &Path) -> bool {
    let name = lower(folder);
    PLACES.contains(&name.as_str())
        || name.starts_with("onedrive - ")
        || folder.parent().is_some_and(|p| lower(p) == "users")
}

/// Does `folder` lie among documents and pictures of the user? Downloads are not counted: they are other people's files.
pub fn is_personal(folder: &Path) -> bool {
    let personal = |name: &str| {
        let is_downloads = matches!(name, "downloads" | "загрузки");
        !is_downloads && PLACES.contains(&name) || name.starts_with("onedrive - ")
    };
    folder.iter().any(|part| personal(&part.to_string_lossy().to_lowercase()))
}

/// What the most precious thing in a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Inside {
    Nothing,
    /// Something that the user may have made or a program may have brought: only the user knows.
    Perhaps,
    /// Documents, or files that both projects and finished programs have at the top.
    Documents,
    Project,
}

/// Is there anybody's work in this folder, or is this file somebody's?
pub fn inside(path: &Path) -> Inside {
    let one = |name: &str| match name {
        _ if is_document(name) => Inside::Documents,
        _ if PERSONAL_FILES.contains(&extension(name)) => Inside::Perhaps,
        _ => Inside::Nothing,
    };
    if !path.is_dir() {
        return one(&lower(path));
    }
    let top = path.components().count();
    let mut found = Inside::Nothing;
    fsx::walk(path, &mut |p, md| {
        let (name, depth) = (lower(p), p.components().count() - top);
        let this = match name.as_str() {
            _ if depth <= DEPTH && is_project(&name) => Inside::Project,
            n if depth == 1 && MANIFESTS.contains(&n) => Inside::Documents,
            n if depth <= DEPTH && (PERSONAL.contains(&n) || n.starts_with("goggame-")) => Inside::Perhaps,
            n if md.is_file() => one(n),
            _ => Inside::Nothing,
        };
        found = found.max(this);
        // Packages of others bring the settings of their editors along
        found != Inside::Project && name != "node_modules"
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn inside_with(file: &str) -> Inside {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Foo");
        let file = file.split('/').fold(root.clone(), |p, part| p.join(part));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "x").unwrap();
        inside(&root)
    }

    #[test]
    fn projects_documents_and_programs() {
        for file in [".git/HEAD", "src/App.sln", "a/b/Cargo.toml", ".vscode/settings.json", "film/cut.prproj"] {
            assert_eq!(inside_with(file), Inside::Project, "{file}");
        }
        for file in ["package.json", "Makefile", "saved/Report.DOCX", "a/b/c/d/e/scheme.dwg"] {
            assert_eq!(inside_with(file), Inside::Documents, "{file}");
        }
        for file in
            ["Movies/game 12.mp4", "saves/1.dat", "a/b/c/d/world.sav", "User Data/Default/x", "Profiles/a/key4.db"]
        {
            assert_eq!(inside_with(file), Inside::Perhaps, "{file}");
        }
        for file in [
            "foo.exe",
            "resources/app/package.json",
            "node_modules/x/.idea/a.xml",
            "help/manual.pdf",
            "a/~$Report.docx",
            "a/b/c/d/.git/HEAD",
        ] {
            assert_eq!(inside_with(file), Inside::Nothing, "{file}");
        }
    }

    #[test]
    fn a_single_file() {
        let t = tempfile::tempdir().unwrap();
        for (name, expected) in
            [("Plan.xlsx", Inside::Documents), ("x.tmp", Inside::Nothing), ("film.MP4", Inside::Perhaps)]
        {
            fs::write(t.path().join(name), "x").unwrap();
            assert_eq!(inside(&t.path().join(name)), expected, "{name}");
        }
    }

    #[test]
    fn places_and_what_is_personal() {
        let p = |parts: &str| parts.split('/').collect::<std::path::PathBuf>();
        for place in ["Users/Ann", "Users/Ann/Downloads", "D/Документы", "Users/Ann/OneDrive - School"] {
            assert!(is_place(&p(place)), "{place}");
        }
        assert!(!is_place(&p("Users/Ann/Downloads/site")) && !is_place(&p("D/Work")));
        assert!(is_personal(&p("Users/Ann/Documents/Physics")) && is_personal(&p("D/Рабочий стол")));
        assert!(!is_personal(&p("Users/Ann/Downloads/x")) && !is_personal(&p("D/Games")));
    }
}
