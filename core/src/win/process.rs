use std::collections::HashSet;
use std::io;
use std::ptr::null;

use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, RECT, WAIT_TIMEOUT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, GetProcessId, GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess,
    PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW,
    GetWindowRect, GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible, PostMessageW, WM_CLOSE, WS_CAPTION,
};

use super::{Handle, narrow, ok, wide};
use crate::sys::{Process, Pulse};

/// Number, file name and parent of every running process.
fn list() -> Vec<(u32, String, u32)> {
    let mut out = Vec::new();
    // SAFETY: a plain call; the result is checked by Handle::new
    let Ok(snapshot) = Handle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return out };
    // SAFETY: a structure of numbers and text, all zeros are valid
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: the snapshot is open, the structure has its size filled in
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while more != 0 {
        out.push((entry.th32ProcessID, narrow(&entry.szExeFile), entry.th32ParentProcessID));
        // SAFETY: as above
        more = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    out
}

pub fn names() -> HashSet<String> {
    list().into_iter().map(|(_, name, _)| name.to_lowercase()).collect()
}

pub fn paths() -> Vec<String> {
    list().into_iter().filter_map(|(id, ..)| path_of(&open(id)?)).map(|p| p.to_lowercase()).collect()
}

pub fn all() -> Vec<Process> {
    let one = |(id, name, parent)| {
        let process = open(id);
        let path = process.as_ref().and_then(path_of).unwrap_or_default();
        Process { id, name, path, started: process.as_ref().map_or(0, start_time), parent }
    };
    list().into_iter().map(one).collect()
}

fn open(id: u32) -> Option<Handle> {
    // SAFETY: a plain call; the result is checked by Handle::new
    Handle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) }).ok()
}

fn start_time(process: &Handle) -> u64 {
    times(process).0
}

/// When it started and how long the processor has worked for it.
fn times(process: &Handle) -> (u64, u64) {
    let [mut started, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the process is open, the structures live through the call
    unsafe { GetProcessTimes(process.0, &mut started, &mut ended, &mut kernel, &mut user) };
    let long = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    (long(started), long(kernel) + long(user))
}

pub fn id(process: &Handle) -> u32 {
    // SAFETY: the process is open
    unsafe { GetProcessId(process.0) }
}

pub fn pulse(processes: &[u32]) -> Pulse {
    struct Seen<'a> {
        processes: &'a [u32],
        pulse: Pulse,
    }
    unsafe extern "system" fn visit(window: HWND, seen: LPARAM) -> i32 {
        // SAFETY: the pointer is the one given to EnumWindows below, which returns before the structure goes away
        let seen = unsafe { &mut *(seen as *mut Seen) };
        let mut id = 0;
        // SAFETY: Windows gives a valid window
        unsafe {
            GetWindowThreadProcessId(window, &mut id);
            if seen.processes.contains(&id) && IsWindowVisible(window) != 0 {
                seen.pulse.has_window = true;
                seen.pulse.is_hung |= IsHungAppWindow(window) != 0;
            }
        }
        1 // go on
    }
    let mut seen = Seen { processes, pulse: Pulse::default() };
    for process in processes.iter().filter_map(|id| open(*id)) {
        seen.pulse.work += times(&process).1;
        let mut io = IO_COUNTERS::default();
        // SAFETY: the process is open, the structure lives through the call
        if unsafe { GetProcessIoCounters(process.0, &mut io) } != 0 {
            seen.pulse.requests += io.ReadOperationCount + io.WriteOperationCount + io.OtherOperationCount;
        }
    }
    // SAFETY: the structure lives until the call returns
    unsafe { EnumWindows(Some(visit), &raw mut seen as LPARAM) };
    seen.pulse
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

/// A game, a film or a presentation takes the whole screen, also without a border.
pub fn is_screen_taken() -> bool {
    let mut state = 0;
    // SAFETY: the number lives through the call
    let said = unsafe { SHQueryUserNotificationState(&mut state) };
    match state {
        // The screen is locked or shows the screen saver: nobody is disturbed
        QUNS_NOT_PRESENT if said >= 0 => false,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE if said >= 0 => true,
        _ => is_front_covering(),
    }
}

/// The desktop, the taskbar, the Start menu, all windows side by side.
const SHELL: [&str; 5] =
    ["Progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"];

/// The window in front covers its screen without a title. While Windows keeps quiet for another reason, it does not say
/// that there is a game.
fn is_front_covering() -> bool {
    // SAFETY: plain questions about a window; one that is gone meanwhile answers with zeros
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return false;
        }
        let mut class = [0u16; 32];
        GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        let has_title = GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
        if has_title || SHELL.contains(&narrow(&class).as_str()) {
            return false; // an ordinary window, or the desktop itself
        }
        let mut place = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(window, &mut place) == 0
            || GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen) == 0
        {
            return false;
        }
        let all = screen.rcMonitor;
        place.left <= all.left && place.top <= all.top && place.right >= all.right && place.bottom >= all.bottom
    }
}

/// The next window of another program may come to the front. Works while the user is in ours.
pub fn let_others_in_front() {
    // SAFETY: a plain call; without the right to do it nothing happens
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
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
