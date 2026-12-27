//! Apps from Microsoft Store and other MSIX packages.

use std::path::PathBuf;

#[cfg(windows)]
use windows::ApplicationModel::Package;
#[cfg(windows)]
use windows::Management::Deployment::PackageManager;
#[cfg(windows)]
use windows::core::{HSTRING, Result};

/// The packages of the signed-in user, without the libraries that apps share.
#[cfg(windows)]
fn mine<T>(read: impl Fn(&Package) -> Result<T>) -> Vec<T> {
    // An empty name means the current user
    let packages = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new()));
    let is_app = |p: &Package| !p.IsFramework().unwrap_or(true);
    packages.map(|all| all.into_iter().filter(is_app).filter_map(|p| read(&p).ok()).collect()).unwrap_or_default()
}

/// Name and folder of every app.
#[cfg(windows)]
pub fn list() -> Vec<(String, PathBuf)> {
    mine(|package| {
        // InstalledPath came with Windows 10 2004; before that only the folder object knows the path
        let folder = package.InstalledPath().or_else(|_| package.InstalledLocation()?.Path())?;
        Ok((package.Id()?.Name()?.to_string_lossy(), folder.to_os_string().into()))
    })
}

/// Family name (`SpotifyAB.SpotifyMusic_zpdnekdrzrea0`) and the name people see.
#[cfg(windows)]
pub fn titles() -> Vec<(String, String)> {
    mine(|package| {
        // The name in the Start menu ("Terminal"); the package may be called differently ("Windows Terminal")
        let shown = || package.GetAppListEntries()?.GetAt(0)?.DisplayInfo()?.DisplayName();
        let title = shown().or_else(|_| package.DisplayName()).map(|t| t.to_string_lossy()).unwrap_or_default();
        Ok((package.Id()?.FamilyName()?.to_string_lossy(), title))
    })
}

/// Names of the packages of every user of this PC. Needs administrator rights.
#[cfg(windows)]
pub fn of_everyone() -> Vec<String> {
    let packages = PackageManager::new().and_then(|m| m.FindPackages());
    let name = |p: Package| -> Result<String> { Ok(p.Id()?.Name()?.to_string_lossy()) };
    packages.map(|all| all.into_iter().filter_map(|p| name(p).ok()).collect()).unwrap_or_default()
}

/// The crate behind the real ones does not exist on other systems, where this file is only type-checked.
#[cfg(not(windows))]
pub fn list() -> Vec<(String, PathBuf)> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn titles() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn of_everyone() -> Vec<String> {
    Vec::new()
}
