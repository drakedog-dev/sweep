//! Apps from Microsoft Store and other MSIX packages of the current user.

use std::path::PathBuf;

/// Name and folder of every app. Libraries that apps share are left out.
#[cfg(windows)]
pub fn list() -> Vec<(String, PathBuf)> {
    use windows::ApplicationModel::Package;
    use windows::Management::Deployment::PackageManager;
    use windows::core::{HSTRING, Result};

    fn read(package: &Package) -> Result<Option<(String, PathBuf)>> {
        if package.IsFramework()? {
            return Ok(None);
        }
        // InstalledPath came with Windows 10 2004; before that only the folder object knows the path
        let folder = package.InstalledPath().or_else(|_| package.InstalledLocation()?.Path())?;
        Ok(Some((package.Id()?.Name()?.to_string_lossy(), folder.to_os_string().into())))
    }

    // An empty name means the current user
    let packages = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new()));
    packages.map(|all| all.into_iter().filter_map(|p| read(&p).ok().flatten()).collect()).unwrap_or_default()
}

/// The crate behind the real one does not exist on other systems, where this file is only type-checked.
#[cfg(not(windows))]
pub fn list() -> Vec<(String, PathBuf)> {
    Vec::new()
}
