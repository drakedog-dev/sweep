//! Rights of folders and registry keys.

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, LUID, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSECURITY_DESCRIPTOR, SE_PRIVILEGE_ENABLED,
    SE_TAKE_OWNERSHIP_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{Handle, ok, wide};

/// Owner and rights, made from their text form (SDDL).
pub struct Descriptor(pub PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub fn new(text: &str) -> io::Result<Self> {
        let text = wide(text);
        let mut out = null_mut();
        // SAFETY: the text ends with a zero; Windows allocates the descriptor
        ok(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut out, null_mut())
        })?;
        Ok(Self(out))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the call above and freed only here
        unsafe { LocalFree(self.0) };
    }
}

/// Administrators have the right to take ownership of anything, but it is switched off until asked for.
pub fn allow_taking_ownership() -> io::Result<()> {
    let mut token = null_mut();
    // SAFETY: the pseudo handle of this process needs no closing; `token` lives through the call
    ok(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) })?;
    let token = Handle::new(token)?;
    let mut id = LUID::default();
    // SAFETY: the name is a constant that ends with a zero
    ok(unsafe { LookupPrivilegeValueW(null(), SE_TAKE_OWNERSHIP_NAME, &mut id) })?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }],
    };
    // SAFETY: the token is open, the structure lives through the call; the old state is not asked for
    ok(unsafe { AdjustTokenPrivileges(token.0, 0, &wanted, 0, null_mut(), null_mut()) })?;
    // The call says "done" even when this account does not have the right
    // SAFETY: takes nothing
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}
