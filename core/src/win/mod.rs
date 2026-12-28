//! Calls to Windows itself. The only place in the core with `unsafe`.

pub mod conpty;
pub mod dialog;
pub mod disk;
pub mod events;
pub mod hardware;
pub mod http;
pub mod icon;
pub mod notice;
pub mod packages;
pub mod process;
pub mod registry;
pub mod security;
pub mod service;
pub mod shell;
pub mod tray;

use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Globalization::{
    CP_ACP, GetLocaleInfoEx, GetUserDefaultUILanguage, LOCALE_IDEFAULTANSICODEPAGE, LOCALE_NAME_SYSTEM_DEFAULT,
    LOCALE_RETURN_NUMBER, MultiByteToWideChar,
};
use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

/// Text for Windows: UTF-16 with a zero at the end.
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    #[cfg(windows)]
    let units = std::os::windows::ffi::OsStrExt::encode_wide(text.as_ref()).collect::<Vec<u16>>();
    #[cfg(not(windows))]
    let units = text.as_ref().to_string_lossy().encode_utf16().collect::<Vec<u16>>();
    units.into_iter().chain([0]).collect()
}

/// Text from Windows, up to the first zero.
pub fn narrow(units: &[u16]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Turns the BOOL of a Windows call into a result.
pub fn ok(success: i32) -> io::Result<()> {
    if success != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Turns a WIN32_ERROR code into a result.
pub fn code(error: u32) -> io::Result<()> {
    if error == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(error as i32)) }
}

/// A handle that closes itself.
pub struct Handle(pub HANDLE);

impl Handle {
    pub fn new(raw: HANDLE) -> io::Result<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was checked when it was taken and is closed only here
        unsafe { CloseHandle(self.0) };
    }
}

pub fn is_admin() -> bool {
    // SAFETY: takes nothing, returns a BOOL
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn signed_in_user() -> Option<String> {
    let ask = |what| {
        let (mut text, mut len) = (null_mut(), 0);
        // SAFETY: null is this PC; Windows allocates the text and says how long it is
        let ok = unsafe { WTSQuerySessionInformationW(null_mut(), WTS_CURRENT_SESSION, what, &mut text, &mut len) };
        if ok == 0 || text.is_null() {
            return None;
        }
        // SAFETY: `len` is in bytes and covers the text with its zero
        let out = narrow(unsafe { std::slice::from_raw_parts(text, len as usize / 2) });
        // SAFETY: allocated by the call above, freed once
        unsafe { WTSFreeMemory(text.cast()) };
        Some(out).filter(|t| !t.is_empty())
    };
    Some(format!("{}\\{}", ask(WTSDomainName)?, ask(WTSUserName)?))
}

pub fn expand_vars(text: &str) -> String {
    let src = wide(text);
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: `src` ends with a zero, `buf` is as long as stated
        let n = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 {
            return text.to_string();
        }
        if n <= buf.len() {
            return narrow(&buf[..n]);
        }
        buf.resize(n, 0);
    }
}

/// `C:\Users\ANNSMI~1\Temp` in full. Windows gives some folders in the short form, and the same folder must not have
/// two names. What does not exist stays as it is.
pub fn long_path(path: PathBuf) -> PathBuf {
    let name = wide(&path);
    let mut out = [0u16; 1024];
    // SAFETY: `name` ends with a zero, `out` is as long as said
    let len = unsafe { GetLongPathNameW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    if len == 0 || len >= out.len() { path } else { narrow(&out[..len]).into() }
}

pub fn ui_language() -> u16 {
    // SAFETY: takes nothing, returns a number
    unsafe { GetUserDefaultUILanguage() }
}

/// The number of the single-byte encoding of this Windows. `CP_ACP` would not do: the manifest of Sweep asks for UTF-8,
/// so for Sweep, and only for it, "the encoding of Windows" is UTF-8, while files on the PC are written in the real one.
fn code_page() -> u32 {
    let mut page = 0u32;
    let what = LOCALE_IDEFAULTANSICODEPAGE | LOCALE_RETURN_NUMBER;
    // SAFETY: asked for a number, Windows writes four bytes, two characters in its count
    let n = unsafe { GetLocaleInfoEx(LOCALE_NAME_SYSTEM_DEFAULT, what, (&raw mut page).cast(), 2) };
    if n > 0 && page != 0 { page } else { CP_ACP }
}

pub fn ansi_text(bytes: &[u8]) -> String {
    let Ok(len) = i32::try_from(bytes.len()) else { return String::new() };
    let mut out = vec![0u16; bytes.len()]; // no single-byte or double-byte encoding makes text longer
    if len == 0 {
        return String::new();
    }
    // SAFETY: both buffers are as long as stated
    let n = unsafe { MultiByteToWideChar(code_page(), 0, bytes.as_ptr(), len, out.as_mut_ptr(), len) };
    String::from_utf16_lossy(&out[..n.max(0) as usize])
}
