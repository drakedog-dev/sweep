//! What the rest of the core asks from the operating system. On Windows the answers come from `win`;
//! elsewhere there is nothing to ask, so tests of everything above this layer run on any machine.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::process::Command;

use crate::registry::Registry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinInfo {
    pub bytes: u64,
    pub items: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Volume {
    pub letter: char,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

impl Volume {
    pub fn used_percent(&self) -> u32 {
        if self.total == 0 { 0 } else { ((self.total - self.free) as f64 * 100.0 / self.total as f64).round() as u32 }
    }
}

macro_rules! per_system {
    ($($(#[$doc:meta])* pub fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $win:path, else $other:expr;)*) => {$(
        $(#[$doc])*
        pub fn $name($($arg: $ty),*) -> $ret {
            #[cfg(any(windows, feature = "wincheck"))]
            return $win($($arg),*);
            #[cfg(not(any(windows, feature = "wincheck")))]
            { $(let _ = $arg;)* $other }
        }
    )*};
}

per_system! {
    /// The process has administrator rights.
    pub fn is_admin() -> bool = crate::win::is_admin, else false;
    /// Names of running programs, lower case: `firefox.exe`.
    pub fn process_names() -> HashSet<String> = crate::win::process::names, else HashSet::new();
    /// Full paths of running programs, lower case.
    pub fn process_paths() -> Vec<String> = crate::win::process::paths, else Vec::new();
    /// What the Recycle Bin holds: on one drive, or on all of them.
    pub fn recycle_bin(drive: Option<char>) -> BinInfo = crate::win::shell::recycle_bin, else BinInfo::default();
    /// Empty the Recycle Bin. Cannot be undone.
    pub fn empty_recycle_bin(drive: Option<char>) -> io::Result<()> = crate::win::shell::empty_recycle_bin, else Ok(());
    /// Fixed and removable drives with a disk in them. Network drives are other people's files and are left out.
    pub fn volumes() -> Vec<Volume> = crate::win::disk::volumes, else Vec::new();
    /// Free space on the disk that holds this folder; `None` when unknown.
    pub fn free_space(folder: &Path) -> Option<u64> = crate::win::disk::free_space, else None;
    /// Stop a service and wait for it. Returns whether it was running before.
    pub fn stop_service(name: &str) -> io::Result<bool> = crate::win::service::stop, else Ok(false);
    pub fn start_service(name: &str) -> io::Result<()> = crate::win::service::start, else Ok(());
    /// `%SystemRoot%\x` with the variables filled in.
    pub fn expand_vars(text: &str) -> String = crate::win::expand_vars, else text.to_string();
}

/// The registry of this PC. Elsewhere it is empty and refuses changes.
pub fn registry() -> impl Registry {
    #[cfg(any(windows, feature = "wincheck"))]
    return crate::win::registry::WindowsRegistry;
    #[cfg(not(any(windows, feature = "wincheck")))]
    crate::registry::MemoryRegistry::default()
}

/// A console program that shows no window.
pub fn hidden(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(std::process::Stdio::null());
    c
}

/// Run a hidden program to its end; an exit code other than 0 is an error with what the program printed.
pub fn run_hidden(program: &str, args: &[&str]) -> io::Result<()> {
    let out = hidden(program).args(args).output()?;
    if out.status.success() {
        return Ok(());
    }
    let said = [out.stderr, out.stdout].concat();
    Err(io::Error::other(format!("{program}: {} {}", out.status, String::from_utf8_lossy(&said).trim())))
}

/// Leave writing to administrators and Windows itself; everyone may read. Needs administrator rights,
/// so without them (the program can run limited) nothing changes.
pub fn admins_only(folder: &Path) -> io::Result<()> {
    if !cfg!(windows) || !is_admin() {
        return Ok(());
    }
    let folder = folder.to_string_lossy();
    // By number, because the names of the groups are translated: Administrators, SYSTEM, Users
    let rights = ["*S-1-5-32-544:(OI)(CI)F", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-545:(OI)(CI)RX"];
    let mut args = vec![folder.as_ref(), "/inheritance:r", "/grant:r"];
    args.extend(rights);
    run_hidden("icacls.exe", &args)
}

/// Files Windows will replace or delete at the next restart: an update or an installer finishing its work.
/// Lower case, without the `\??\` prefix.
pub fn pending_renames(reg: &impl Registry) -> HashSet<String> {
    use crate::registry::Value;
    let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager";
    let Some(Value::Multi(list)) = reg.value(key, "PendingFileRenameOperations") else { return HashSet::new() };
    list.iter()
        .map(|v| v.trim().trim_start_matches(['!', '*', '1', '2']))
        .map(|v| v.strip_prefix(r"\??\").unwrap_or(v).trim_end_matches('\\').to_lowercase())
        .filter(|v| v.len() > 3)
        .collect()
}

/// Windows waits for a restart to finish installing an update.
pub fn update_waits_for_restart(reg: &impl Registry) -> bool {
    reg.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired")
        || reg.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
}
