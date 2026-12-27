//! A Windows notification from a program without a window.

use std::io;
use std::ptr::{null, null_mut, without_provenance};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, IDI_APPLICATION,
    LoadIconW, MSG, PostQuitMessage, RegisterClassW, SetTimer, WM_APP, WM_LBUTTONUP, WM_TIMER, WNDCLASSW,
};

use super::{ok, wide};

const SAID: u32 = WM_APP + 1;
// The notification was pressed, or went away by itself
const PRESSED: u32 = 0x405;
const GONE: u32 = 0x404;
static CLICKED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn answer(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let event = (l & 0xffff) as u32;
    if message == SAID && matches!(event, PRESSED | WM_LBUTTONUP) {
        CLICKED.store(true, Ordering::Relaxed);
    }
    if message == WM_TIMER || message == SAID && matches!(event, PRESSED | WM_LBUTTONUP | GONE) {
        // SAFETY: called by Windows in the thread that runs the loop below
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    // SAFETY: the values are the ones Windows has just given
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

fn put<const N: usize>(text: &str, to: &mut [u16; N]) {
    let units = text.encode_utf16().take(N - 1);
    to.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
}

/// Shows it for up to `seconds` and says whether the user pressed it.
pub fn show(title: &str, text: &str, seconds: u32) -> io::Result<bool> {
    let class = wide("SweepNotice");
    // SAFETY: the strings and structures outlive the calls they are given to. The window belongs to this thread, which
    // also runs its messages and destroys it; the icon is one of the program itself or of Windows and is never freed
    unsafe {
        let module = GetModuleHandleW(null());
        let about = WNDCLASSW {
            lpfnWndProc: Some(answer),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&about);
        let hwnd =
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), module, null());
        ok(i32::from(!hwnd.is_null()))?;
        let own = LoadIconW(module, without_provenance(1));
        let icon = if own.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { own };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_INFO,
            uCallbackMessage: SAID,
            hIcon: icon,
            hBalloonIcon: icon,
            dwInfoFlags: NIIF_USER | NIIF_LARGE_ICON,
            ..Default::default()
        };
        put("Sweep", &mut data.szTip);
        put(title, &mut data.szInfoTitle);
        put(text, &mut data.szInfo);
        let shown = ok(Shell_NotifyIconW(NIM_ADD, &data));
        if shown.is_ok() {
            SetTimer(hwnd, 1, seconds * 1000, None);
            let mut message = MSG::default();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
        DestroyWindow(hwnd);
        shown.map(|()| CLICKED.load(Ordering::Relaxed))
    }
}
