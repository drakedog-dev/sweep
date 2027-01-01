//! What the drives of the made-up PC hold.

use std::path::PathBuf;
use std::time::Duration;

use sweep_core::Job;
use sweep_core::space::{Node, Space, folder_of};

/// A folder in which only small things lie: megabytes and files.
fn full(name: &str, mb: u64, files: u64) -> Node {
    let bytes = mb << 20;
    Node { name: name.into(), bytes, files, is_folder: true, inside: Vec::new(), rest: (bytes, files) }
}

fn file(name: &str, mb: u64) -> Node {
    Node { name: name.into(), bytes: mb << 20, files: 1, ..Node::default() }
}

fn dir(name: &str, inside: Vec<Node>) -> Node {
    folder_of(name.into(), inside, (0, 0))
}

fn system() -> Node {
    let windows = dir(
        "Windows",
        vec![
            full("WinSxS", 11_480, 98_412),
            full("System32", 9_960, 21_804),
            full("Installer", 2_870, 214),
            full("SoftwareDistribution", 1_930, 388),
            full("assembly", 1_610, 3_902),
            full("SystemApps", 940, 2_718),
            full("SysWOW64", 1_420, 4_961),
            full("Fonts", 412, 968),
            full("Temp", 236, 74),
        ],
    );
    let games = dir(
        "common",
        vec![
            dir("Portal 2", vec![full("portal2", 9_840, 1_904), full("portal2_dlc1", 2_260, 412), full("bin", 96, 61)]),
            full("Hades", 11_900, 1_120),
            full("Stardew Valley", 730, 1_388),
        ],
    );
    let steam =
        dir("Steam", vec![dir("steamapps", vec![games, full("workshop", 1_240, 96)]), full("package", 410, 22)]);
    let programs = dir(
        "Program Files",
        vec![
            full("Adobe", 13_700, 18_204),
            steam,
            full("JetBrains", 6_920, 9_410),
            full("Microsoft Office", 3_480, 1_893),
            full("LibreOffice", 1_160, 9_027),
            full("NVIDIA Corporation", 970, 612),
            full("Google", 840, 318),
            full("Mozilla Firefox", 388, 94),
        ],
    );
    let local = dir(
        "Local",
        vec![
            full("Docker", 14_200, 211),
            full("Google", 3_410, 9_804),
            full("Packages", 2_960, 7_116),
            full("Discord", 1_380, 1_204),
            full("Temp", 1_665, 842),
            full("NVIDIA", 790, 1_022),
        ],
    );
    let app_data = dir("AppData", vec![local, full("Roaming", 7_640, 24_310), full("LocalLow", 420, 218)]);
    let user = dir(
        "User",
        vec![
            app_data,
            dir(
                "Videos",
                vec![file("Summer 2026.mp4", 18_900), file("Birthday.mp4", 9_310), file("Screen recording.mkv", 4_120)],
            ),
            dir(
                "Downloads",
                vec![
                    file("Windows11_24H2.iso", 5_640),
                    file("ubuntu-26.04-desktop.iso", 5_910),
                    file("Photos from the phone.zip", 7_230),
                    full("Installers", 3_310, 64),
                ],
            ),
            full("Pictures", 21_400, 11_830),
            full("Documents", 4_860, 3_117),
            full("Desktop", 640, 52),
        ],
    );
    dir(
        r"C:\",
        vec![
            windows,
            programs,
            full("Program Files (x86)", 6_350, 8_805),
            dir(
                "ProgramData",
                vec![dir("Sweep", vec![full("Quarantine", 2_140, 318)]), full("Package Cache", 1_870, 143)],
            ),
            dir("Users", vec![user, full("Public", 210, 19)]),
            file("pagefile.sys", 9_728),
            file("hiberfil.sys", 6_528),
            file("swapfile.sys", 16),
        ],
    )
}

fn data() -> Node {
    let games = dir(
        "common",
        vec![
            full("Baldurs Gate 3", 148_900, 1_204),
            full("Red Dead Redemption 2", 121_600, 818),
            full("Cyberpunk 2077", 86_400, 402),
            full("The Witcher 3", 52_300, 1_870),
            full("Hollow Knight", 7_900, 212),
        ],
    );
    dir(
        r"D:\",
        vec![
            dir("SteamLibrary", vec![dir("steamapps", vec![games, full("shadercache", 9_300, 2_044)])]),
            dir(
                "Video",
                vec![file("Wedding 4K.mov", 212_000), file("Trip to the sea.mov", 96_400), full("Films", 216_000, 88)],
            ),
            dir(
                "Photos",
                vec![full("2026", 98_400, 21_040), full("2025", 74_900, 18_330), full("2024", 51_200, 14_127)],
            ),
            full("Projects", 68_700, 142_806),
            dir("Backup", vec![file("phone.tar", 61_300), full("Old laptop", 38_200, 30_551)]),
            full("Downloads", 21_900, 304),
            full("Music", 17_600, 2_210),
        ],
    )
}

/// The files of a tree with their paths.
fn files(node: &Node, path: &str, out: &mut Vec<(PathBuf, u64)>) {
    for n in &node.inside {
        let path = if path.ends_with('\\') { format!("{path}{}", n.name) } else { format!(r"{path}\{}", n.name) };
        if n.is_folder { files(n, &path, out) } else { out.push((path.into(), n.bytes)) }
    }
}

pub fn look(letter: char, slow: bool, job: &Job) -> Option<Space> {
    let root = if letter == 'C' { system() } else { data() };
    for step in 1..=40 {
        if job.cancelled() {
            return None;
        }
        if slow {
            job.step("space", root.bytes / 40 * step, root.files / 40 * step);
            std::thread::sleep(Duration::from_millis(80));
        }
    }
    let mut largest = Vec::new();
    files(&root, &root.name, &mut largest);
    largest.extend([
        (r"C:\Users\User\AppData\Local\Docker\wsl\disk\docker_data.vhdx".into(), 13_900 << 20),
        (r"C:\Program Files\Steam\steamapps\common\Portal 2\portal2\pak01_014.vpk".into(), 200 << 20),
    ]);
    largest.retain(|(path, _): &(PathBuf, u64)| path.to_string_lossy().starts_with(letter));
    largest.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    Some(Space { root, largest })
}
