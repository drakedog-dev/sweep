use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
use windows_sys::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, MOVEFILE_DELAY_UNTIL_REBOOT,
    MoveFileExW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

use super::security::Descriptor;
use super::{Handle, narrow, ok, wide};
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

/// Another program has this file open or runs from it. Windows is asked about the file, so no program is touched: those
/// that guard games do not like it when somebody looks into them.
pub fn is_in_use(file: &Path) -> bool {
    let path = wide(file);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: the path ends with a zero; only what stands in the list of files is asked for, not the contents
    let raw = unsafe { CreateFileW(path.as_ptr(), FILE_READ_ATTRIBUTES, share, null(), OPEN_EXISTING, 0, null_mut()) };
    let Ok(handle) = Handle::new(raw) else { return false };
    // How many, then the number of every process that uses the file: this one among them
    let mut answer = [0usize; 33];
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the file is open, the buffer is aligned for the structure and as long as stated
    let code = unsafe {
        NtQueryInformationFile(
            handle.0,
            &mut status,
            answer.as_mut_ptr().cast(),
            size_of_val(&answer) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    if code == STATUS_INFO_LENGTH_MISMATCH {
        return true; // more than thirty of them
    }
    let count = (answer[0] & 0xffff_ffff).min(answer.len() - 1);
    code >= 0 && answer[1..=count].iter().any(|&id| id != std::process::id() as usize)
}

/// A folder that administrators and Windows own and write to; everyone may read. The rights are there from the first
/// moment, and the owner matters: the owner of a folder can always change its rights.
pub fn create_admins_folder(folder: &Path) -> io::Result<()> {
    // Owner and group Administrators; nothing inherited; SYSTEM and Administrators everything, Users read
    let rights = Descriptor::new("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)")?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.0,
        bInheritHandle: 0,
    };
    let path = wide(folder);
    // SAFETY: the path ends with a zero, the descriptor lives until the end of the function
    ok(unsafe { CreateDirectoryW(path.as_ptr(), &attributes) })
}

/// Windows deletes the file or the empty folder at the next restart. Needs administrator rights.
pub fn delete_at_restart(path: &Path) -> io::Result<()> {
    let path = wide(path);
    // SAFETY: the path ends with a zero; no new name means "delete"
    ok(unsafe { MoveFileExW(path.as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) })
}
