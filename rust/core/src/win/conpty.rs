//! A console program inside a hidden pseudo console (ConPTY, Windows 10 1809 and later).
//!
//! winget holds back its progress bar when its output goes to a pipe and prints it only at the end. Inside a pseudo
//! console it believes a terminal is attached and draws the bar live. No window is shown, no extra files are shipped.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Console::{COORD, HPCON};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Handle, code, ok, wide};
use crate::sys::{Decoder, Drawn};

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type Close = unsafe extern "system" fn(HPCON);

/// The two calls are looked up at run time: linked the usual way, Sweep would not start at all on a Windows
/// that does not have them.
fn calls() -> Option<(Create, Close)> {
    let name = wide("kernel32.dll");
    // SAFETY: the names end with zeros; kernel32 is loaded in every process and never unloaded
    let (create, close) = unsafe {
        let kernel = GetModuleHandleW(name.as_ptr());
        let find = |n: &std::ffi::CStr| GetProcAddress(kernel, n.as_ptr().cast());
        (find(c"CreatePseudoConsole")?, find(c"ClosePseudoConsole")?)
    };
    // SAFETY: these are the documented signatures of the two functions
    Some(unsafe {
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(close),
        )
    })
}

fn pipe() -> io::Result<(Handle, Handle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both handles live through the call, the rest is optional
    ok(unsafe { CreatePipe(&mut read, &mut write, null(), 0) })?;
    Ok((Handle(read), Handle(write)))
}

struct Console {
    id: HPCON,
    close: Close,
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: created by us and closed only here
        unsafe { (self.close)(self.id) };
    }
}

/// The list of extra attributes for a new process, with one place.
struct Attributes(Vec<usize>);

impl Attributes {
    fn with_console(console: &Console) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: asked with null, the call only says how much room it needs
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        // usize keeps the list aligned
        let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the room is as large as the call asked for
        ok(unsafe { InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), 1, 0, &mut size) })?;
        let mut list = Self(room);
        // SAFETY: the list is initialised; the console outlives it
        ok(unsafe {
            UpdateProcThreadAttribute(
                list.0.as_mut_ptr().cast(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.id as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        })?;
        Ok(list)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialised by us and deleted only here
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

fn start(command: &str, console: &Console) -> io::Result<Handle> {
    let mut attributes = Attributes::with_console(console)?;
    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // No inherited standard handles: the program must talk to the pseudo console, not to Sweep's own output
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.lpAttributeList = attributes.0.as_mut_ptr().cast();
    let mut process = PROCESS_INFORMATION::default();
    let mut command = wide(command);
    // SAFETY: the command ends with a zero and may be written to; the structures live through the call
    ok(unsafe {
        CreateProcessW(
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            null(),
            (&raw const info).cast(),
            &mut process,
        )
    })?;
    drop(Handle(process.hThread));
    Ok(Handle(process.hProcess))
}

fn read_all(output: &Handle, on_text: &mut (dyn FnMut(&str) + Send)) {
    let mut decoder = Decoder::default();
    let mut buf = vec![0u8; 8192];
    loop {
        let mut n = 0;
        // SAFETY: the buffer is as long as stated; the pipe is open for as long as `output` lives
        let more = unsafe { ReadFile(output.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) };
        if more == 0 || n == 0 {
            return;
        }
        on_text(&decoder.push(&buf[..n as usize]));
    }
}

/// Start `command` and hand over everything it draws until it ends.
pub fn run(
    command: &str,
    size: (i16, i16),
    timeout: Duration,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> io::Result<Drawn> {
    let (create, close) = calls().ok_or(io::ErrorKind::Unsupported)?;
    let (input, keep_input_open) = pipe()?;
    let (output, console_side) = pipe()?;
    let mut id = 0;
    let size = COORD { X: size.0, Y: size.1 };
    // SAFETY: the pipes are open, `id` lives through the call
    let hr = unsafe { create(size, input.0, console_side.0, 0, &mut id) };
    code(if hr < 0 { hr as u32 } else { 0 })?;
    let console = Console { id, close };
    // the console has its own copies; ours would keep the output open for ever
    drop((input, console_side));
    let process = start(command, &console)?;

    let output = &output;
    let wait = |ms: u32| {
        // SAFETY: a handle is a number, and this one stays open until the end of the function
        unsafe { WaitForSingleObject(process.0, ms) }
    };
    std::thread::scope(|threads| {
        let output = Shared(output);
        threads.spawn(move || {
            let Shared(output) = { output };
            read_all(output, on_text);
        });
        let end = Instant::now() + timeout;
        let mut out = None;
        while wait(250) == WAIT_TIMEOUT {
            if Instant::now() > end {
                // SAFETY: the process is ours
                unsafe { TerminateProcess(process.0, 1) };
                out = Some(Drawn::TimedOut);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200)); // let the last frame through
        drop(console); // ends the output, so the reader stops
        drop(keep_input_open);
        let mut exit = 0;
        // SAFETY: the process handle is open, `exit` lives through the call
        ok(unsafe { GetExitCodeProcess(process.0, &mut exit) })?;
        Ok(out.unwrap_or(Drawn::Exit(exit)))
    })
}

/// A handle that another thread may read from.
struct Shared<'a>(&'a Handle);
// SAFETY: a pipe handle can be used from any thread; only one thread reads from it
unsafe impl Send for Shared<'_> {}
