use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW,
};

use super::wide;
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
