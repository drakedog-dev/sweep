//! File operations that never follow links and never leave a half-moved folder behind.

use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Room that must stay free on the disk that receives files from another disk.
const KEEP_FREE: u64 = 1 << 30;
/// What is being copied to another disk has this at the end of its name.
const MOVING: &str = ".sweep-moving";
const PART: &str = ".part";

/// Size of a file, or of everything inside a folder. Links count as nothing.
pub fn size(path: &Path) -> u64 {
    measure(path).0
}

/// Bytes and files: of one file, or of everything inside a folder. Links count as nothing.
pub fn measure(path: &Path) -> (u64, u64) {
    let Ok(md) = fs::symlink_metadata(path) else { return (0, 0) };
    if md.is_file() {
        return (md.len(), 1);
    }
    let (mut bytes, mut files) = (0, 0);
    walk(path, &mut |_, md| {
        if md.is_file() {
            bytes += md.len();
            files += 1;
        }
        true
    });
    (bytes, files)
}

/// Visit everything inside a folder. `visit` returns whether to go into the folder it was given.
/// Links are shown but never entered; what cannot be read is skipped.
pub fn walk(root: &Path, visit: &mut dyn FnMut(&Path, &Metadata) -> bool) {
    let is_real_dir = fs::symlink_metadata(root).is_ok_and(|m| m.is_dir());
    let mut todo = if is_real_dir { vec![root.to_path_buf()] } else { Vec::new() };
    while let Some(dir) = todo.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            // On Windows this comes with the listing itself: no extra request to the disk
            let Ok(md) = entry.metadata() else { continue };
            let path = entry.path();
            if visit(&path, &md) && md.is_dir() {
                todo.push(path);
            }
        }
    }
}

/// Gets a folder and what lies directly in it, returns the folders to go into.
type VisitFolder<'a> = dyn FnMut(&Path, Vec<(PathBuf, Metadata)>) -> Vec<PathBuf> + 'a;

/// Visit everything inside a folder, one folder at a time. Links come as what they are; going into them is up to `visit`.
pub fn walk_folders(root: &Path, visit: &mut VisitFolder) {
    let mut todo = vec![root.to_path_buf()];
    while let Some(folder) = todo.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let inside = entries.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?))).collect();
        todo.extend(visit(&folder, inside));
    }
}

/// The program in this folder, or this very file, that is at work now. Windows lets go of the folder of a running program,
/// and the program fails later, when it looks for the rest of its files.
pub fn running_from(path: &Path) -> Option<PathBuf> {
    let is_program = |p: &Path| {
        let end = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        // Installers unpack programs that are called .tmp, those made of Python and Electron bring .pyd and .node
        ["exe", "dll", "tmp", "pyd", "node", "ocx"].contains(&end.as_str())
    };
    let works = |p: &Path| is_program(p) && crate::sys::is_in_use(p);
    if fs::symlink_metadata(path).is_ok_and(|md| md.is_file()) {
        return works(path).then(|| path.to_path_buf());
    }
    let mut found = None;
    walk(path, &mut |p, md| {
        if found.is_none() && md.is_file() && works(p) {
            found = Some(p.to_path_buf());
        }
        found.is_none()
    });
    found
}

/// A OneDrive file that is not on this disk: moving it would download it first and delete it in the cloud.
pub fn lives_in_the_cloud(md: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = md;
        false
    }
}

/// Not touched since `limit`; a folder counts as touched when anything inside it was, however deep.
pub fn older_than(path: &Path, limit: SystemTime) -> bool {
    let old = |md: &Metadata| md.modified().is_ok_and(|t| t < limit);
    let Ok(md) = fs::symlink_metadata(path) else { return false };
    if !md.is_dir() {
        return old(&md);
    }
    if !old(&md) || fs::read_dir(path).is_err() {
        return false;
    }
    let mut all = true;
    walk(path, &mut |_, md| {
        all &= old(md);
        all
    });
    all
}

/// Move a file or a folder, to another disk too. Either everything moves or nothing changes.
pub fn move_item(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Err(e) if e.kind() == ErrorKind::CrossesDevices => move_across(src, dst),
        other => other,
    }
}

/// Copy a file or a folder with everything in it. Either all of it is copied or nothing is left at `dst`.
pub fn copy(src: &Path, dst: &Path) -> io::Result<()> {
    let need = size(src);
    if let Some(free) = dst.parent().and_then(crate::sys::free_space)
        && free < need.saturating_add(KEEP_FREE)
    {
        return Err(io::Error::new(ErrorKind::StorageFull, "not enough room for a copy"));
    }
    if contains_link(src) {
        return Err(io::Error::new(ErrorKind::Unsupported, "has links inside, not copied"));
    }
    copy_tree(src, dst).inspect_err(|_| {
        let _ = remove(dst);
    })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn move_across(src: &Path, dst: &Path) -> io::Result<()> {
    if contains_link(src) {
        return Err(io::Error::new(ErrorKind::Unsupported, "has links inside, not moved to another disk"));
    }
    let need = size(src);
    if let Some(free) = dst.parent().and_then(crate::sys::free_space)
        && free < need.saturating_add(KEEP_FREE)
    {
        return Err(io::Error::new(ErrorKind::StorageFull, "not enough room for a copy on the other disk"));
    }
    // Renaming on the same disk fails at once while anything inside is open, so a program's folder is never
    // taken away by halves
    let hold = with_suffix(src, MOVING);
    fs::rename(src, &hold)?;
    let part = with_suffix(dst, PART);
    if let Err(e) = copy_tree(&hold, &part).and_then(|()| fs::rename(&part, dst)) {
        let _ = remove(&part);
        fs::rename(&hold, src)?;
        return Err(e);
    }
    // The copy is complete; whatever cannot be deleted here is only a leftover duplicate
    let _ = remove(&hold);
    Ok(())
}

/// A move to another disk was cut short: the PC lost power or the program was ended. What was there gets its name back
/// unless the copy is whole. Returns whether there was anything to do.
pub fn finish_move(src: &Path, dst: &Path, free: impl Fn(&Path) -> PathBuf) -> io::Result<bool> {
    let is_there = |p: &Path| fs::symlink_metadata(p).is_ok();
    let hold = with_suffix(src, MOVING);
    if !is_there(&hold) {
        return Ok(false);
    }
    if is_there(dst) {
        remove(&hold)?; // only the second copy was still on its way out
        return Ok(true);
    }
    let _ = remove(&with_suffix(dst, PART));
    fs::rename(&hold, if is_there(src) { free(src) } else { src.to_path_buf() })?;
    Ok(true)
}

fn contains_link(path: &Path) -> bool {
    let mut found = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    walk(path, &mut |_, md| {
        found |= md.is_symlink();
        !found
    });
    found
}

fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(src)?.is_dir() {
        return fs::copy(src, dst).map(|_| ());
    }
    fs::create_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
    }
    Ok(())
}

/// Delete for good, read-only files included. A link is deleted itself, never what it points to.
pub fn remove(path: &Path) -> io::Result<()> {
    let md = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    if !md.is_dir() {
        return remove_file(path, &md);
    }
    if fs::remove_dir_all(path).is_ok() {
        return Ok(());
    }
    walk(path, &mut |p, md| {
        make_writable(p, md);
        true
    });
    fs::remove_dir_all(path)
}

fn remove_file(path: &Path, md: &Metadata) -> io::Result<()> {
    fs::remove_file(path).or_else(|_| {
        make_writable(path, md);
        // a link to a folder is removed the way folders are
        fs::remove_file(path).or_else(|e| fs::remove_dir(path).map_err(|_| e))
    })
}

fn make_writable(path: &Path, md: &Metadata) {
    if !md.is_symlink() && md.permissions().readonly() {
        let mut p = md.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // about Unix; on Windows this clears one attribute
        p.set_readonly(false);
        let _ = fs::set_permissions(path, p);
    }
}

/// Write a whole file so that a crash leaves either the old one or the new one.
pub fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let part = with_suffix(path, ".new");
    fs::write(&part, text)?;
    fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tree(root: &Path) {
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/one"), "12345").unwrap();
        fs::write(root.join("a/b/two"), "123").unwrap();
    }

    #[test]
    fn measures_moves_and_removes() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        assert_eq!(size(&t.path().join("a")), 8);
        move_item(&t.path().join("a"), &t.path().join("z")).unwrap();
        assert!(!t.path().join("a").exists());
        assert_eq!(size(&t.path().join("z")), 8);
        let one = t.path().join("z/one");
        let mut p = fs::metadata(&one).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&one, p).unwrap();
        remove(&t.path().join("z")).unwrap();
        assert!(!t.path().join("z").exists());
        remove(&t.path().join("never there")).unwrap();
    }

    #[test]
    fn a_move_to_another_disk_is_whole() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        let (src, dst) = (t.path().join("a"), t.path().join("copy"));
        move_across(&src, &dst).unwrap();
        assert!(!src.exists() && fs::read_to_string(dst.join("b/two")).unwrap() == "123");
        let names: Vec<_> = fs::read_dir(t.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, ["copy"], "no helper files left");
    }

    #[test]
    fn a_failed_move_to_another_disk_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        let src = t.path().join("a");
        assert!(move_across(&src, &t.path().join("no such folder/copy")).is_err());
        assert_eq!(size(&src), 8);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        let (inside, outside) = (t.path().join("in"), t.path().join("a"));
        fs::create_dir(&inside).unwrap();
        std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
        assert_eq!(size(&inside), 0);
        assert!(move_across(&inside, &t.path().join("copy")).is_err(), "links do not go to another disk");
        remove(&inside).unwrap();
        assert_eq!(size(&outside), 8, "the target of the link is untouched");
    }

    #[test]
    fn age_of_a_folder_looks_at_everything_inside() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        let a = t.path().join("a");
        assert!(older_than(&a, SystemTime::now() + Duration::from_secs(60)));
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        assert!(!older_than(&a, hour_ago));
        #[cfg(unix)] // Windows does not open folders this way
        {
            let old = SystemTime::now() - Duration::from_secs(86400 * 3);
            for path in ["b/two", "b", "one", ""] {
                fs::File::open(a.join(path)).unwrap().set_modified(old).unwrap();
            }
            assert!(older_than(&a, hour_ago));
            fs::write(a.join("b/two"), "new").unwrap();
            assert!(!older_than(&a, hour_ago), "a file deep inside changed just now");
        }
    }
}
