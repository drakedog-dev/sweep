//! What this PC is made of and how busy it is.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, DISK_GEOMETRY_EX, DISK_PERFORMANCE, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_DISK_PERFORMANCE, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemFirmwareTable, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    RSMB, RelationProcessorCore,
};
use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;

use super::{Handle, narrow, wide};
use crate::pc::{Disk, Memory};

pub fn memory() -> Memory {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure has its size filled in; on failure it stays zero
    unsafe { GlobalMemoryStatusEx(&mut status) };
    Memory { total: status.ullTotalPhys, free: status.ullAvailPhys }
}

/// Seconds since Windows started. With fast startup a shutdown does not reset it, a restart does.
pub fn uptime() -> u64 {
    // SAFETY: takes nothing
    unsafe { GetTickCount64() / 1000 }
}

/// Physical cores and logical processors.
pub fn processors() -> (u32, u32) {
    // SAFETY: takes a number
    let threads = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    let mut len = 0;
    // SAFETY: asked with no buffer, Windows only says how long it has to be
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut len) };
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: the buffer is aligned and at least as long as stated
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, buf.as_mut_ptr().cast(), &mut len) } == 0 {
        return (0, threads);
    }
    // One record per core: its kind, its length in bytes, and details that are not needed here
    let (mut cores, mut at) = (0, 0);
    while at < len as usize / 8 {
        let size = (buf[at] >> 32) as usize;
        if size < 8 {
            break;
        }
        cores += 1;
        at += size / 8;
    }
    (cores, threads)
}

/// Idle and total processor time since the start, in the same units.
pub fn processor_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the three structures live through the call
    unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let number = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    (number(idle), number(kernel) + number(user)) // the kernel time includes the idle time
}

/// The tables the maker of the PC left in its firmware (SMBIOS), without their header.
pub fn firmware_tables() -> Vec<u8> {
    // SAFETY: asked with no buffer, Windows only says how long it has to be
    let len = unsafe { GetSystemFirmwareTable(RSMB, 0, null_mut(), 0) };
    let mut buf = vec![0u8; len as usize];
    // SAFETY: the buffer is as long as stated
    let got = unsafe { GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), len) } as usize;
    buf.truncate(got);
    buf.drain(..buf.len().min(8));
    buf
}

/// Name of every graphics adapter. One adapter is listed once per monitor output, so its registry key tells them apart.
pub fn graphics() -> Vec<String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for n in 0..64 {
        let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: null lists adapters; the structure has its size filled in
        if unsafe { EnumDisplayDevicesW(null(), n, &mut device, 0) } == 0 {
            break;
        }
        let key = narrow(&device.DeviceKey).to_lowercase();
        let key = key.rsplit_once('\\').map_or(key.as_str(), |(adapter, _)| adapter).to_string();
        if device.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER == 0 && !out.iter().any(|(k, _)| *k == key) {
            out.push((key, narrow(&device.DeviceString).trim().to_string()));
        }
    }
    out.into_iter().map(|(_, name)| name).collect()
}

/// The highest number a physical disk is looked for at.
const DISKS: u32 = 32;

fn open_disk(n: u32) -> Option<Handle> {
    open_device(&format!(r"\\.\PhysicalDrive{n}"))
}

fn open_device(name: &str) -> Option<Handle> {
    let path = wide(name);
    // SAFETY: the path ends with a zero. No access is asked for: that is enough for questions about the disk
    let raw = unsafe {
        CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
    };
    Handle::new(raw).ok()
}

/// Ask the disk; `answer` receives what it says. Returns the length of the answer.
fn ask<Q, A>(disk: &Handle, code: u32, question: Option<&Q>, answer: &mut A) -> Option<usize> {
    let mut got = 0;
    let (question, len) = question.map_or((null(), 0), |q| (std::ptr::from_ref(q).cast(), size_of::<Q>() as u32));
    // SAFETY: both buffers are as long as stated, nothing runs in the background
    let ok = unsafe {
        DeviceIoControl(
            disk.0,
            code,
            question,
            len,
            std::ptr::from_mut(answer).cast(),
            size_of::<A>() as u32,
            &mut got,
            null_mut(),
        )
    };
    (ok != 0).then_some(got as usize)
}

/// A buffer aligned for every structure read from it.
#[repr(C, align(8))]
struct Answer([u8; 4096]);

fn property(disk: &Handle, id: STORAGE_PROPERTY_ID) -> Option<Answer> {
    let question =
        STORAGE_PROPERTY_QUERY { PropertyId: id, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
    let mut answer = Answer([0; 4096]);
    ask(disk, IOCTL_STORAGE_QUERY_PROPERTY, Some(&question), &mut answer).map(|_| answer)
}

/// A USB stick, an external disk, a drive of the network, a disc: not built in.
pub fn is_portable(letter: char) -> bool {
    let root = wide(format!("{letter}:\\"));
    // SAFETY: the path ends with a zero
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return true;
    }
    let about = open_device(&format!(r"\\.\{letter}:")).and_then(|disk| property(&disk, StorageDeviceProperty));
    // SAFETY: the buffer is aligned, long enough and starts with this structure; all its bits are valid
    let bus = about.map(|a| unsafe { a.0.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>().read() }.BusType);
    matches!(bus, Some(4 | 7)) // FireWire and USB
}

pub fn disks() -> Vec<Disk> {
    (0..DISKS).filter_map(|n| describe(&open_disk(n)?)).collect()
}

fn describe(disk: &Handle) -> Option<Disk> {
    let about = property(disk, StorageDeviceProperty)?;
    // SAFETY: the buffer is aligned, long enough and starts with this structure; all its bits are valid
    let head = unsafe { about.0.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>().read() };
    let text = |at: u32| match at as usize {
        0 => String::new(),
        at => {
            let bytes = about.0.get(at..).unwrap_or_default();
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).trim().to_string()
        }
    };
    let (vendor, product) = (text(head.VendorIdOffset), text(head.ProductIdOffset));
    let mut size = Answer([0; 4096]);
    let size = ask::<u8, _>(disk, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None, &mut size).map(|_| {
        // SAFETY: as above
        unsafe { size.0.as_ptr().cast::<DISK_GEOMETRY_EX>().read() }.DiskSize
    });
    let ssd = property(disk, StorageDeviceSeekPenaltyProperty).map(|a| {
        // SAFETY: as above
        unsafe { a.0.as_ptr().cast::<DEVICE_SEEK_PENALTY_DESCRIPTOR>().read() }.IncursSeekPenalty == 0
    });
    Some(Disk {
        name: format!("{vendor} {product}").trim().to_string(),
        bytes: size.unwrap_or(0).max(0) as u64,
        ssd,
        bus: match head.BusType {
            1 | 10 => "SCSI",
            3 => "ATA",
            7 => "USB",
            8 => "RAID",
            9 => "iSCSI",
            11 => "SATA",
            12 | 13 => "SD",
            14 | 15 => "Virtual",
            17 => "NVMe",
            19 => "UFS",
            _ => "",
        },
    })
}

/// Bytes read and written by all physical disks since the counters started.
pub fn disk_traffic() -> u64 {
    let one = |n| {
        let mut counters = DISK_PERFORMANCE::default();
        ask::<u8, _>(&open_disk(n)?, IOCTL_DISK_PERFORMANCE, None, &mut counters)?;
        Some((counters.BytesRead.max(0) + counters.BytesWritten.max(0)) as u64)
    };
    (0..DISKS).filter_map(one).sum()
}
