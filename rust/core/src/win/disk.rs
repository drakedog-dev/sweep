use std::io;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

use super::{narrow, ok, wide};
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
        let (mut label, mut system) = ([0u16; 261], [0u16; 261]);
        // SAFETY: the buffers are as long as stated; the values not needed are null, which the call allows
        unsafe {
            GetVolumeInformationW(
                path.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                null_mut(),
                null_mut(),
                null_mut(),
                system.as_mut_ptr(),
                system.len() as u32,
            )
        };
        let (fixed, ntfs) = (kind == DRIVE_FIXED, narrow(&system) == "NTFS");
        out.push(Volume { letter, label: narrow(&label), total, free, fixed, ntfs });
    }
    out
}

/// A folder that administrators and Windows own and write to; everyone may read. The rights are there from the first
/// moment, and the owner matters: the owner of a folder can always change its rights.
pub fn create_admins_folder(folder: &Path) -> io::Result<()> {
    // Owner and group Administrators; nothing inherited; SYSTEM and Administrators everything, Users read
    let rights = wide("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)");
    let mut descriptor = null_mut();
    // SAFETY: the text ends with a zero; Windows allocates the descriptor
    ok(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    })?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let path = wide(folder);
    // SAFETY: the path ends with a zero, the descriptor lives until it is freed below
    let made = ok(unsafe { CreateDirectoryW(path.as_ptr(), &attributes) });
    // SAFETY: allocated by the first call, freed once
    unsafe { LocalFree(descriptor) };
    made
}
