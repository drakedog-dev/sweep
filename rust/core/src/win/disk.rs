use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

use super::{narrow, wide};
use crate::sys::Volume;

fn space(folder: &Path) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    let path = wide(folder);
    // SAFETY: the path ends with a zero, the numbers live through the call
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, null_mut()) };
    (ok != 0).then_some((free, total))
}

pub fn free_space(folder: &Path) -> Option<u64> {
    space(folder).map(|(free, _)| free)
}

pub fn volumes() -> Vec<Volume> {
    // SAFETY: takes nothing, returns a bit per letter
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for (n, letter) in ('A'..='Z').enumerate() {
        if mask & (1 << n) == 0 {
            continue;
        }
        let root = format!("{letter}:\\");
        let path = wide(&root);
        // SAFETY: the path ends with a zero
        let kind = unsafe { GetDriveTypeW(path.as_ptr()) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            continue;
        }
        let Some((free, total)) = space(Path::new(&root)).filter(|(_, total)| *total > 0) else { continue };
        let mut label = [0u16; 261];
        // SAFETY: the buffer is as long as stated; the values not needed are null, which the call allows
        unsafe {
            GetVolumeInformationW(
                path.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            )
        };
        out.push(Volume { letter, label: narrow(&label), total, free });
    }
    out
}
