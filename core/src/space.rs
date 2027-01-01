//! What takes the room on a drive: its folders with their sizes, the largest files, and what the well-known ones are for.
//! This only looks. Nothing here can change or delete anything.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::{Job, Text, fsx, games, mft, sys};

/// Smaller things are not listed one by one.
pub(crate) const SMALL: u64 = 1 << 20;
/// So many things of one folder are listed.
const MOST: usize = 300;
/// So many files are among the largest of the drive.
const LARGEST: usize = 200;
/// Folders this deep are dealt out to the threads: enough of them that no thread is left without work.
const DEPTH: usize = 3;

/// A folder or a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Node {
    pub name: String,
    pub bytes: u64,
    /// Files in it, however deep; one for a file.
    pub files: u64,
    pub is_folder: bool,
    /// The largest first. What is small is only counted, in `rest`.
    pub inside: Vec<Node>,
    /// Bytes and files of what is not listed.
    pub rest: (u64, u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Space {
    /// Its name is the whole path.
    pub root: Node,
    /// The largest files of the drive, wherever they lie.
    pub largest: Vec<(PathBuf, u64)>,
}

impl Space {
    /// The folder that lies there: the number of the next one on every step down.
    pub fn at(&self, way: &[usize]) -> Option<&Node> {
        way.iter().try_fold(&self.root, |node, n| node.inside.get(*n))
    }

    pub fn path(&self, way: &[usize]) -> PathBuf {
        let (mut node, mut path) = (&self.root, self.root.name.clone());
        let between = if path.contains('\\') { '\\' } else { '/' };
        for n in way {
            let Some(next) = node.inside.get(*n) else { break };
            if !path.ends_with(between) {
                path.push(between);
            }
            path.push_str(&next.name);
            node = next;
        }
        path.into()
    }
}

/// What the threads have seen so far.
#[derive(Default)]
struct Seen {
    bytes: AtomicU64,
    files: AtomicU64,
}

/// The largest files one thread has met.
#[derive(Default)]
pub(crate) struct Top(BinaryHeap<Reverse<(u64, PathBuf)>>);

impl Top {
    pub(crate) fn add(&mut self, bytes: u64, path: impl FnOnce() -> PathBuf) {
        if bytes < SMALL || self.0.len() >= LARGEST && self.0.peek().is_some_and(|least| bytes <= least.0.0) {
            return;
        }
        self.0.push(Reverse((bytes, path())));
        if self.0.len() > LARGEST {
            self.0.pop();
        }
    }

    /// The largest first.
    pub(crate) fn sorted(self) -> Vec<(PathBuf, u64)> {
        let mut all: Vec<(PathBuf, u64)> = self.0.into_iter().map(|Reverse((bytes, path))| (path, bytes)).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all
    }
}

/// Files with their sizes and folders, without links: what they lead to is counted where it lies.
fn list(folder: &Path, seen: &Seen, top: &mut Top) -> (Vec<Node>, Vec<(String, PathBuf)>) {
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(md) = entry.metadata() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if md.is_symlink() {
            continue;
        }
        if md.is_dir() {
            folders.push((name, entry.path()));
            continue;
        }
        // A file that OneDrive keeps only in the cloud takes no room here
        let bytes = if fsx::lives_in_the_cloud(&md) { 0 } else { md.len() };
        seen.bytes.fetch_add(bytes, Ordering::Relaxed);
        seen.files.fetch_add(1, Ordering::Relaxed);
        top.add(bytes, || entry.path());
        files.push(Node { name, bytes, files: 1, ..Node::default() });
    }
    (files, folders)
}

/// A folder out of what lies in it, and bytes and files of what has been counted already.
pub fn folder_of(name: String, mut inside: Vec<Node>, small: (u64, u64)) -> Node {
    let sum = |of: &[Node], with| of.iter().fold(with, |(bytes, files), n| (bytes + n.bytes, files + n.files));
    let (bytes, files) = sum(&inside, small);
    inside.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let listed = inside.iter().take(MOST).take_while(|n| n.bytes >= SMALL).count();
    let rest = sum(&inside[listed..], small);
    inside.truncate(listed);
    inside.shrink_to_fit();
    Node { name, bytes, files, is_folder: true, inside, rest }
}

fn walk(name: String, path: &Path, seen: &Seen, top: &mut Top, job: &Job) -> Node {
    if job.cancelled() {
        return Node::default();
    }
    let (mut inside, folders) = list(path, seen, top);
    inside.extend(folders.into_iter().map(|(name, path)| walk(name, &path, seen, top, job)));
    folder_of(name, inside, (0, 0))
}

/// The upper folders of the drive. Those at the bottom are still to be walked through, by their number.
enum Upper {
    Folder(String, Vec<Node>, Vec<Upper>),
    Later(usize),
}

fn plan(
    name: String,
    path: PathBuf,
    depth: usize,
    later: &mut Vec<(String, PathBuf)>,
    seen: &Seen,
    top: &mut Top,
) -> Upper {
    if depth == 0 {
        later.push((name, path));
        return Upper::Later(later.len() - 1);
    }
    let (files, folders) = list(&path, seen, top);
    let below = folders.into_iter().map(|(name, path)| plan(name, path, depth - 1, later, seen, top)).collect();
    Upper::Folder(name, files, below)
}

fn join(upper: Upper, walked: &mut [Option<Node>]) -> Node {
    match upper {
        Upper::Later(n) => walked[n].take().unwrap_or_default(),
        Upper::Folder(name, mut inside, below) => {
            inside.extend(below.into_iter().map(|u| join(u, walked)));
            folder_of(name, inside, (0, 0))
        }
    }
}

/// Look through a whole drive: in its file table when Windows lets us read it, which takes seconds, otherwise folder by
/// folder. Says which way it was.
pub fn look_at_drive(letter: char, used: u64, job: &Job, begin: fn()) -> (Option<Space>, String) {
    let root = format!(r"{letter}:\");
    let read = || mft::read(&mut sys::open_drive(letter)?, &root, job);
    let why = std::thread::scope(|scope| {
        // Folders may lie in folders hundreds of times over
        let thread = std::thread::Builder::new().stack_size(16 << 20);
        let started = thread.spawn_scoped(scope, || {
            begin();
            read()
        });
        started.and_then(|t| t.join().unwrap_or_else(|_| Err(std::io::Error::other("the table could not be read"))))
    });
    let why = match why {
        // Half of a drive says nothing about the whole of it
        Ok(space) if space.root.bytes >= used / 2 => return (Some(space), "file table".into()),
        Ok(space) => format!("only {} of {used} bytes", space.root.bytes),
        Err(e) => e.to_string(),
    };
    if job.cancelled() {
        return (None, "cancelled".into());
    }
    (look(Path::new(&root), job, begin), format!("folder by folder, {why}"))
}

/// Look through a folder or a whole drive. `job` hears how many bytes and files have been seen. `None`: it was cancelled.
/// `begin` is called in every thread before it starts, to let others go first.
pub fn look(root: &Path, job: &Job, begin: fn()) -> Option<Space> {
    let (seen, mut top, mut later) = (Seen::default(), Top::default(), Vec::new());
    let upper = plan(root.to_string_lossy().into_owned(), root.to_path_buf(), DEPTH, &mut later, &seen, &mut top);
    let threads = std::thread::available_parallelism().map_or(2, usize::from).clamp(2, 8);
    let next = AtomicUsize::new(0);
    let mut walked: Vec<Option<Node>> = Vec::new();
    walked.resize_with(later.len(), || None);
    std::thread::scope(|scope| {
        let work = || {
            begin();
            let (mut own, mut done) = (Top::default(), Vec::new());
            while let Some((n, (name, path))) = {
                let n = next.fetch_add(1, Ordering::Relaxed);
                later.get(n).map(|l| (n, l)).filter(|_| !job.cancelled())
            } {
                done.push((n, walk(name.clone(), path, &seen, &mut own, job)));
            }
            (own, done)
        };
        // Folders may lie in folders hundreds of times over
        let start = |_| std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, work);
        let workers: Vec<_> = (0..threads).map(start).collect();
        while workers.iter().flatten().any(|w| !w.is_finished()) {
            job.step("space", seen.bytes.load(Ordering::Relaxed), seen.files.load(Ordering::Relaxed));
            std::thread::sleep(Duration::from_millis(80));
        }
        for (own, done) in workers.into_iter().flatten().filter_map(|w| w.join().ok()) {
            own.0.into_iter().for_each(|Reverse((bytes, path))| top.add(bytes, || path));
            done.into_iter().for_each(|(n, node)| walked[n] = Some(node));
        }
    });
    if job.cancelled() {
        return None;
    }
    Some(Space { root: join(upper, &mut walked), largest: top.sorted() })
}

// ---- what it is ----

/// Whose business a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// Windows does not work without it.
    Windows,
    /// Sweep takes away what may go, on its page for junk or for drives.
    Junk,
    Drives,
    /// Programs and games are removed where they are listed.
    Programs,
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    pub whose: Whose,
    pub text: Text,
}

/// What a well-known folder or file is for. `path` begins with the drive.
pub fn about(path: &Path) -> Option<About> {
    let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty() && !p.ends_with(':')).collect();
    let (whose, ru, en) = match parts.as_slice() {
        ["windows"] => (
            Whose::Windows,
            "Сама Windows. Вручную отсюда ничего удалять нельзя: компьютер может не включиться.",
            "Windows itself. Delete nothing here by hand: the PC may not start any more.",
        ),
        ["windows", "winsxs"] => (
            Whose::Windows,
            "Запасные части Windows: с ними она обновляется и чинит себя. Удалять нельзя.",
            "Spare parts of Windows, for updates and repairs. Do not delete it.",
        ),
        ["windows", "installer"] => (
            Whose::Windows,
            "Без этих файлов программы нельзя ни обновить, ни удалить. Не трогайте их.",
            "Without these files programs can be neither updated nor removed. Leave them alone.",
        ),
        ["windows", "softwaredistribution", ..] => (
            Whose::Junk,
            "Скачанные обновления Windows. Установленные уже не нужны, их убирает раздел «Мусор».",
            "Downloaded updates of Windows. Those already installed are not needed, the Junk page takes them away.",
        ),
        ["windows", "temp"] | ["temp"] | [.., "appdata", "local", "temp"] => (
            Whose::Junk,
            "Временные файлы. Старые убирает раздел «Мусор», нужные он оставит.",
            "Temporary files. The Junk page takes the old ones away and leaves what is needed.",
        ),
        ["$recycle.bin", ..] => (Whose::Junk, "Корзина этого диска.", "The Recycle Bin of this drive."),
        ["windows.old" | "$windows.~bt" | "$windows.~ws", ..] => (
            Whose::Drives,
            "Прежняя Windows, осталась после большого обновления. Если всё работает, её можно убрать в разделе «Диски».",
            "The earlier Windows, left after a big update. When everything works, it can go on the Drives page.",
        ),
        ["windows", _, ..] => (
            Whose::Windows,
            "Часть Windows. Вручную отсюда ничего удалять нельзя.",
            "A part of Windows. Delete nothing here by hand.",
        ),
        ["pagefile.sys" | "swapfile.sys"] => (
            Whose::Windows,
            "Файл подкачки: сюда Windows складывает то, что не поместилось в память. Размер она выбирает сама.",
            "The page file: Windows puts here what does not fit into memory. It chooses the size itself.",
        ),
        ["$mft" | "$logfile" | "$extend" | "$bitmap" | "$secure" | "$mftmirr", ..] => (
            Whose::Windows,
            "Служебные записи самого диска: список всех файлов и журнал изменений. Без них диск не прочитать.",
            "Records of the drive itself: the list of all files and the journal of changes. It cannot be read without them.",
        ),
        ["hiberfil.sys"] => (
            Whose::Windows,
            "Файл сна. С ним компьютер быстрее включается и продолжает с того же места.",
            "The sleep file. With it the PC starts faster and goes on where it was.",
        ),
        ["system volume information", ..] => (
            Whose::Windows,
            "Точки восстановления Windows. Они пригодятся, если что-то пойдёт не так.",
            "Restore points of Windows. They help when something goes wrong.",
        ),
        ["recovery" | "$sysreset" | "boot" | "efi" | "perflogs", ..] => (
            Whose::Windows,
            "Нужна для запуска и восстановления Windows.",
            "Windows needs it to start and to repair itself.",
        ),
        ["program files" | "program files (x86)"] => (
            Whose::Programs,
            "Установленные программы. Удаляйте их в разделе «Установленные»: тогда не останется следов.",
            "Installed programs. Remove them on the Installed page, then no traces are left.",
        ),
        ["program files" | "program files (x86)", _, ..] => (
            Whose::Programs,
            "Файлы программы. Удаляйте не папку, а саму программу, в разделе «Установленные».",
            "Files of a program. Do not delete the folder, remove the program itself on the Installed page.",
        ),
        ["programdata", "sweep", ..] => (
            Whose::User,
            "Данные Sweep. Больше всего занимает карантин: очищенное лежит в нём 30 дней.",
            "The data of Sweep. Most of it is quarantine: what was cleaned stays there for 30 days.",
        ),
        ["programdata"] => (
            Whose::Programs,
            "Общие данные программ. Без них программы могут перестать работать.",
            "Data that programs share between users. Without it they may stop working.",
        ),
        [.., "appdata"] | [.., "appdata", "local" | "roaming" | "locallow"] => (
            Whose::Programs,
            "Настройки и данные программ. Если удалить отсюда папку, программа забудет всё, что знала.",
            "Settings and data of programs. Delete a folder here, and its program forgets everything it knew.",
        ),
        [.., "appdata", "local" | "roaming" | "locallow", _] => (
            Whose::Programs,
            "Данные одной программы. Без этой папки она начнёт с чистого листа.",
            "The data of one program. Without this folder it starts from nothing.",
        ),
        ["users"] => (
            Whose::User,
            "Здесь у каждого пользователя своя папка: документы, загрузки, фото и данные программ.",
            "Every user has a folder here: documents, downloads, pictures and the data of programs.",
        ),
        ["users", _] => (
            Whose::User,
            "Папка пользователя: документы, загрузки, фото и данные программ.",
            "The folder of a user: documents, downloads, pictures and the data of programs.",
        ),
        [.., "downloads" | "загрузки"] => (
            Whose::User,
            "Ваши загрузки. Здесь часто остаются установщики и архивы, которые уже не нужны.",
            "Your downloads. Installers and archives that nobody needs any more often stay here.",
        ),
        [.., "documents" | "desktop" | "pictures" | "videos" | "music" | "onedrive" | "документы" | "рабочий стол"] => {
            (Whose::User, "Ваши файлы. Sweep их не трогает.", "Your files. Sweep does not touch them.")
        }
        _ if parts.iter().any(|name| games::is_library(name)) => (
            Whose::Programs,
            "Игры. Удаляйте их в разделе «Установленные» или в лаунчере, тогда сохранения останутся.",
            "Games. Remove them on the Installed page or in their launcher, then your saves stay.",
        ),
        [.., name] if name.ends_with(".vhdx") || name.ends_with(".vmdk") || name.ends_with(".vdi") => (
            Whose::User,
            "Виртуальный диск, например WSL, Docker или виртуальной машины. Внутри целая система.",
            "A virtual disk of WSL, Docker or a virtual machine. There is a whole system in it.",
        ),
        [.., name] if name.ends_with(".iso") => (
            Whose::User,
            "Образ диска. После установки он обычно не нужен.",
            "An image of a disc. After an installation it is usually not needed.",
        ),
        _ => return None,
    };
    Some(About { whose, text: Text::new(ru, en) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: PathBuf, bytes: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(path).unwrap().set_len(bytes).unwrap();
    }

    #[test]
    fn sizes_add_up_and_the_largest_come_first() {
        const MB: u64 = 1 << 20;
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(r.join("film.mkv"), 30 * MB);
        put(r.join("note.txt"), 10);
        put(r.join("Games/Foo/data/one/two/deep.pak"), 50 * MB);
        put(r.join("Games/Foo/foo.exe"), 2 * MB);
        for n in 0..20 {
            put(r.join(format!("Cache/{n}.bin")), MB / 4);
        }
        fs::create_dir(r.join("empty")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(r.join("Games"), r.join("link")).unwrap();
        let said = std::sync::Arc::new(AtomicU64::new(0));
        let heard = std::sync::Arc::clone(&said);
        let job = Job::new(move |_, bytes, _| heard.store(bytes, Ordering::Relaxed));
        let s = look(r, &job, || ()).unwrap();
        assert_eq!((s.root.bytes, s.root.files), (87 * MB + 10, 24));
        let names: Vec<&str> = s.root.inside.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Games", "film.mkv", "Cache"]);
        assert_eq!(s.root.rest, (10, 1), "small things and empty folders are only counted");
        let cache = &s.root.inside[2];
        assert_eq!((cache.bytes, cache.inside.len(), cache.rest), (5 * MB, 0, (5 * MB, 20)));
        // Down to the file, over the folders that were dealt out to threads
        let way = [0, 0, 0, 0, 0, 0];
        assert_eq!(s.at(&way).unwrap().name, "deep.pak");
        assert_eq!(s.path(&way), r.join("Games/Foo/data/one/two/deep.pak"));
        assert!(s.at(&[9]).is_none() && s.at(&[]).is_some());
        let largest: Vec<u64> = s.largest.iter().map(|(_, bytes)| bytes / MB).collect();
        assert_eq!(largest, [50, 30, 2]);
        assert!(said.load(Ordering::Relaxed) <= s.root.bytes);
        job.cancel();
        assert!(look(r, &job, || ()).is_none(), "half of a drive says nothing about the whole of it");
    }

    #[test]
    fn well_known_folders() {
        let whose = |path: &str| about(Path::new(path)).map(|a| a.whose);
        for (path, expected) in [
            (r"C:\Windows", Some(Whose::Windows)),
            (r"C:\Windows\WinSxS", Some(Whose::Windows)),
            (r"C:\pagefile.sys", Some(Whose::Windows)),
            (r"C:\$Extend", Some(Whose::Windows)),
            (r"C:\$Recycle.Bin", Some(Whose::Junk)),
            (r"C:\Windows\Temp", Some(Whose::Junk)),
            (r"C:\Users\Ann\AppData\Local\Temp", Some(Whose::Junk)),
            (r"C:\Windows.old", Some(Whose::Drives)),
            (r"C:\Program Files (x86)", Some(Whose::Programs)),
            (r"C:\Users\Ann\AppData\Roaming", Some(Whose::Programs)),
            (r"D:\SteamLibrary", Some(Whose::Programs)),
            (r"D:\SteamLibrary\steamapps\common\Portal 2", Some(Whose::Programs)),
            (r"C:\Windows\System32\config", Some(Whose::Windows)),
            (r"C:\Program Files\Foo", Some(Whose::Programs)),
            (r"C:\Users\Ann\AppData\Local\Foo", Some(Whose::Programs)),
            (r"C:\Users\Ann", Some(Whose::User)),
            (r"C:\Users\Ann\Downloads", Some(Whose::User)),
            (r"D:\Images\system.iso", Some(Whose::User)),
            (r"D:\Projects", None),
            (r"D:\Backup\Windows", None),
            (r"D:\", None),
        ] {
            assert_eq!(whose(path), expected, "{path}");
        }
    }
}
