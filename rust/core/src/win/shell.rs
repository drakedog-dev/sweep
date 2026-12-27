use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHGetPathFromIDListW, SHQUERYRBINFO,
    SHQueryRecycleBinW,
};

use super::{narrow, wide};
use crate::sys::{BinInfo, run_hidden};

fn root(drive: Option<char>) -> Option<Vec<u16>> {
    drive.map(|d| wide(format!("{d}:\\")))
}

pub fn recycle_bin(drive: Option<char>) -> BinInfo {
    let root = root(drive);
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: the path ends with a zero or is null, which means all drives; the structure has its size filled in
    let hr = unsafe { SHQueryRecycleBinW(root.as_ref().map_or(null(), |r| r.as_ptr()), &mut info) };
    if hr < 0 {
        return BinInfo::default();
    }
    BinInfo { bytes: info.i64Size.max(0) as u64, items: info.i64NumItems.max(0) as u64 }
}

pub fn empty_recycle_bin(drive: Option<char>) -> io::Result<()> {
    // Windows answers with an error when there is nothing to empty
    if recycle_bin(drive).items == 0 {
        return Ok(());
    }
    let root = root(drive);
    let quietly = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: as above; no window owns the call
    let hr = unsafe { SHEmptyRecycleBinW(null_mut(), root.as_ref().map_or(null(), |r| r.as_ptr()), quietly) };
    if hr < 0 { Err(io::Error::from_raw_os_error(hr)) } else { Ok(()) }
}

/// Explorer reads the visual effects again.
pub fn refresh_desktop() {
    // Not an official call, but the one every tool uses; without it the change comes with the next sign-in
    let _ = run_hidden("rundll32.exe", &["user32.dll,UpdatePerUserSystemParameters", "1", "True"]);
}

/// `None` when the list is damaged or names something that is not a file.
pub fn path_of_items(list: &[u8]) -> Option<String> {
    // Every item starts with its length, and a length of zero ends the list. Windows trusts the lengths, so they are
    // checked here: a damaged shortcut must not make it read past the end
    let mut at = 0;
    loop {
        let len = usize::from(u16::from_le_bytes(list.get(at..at + 2)?.try_into().ok()?));
        if len == 0 {
            break;
        }
        if len < 2 {
            return None;
        }
        at += len;
    }
    let mut path = vec![0u16; 1024]; // the call writes up to 260 characters
    // SAFETY: the list was checked to end inside its buffer, the path has more room than the call may use
    let done = unsafe { SHGetPathFromIDListW(list.as_ptr().cast(), path.as_mut_ptr()) };
    Some(narrow(&path)).filter(|p| done != 0 && !p.is_empty())
}
