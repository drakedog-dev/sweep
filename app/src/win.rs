//! The window as Windows sees it: round corners, a shadow, fonts, the language.

use slint::winit_030::winit::window::{Window, WindowAttributes};

/// Before the window is made.
pub fn attributes(a: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    {
        use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
        a.with_undecorated_shadow(true).with_class_name("SweepWindow")
    }
    #[cfg(not(windows))]
    a
}

/// The part of the main screen without the taskbar in its own pixels (left, top, width, height), and the scale of Windows.
pub fn work_area() -> Option<([f32; 4], f32)> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
        let mut r = RECT::default();
        // SAFETY: Windows writes one rectangle into the one that is given to it
        let scale = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut r).cast()), Default::default()).ok()?;
            GetDpiForSystem() as f32 / 96.0
        };
        let area = [r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32];
        (area[2] > 0.0 && area[3] > 0.0 && scale > 0.0).then_some((area, scale))
    }
    #[cfg(not(windows))]
    None
}

/// Round corners on Windows 11 and no line of Windows' own around the window. Windows 10 ignores both.
/// The top row of pixels belongs to Windows (that is what the shadow costs), so it gets the colour of the page.
pub fn dress(window: &Window, light: bool) {
    #[cfg(windows)]
    {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use slint::winit_030::winit::window::Theme;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
        };
        // Otherwise winit goes back to the look of Windows whenever some setting changes, an installed program is enough
        window.set_theme(Some(if light { Theme::Light } else { Theme::Dark }));
        let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        for (what, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32),
            (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
            (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
            (DWMWA_CAPTION_COLOR, if light { 0x00FA_FAFA } else { 0x0014_1212 }),
        ] {
            // SAFETY: the window is alive, and every one of these attributes is four bytes long
            let _ = unsafe { DwmSetWindowAttribute(hwnd, what, (&raw const value).cast(), 4) };
        }
    }
    #[cfg(not(windows))]
    let _ = (window, light);
}

/// Say why the program does not start. There is no window of our own yet.
pub fn complain(text: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
        use windows::core::{HSTRING, w};
        // SAFETY: both strings live until the box is closed
        unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Sweep"), MB_ICONERROR) };
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// In front of everything else, also when it was minimised.
pub fn to_front(window: &Window) {
    #[cfg(windows)]
    {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
        let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        // SAFETY: the window is alive
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// Sweep is open already: its window comes to the front with this page, and this start is over. Two copies would clean
/// the same files and overwrite each other's settings.
pub fn is_open_already(page: usize) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
        };
        use windows::core::{PCWSTR, w};
        // SAFETY: the names are constants; the mutex is kept until the process ends, which is what it is for
        unsafe {
            let first = CreateMutexW(None, false, w!("Local\\Sweep window"));
            if first.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
                return false;
            }
            // The other one has just been started when it does not listen yet
            if sweep_core::sys::call_the_other(page) {
                return true;
            }
            if let Ok(window) = FindWindowW(w!("SweepWindow"), PCWSTR::null()) {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            true
        }
    }
    #[cfg(not(windows))]
    {
        let _ = page;
        false
    }
}

/// The end of the program, at once. The usual way out lets every library of Windows say goodbye, and one of them can
/// wait for a thread that is not there any more: an installer then waits for Sweep in vain. Everything is saved by now.
pub fn end() -> ! {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the handle of the process itself is always good
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
    std::process::exit(0)
}

/// This thread gives way to everything else: looking through a drive must not make the mouse stutter.
pub fn give_way() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: the handle of the current thread is always good and needs no closing
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}
