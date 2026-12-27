use std::collections::HashSet;
use std::io;
use std::ptr::null;

use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, WAIT_TIMEOUT};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, QueryFullProcessImageNameW, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

use super::{Handle, narrow, ok, wide};
use crate::sys::Process;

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
    list().into_iter().filter_map(|(id, _)| path_of(&open(id)?)).map(|p| p.to_lowercase()).collect()
}

pub fn all() -> Vec<Process> {
    let one = |(id, name)| {
        let process = open(id);
        let path = process.as_ref().and_then(path_of).unwrap_or_default();
        Process { id, name, path, started: process.as_ref().map_or(0, start_time) }
    };
    list().into_iter().map(one).collect()
}

fn open(id: u32) -> Option<Handle> {
    // SAFETY: a plain call; the result is checked by Handle::new
    Handle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) }).ok()
}

fn start_time(process: &Handle) -> u64 {
    let [mut started, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the process is open, the structures live through the call
    unsafe { GetProcessTimes(process.0, &mut started, &mut ended, &mut kernel, &mut user) };
    u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime)
}

/// Start a command line as it is.
pub fn start(command: &str) -> io::Result<Handle> {
    let info = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut process = PROCESS_INFORMATION::default();
    let mut command = wide(command);
    // SAFETY: the command ends with a zero and may be written to; the structures live through the call
    ok(unsafe {
        CreateProcessW(null(), command.as_mut_ptr(), null(), null(), 0, 0, null(), null(), &info, &mut process)
    })?;
    drop(Handle(process.hThread));
    Ok(Handle(process.hProcess))
}

/// `None` while it runs.
pub fn exit_code(process: &Handle) -> Option<u32> {
    // SAFETY: the process is open
    if unsafe { WaitForSingleObject(process.0, 0) } == WAIT_TIMEOUT {
        return None;
    }
    let mut code = 0;
    // SAFETY: the process is open, `code` lives through the call
    unsafe { GetExitCodeProcess(process.0, &mut code) };
    Some(code)
}

pub fn end(id: u32) -> io::Result<()> {
    // SAFETY: a plain call; the result is checked by Handle::new
    let process = Handle::new(unsafe { OpenProcess(PROCESS_TERMINATE, 0, id) })?;
    // SAFETY: the process is open with the right to end it
    ok(unsafe { TerminateProcess(process.0, 1) })
}

pub fn close_windows(processes: &[u32]) {
    unsafe extern "system" fn visit(window: HWND, processes: LPARAM) -> i32 {
        // SAFETY: the pointer is the one given to EnumWindows below, which returns before the list goes away
        let processes = unsafe { &*(processes as *const Vec<u32>) };
        let mut id = 0;
        // SAFETY: Windows gives a valid window; a message to it needs no memory
        unsafe {
            GetWindowThreadProcessId(window, &mut id);
            if processes.contains(&id) && IsWindowVisible(window) != 0 {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
        }
        1 // go on
    }
    let processes = processes.to_vec();
    // SAFETY: the list lives until the call returns
    unsafe { EnumWindows(Some(visit), &raw const processes as LPARAM) };
}

fn path_of(process: &Handle) -> Option<String> {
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
