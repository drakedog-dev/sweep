use std::collections::HashSet;

use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, QueryFullProcessImageNameW,
};

use super::{Handle, narrow};

/// Number and file name of every running process.
fn list() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: a plain call; the result is checked by Handle::new
    let Ok(snapshot) = Handle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return out };
    // SAFETY: a structure of numbers and text, all zeros are valid
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: the snapshot is open, the structure has its size filled in
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while more != 0 {
        out.push((entry.th32ProcessID, narrow(&entry.szExeFile)));
        // SAFETY: as above
        more = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    out
}

pub fn names() -> HashSet<String> {
    list().into_iter().map(|(_, name)| name.to_lowercase()).collect()
}

pub fn paths() -> Vec<String> {
    list().into_iter().filter_map(|(id, _)| path_of(id)).map(|p| p.to_lowercase()).collect()
}

fn path_of(id: u32) -> Option<String> {
    // SAFETY: a plain call; the result is checked by Handle::new
    let process = Handle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) }).ok()?;
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer is as long as `len` says
    let ok = unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| narrow(&buf[..len as usize]))
}

pub fn trim_memory() {
    for (id, _) in list() {
        // SAFETY: a plain call; the result is checked by Handle::new
        let process = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        if let Ok(process) = Handle::new(process) {
            // SAFETY: the process is open with the rights the call asks for
            unsafe { K32EmptyWorkingSet(process.0) };
        }
    }
}
