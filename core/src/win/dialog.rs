//! The dialog of Windows for choosing a folder.

use std::path::PathBuf;

/// Waits until the user has chosen or closed it.
#[cfg(windows)]
pub fn choose_folder(title: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    use windows::core::{HSTRING, Result};

    let ask = || -> Result<String> {
        // SAFETY: COM is ready on this thread, every call gets what the one before has made, and the text is given back
        // after it was copied
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            dialog.Show(Some(GetForegroundWindow()))?; // over the window of Sweep, not behind it
            let text = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = text.to_string();
            CoTaskMemFree(Some(text.0.cast()));
            Ok(path.unwrap_or_default())
        }
    };
    // SAFETY: made ready and given up on the same thread
    let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let chosen = ask().ok().filter(|path| !path.is_empty());
    if ready.is_ok() {
        // SAFETY: as above, and nothing made with COM is left
        unsafe { CoUninitialize() };
    }
    chosen.map(PathBuf::from)
}

/// The crate behind the real one does not exist on other systems, where this file is only type-checked.
#[cfg(not(windows))]
pub fn choose_folder(title: &str) -> Option<PathBuf> {
    let _ = title;
    None
}
