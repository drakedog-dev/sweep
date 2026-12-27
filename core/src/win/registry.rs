use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};
use windows_sys::Win32::Storage::FileSystem::{WRITE_DAC, WRITE_OWNER};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD,
    REG_EXPAND_SZ, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_OPTION_OPEN_LINK, REG_QWORD, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetKeySecurity, RegSetValueExW,
};

use super::security::Descriptor;
use super::{code, narrow, wide};
use crate::registry::{Registry, Value};
use crate::sys::run_hidden;

/// The 64-bit registry of this PC.
pub struct WindowsRegistry;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by us and closed only here
        unsafe { RegCloseKey(self.0) };
    }
}

fn split(key: &str) -> io::Result<(HKEY, &str)> {
    let (root, path) = key.split_once('\\').unwrap_or((key, ""));
    match root.to_ascii_uppercase().as_str() {
        "HKCU" | "HKEY_CURRENT_USER" => Ok((HKEY_CURRENT_USER, path)),
        "HKLM" | "HKEY_LOCAL_MACHINE" => Ok((HKEY_LOCAL_MACHINE, path)),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("unknown registry root in {key}"))),
    }
}

fn open(key: &str, access: u32) -> io::Result<Key> {
    let (root, path) = split(key)?;
    let (path, mut out) = (wide(path), null_mut());
    // SAFETY: the path ends with a zero, `out` lives through the call
    code(unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access | KEY_WOW64_64KEY, &mut out) })?;
    Ok(Key(out))
}

fn texts(data: &[u8]) -> Vec<u16> {
    data.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect()
}

fn decode(kind: u32, data: Vec<u8>) -> Value {
    match (kind, data.len()) {
        (REG_SZ, _) => Value::Text(narrow(&texts(&data))),
        (REG_EXPAND_SZ, _) => Value::Expand(narrow(&texts(&data))),
        (REG_MULTI_SZ, _) => {
            let units = texts(&data);
            // Empty lines inside matter (PendingFileRenameOperations pairs a file with "nothing"); the end does not
            let mut list: Vec<String> = units.split(|&c| c == 0).map(String::from_utf16_lossy).collect();
            while list.last().is_some_and(String::is_empty) {
                list.pop();
            }
            Value::Multi(list)
        }
        (REG_DWORD, 4) => Value::Number(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
        (REG_QWORD, 8) => Value::Big(u64::from_le_bytes(data.try_into().unwrap_or_default())),
        _ => Value::Bytes(kind, data),
    }
}

fn encode(value: &Value) -> (u32, Vec<u8>) {
    let bytes = |units: Vec<u16>| units.iter().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
    match value {
        Value::Text(s) => (REG_SZ, bytes(wide(s))),
        Value::Expand(s) => (REG_EXPAND_SZ, bytes(wide(s))),
        Value::Multi(list) => (REG_MULTI_SZ, bytes(list.iter().flat_map(wide).chain([0]).collect())),
        Value::Number(n) => (REG_DWORD, n.to_le_bytes().to_vec()),
        Value::Big(n) => (REG_QWORD, n.to_le_bytes().to_vec()),
        Value::Bytes(kind, data) => (*kind, data.clone()),
    }
}

impl Registry for WindowsRegistry {
    fn key_exists(&self, key: &str) -> bool {
        open(key, KEY_READ).is_ok()
    }

    fn subkeys(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(k) = open(key, KEY_READ) else { return out };
        loop {
            let mut name = [0u16; 256]; // a key name has at most 255 characters
            let mut len = name.len() as u32;
            // SAFETY: the buffer is as long as `len` says; the parts not needed are null, which the call allows
            let rc = unsafe {
                RegEnumKeyExW(
                    k.0,
                    out.len() as u32,
                    name.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if rc != ERROR_SUCCESS {
                return out;
            }
            out.push(narrow(&name[..len as usize]));
        }
    }

    fn values(&self, key: &str) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        let Ok(k) = open(key, KEY_READ) else { return out };
        let mut name = vec![0u16; 16384]; // a value name has at most 16383 characters
        let mut data = vec![0u8; 4096];
        let mut index = 0;
        loop {
            let (mut name_len, mut data_len, mut kind) = (name.len() as u32, data.len() as u32, 0);
            // SAFETY: both buffers are as long as stated
            let rc = unsafe {
                RegEnumValueW(
                    k.0,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_len,
                )
            };
            match rc {
                ERROR_SUCCESS => {
                    let value = decode(kind, data[..data_len as usize].to_vec());
                    out.push((narrow(&name[..name_len as usize]), value));
                    index += 1;
                }
                ERROR_MORE_DATA => data.resize((data_len as usize).max(data.len() * 2), 0),
                ERROR_NO_MORE_ITEMS => return out,
                _ => index += 1, // one value that cannot be read does not hide the rest
            }
            if index > 100_000 {
                return out;
            }
        }
    }

    fn value(&self, key: &str, name: &str) -> Option<Value> {
        let k = open(key, KEY_READ).ok()?;
        let name = wide(name);
        let mut data = vec![0u8; 1024];
        loop {
            let (mut len, mut kind) = (data.len() as u32, 0);
            // SAFETY: the name ends with a zero, the buffer is as long as stated
            let rc = unsafe { RegQueryValueExW(k.0, name.as_ptr(), null(), &mut kind, data.as_mut_ptr(), &mut len) };
            match rc {
                ERROR_SUCCESS => {
                    data.truncate(len as usize);
                    return Some(decode(kind, data));
                }
                ERROR_MORE_DATA => data.resize((len as usize).max(data.len() * 2), 0),
                _ => return None,
            }
        }
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        let (root, path) = split(key)?;
        let (path, name, mut out) = (wide(path), wide(name), null_mut());
        let access = KEY_SET_VALUE | KEY_WOW64_64KEY;
        // SAFETY: the texts end with zeros, `out` lives through the call, the rest is optional
        code(unsafe {
            RegCreateKeyExW(
                root,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                access,
                null(),
                &mut out,
                null_mut(),
            )
        })?;
        let k = Key(out);
        let (kind, data) = encode(value);
        // SAFETY: the data is as long as stated
        code(unsafe { RegSetValueExW(k.0, name.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) })
    }

    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        let k = open(key, KEY_SET_VALUE)?;
        let name = wide(name);
        // SAFETY: the key is open, the name ends with a zero
        code(unsafe { RegDeleteValueW(k.0, name.as_ptr()) })
    }

    fn delete_key(&self, key: &str) -> io::Result<()> {
        // Never a whole root, and never something directly under it such as HKCU\Software
        let (parent, name) = key.rsplit_once('\\').unwrap_or_default();
        if parent.split('\\').count() < 2 || name.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("refusing to delete {key}")));
        }
        let k = open(parent, KEY_ALL_ACCESS)?;
        let name = wide(name);
        // SAFETY: the parent is open, the name ends with a zero and is not empty
        code(unsafe { RegDeleteTreeW(k.0, name.as_ptr()) })
    }

    /// `reg.exe` ships with Windows, and its files are what the user can open with a double click.
    fn export(&self, key: &str, file: &Path) -> io::Result<()> {
        run_hidden("reg.exe", &["export", key, &file.to_string_lossy(), "/y"])?;
        if std::fs::metadata(file)?.len() == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "the backup is empty"));
        }
        Ok(())
    }

    fn import(&self, file: &Path) -> io::Result<()> {
        run_hidden("reg.exe", &["import", &file.to_string_lossy()])
    }

    fn unlock(&self, key: &str) -> io::Result<()> {
        super::security::allow_taking_ownership()?;
        unlock(key, 0)
    }
}

/// First the owner, because only the owner may always change the rights; then the rights; then everything inside.
fn unlock(key: &str, depth: u32) -> io::Result<()> {
    if depth > 64 {
        return Err(io::Error::other(format!("{key} goes too deep")));
    }
    let owner = Descriptor::new("O:BA")?;
    let rights = Descriptor::new("D:P(A;CI;KA;;;BA)(A;CI;KA;;;SY)")?;
    for (access, what, descriptor) in
        [(WRITE_OWNER, OWNER_SECURITY_INFORMATION, &owner), (WRITE_DAC, DACL_SECURITY_INFORMATION, &rights)]
    {
        let k = open_itself(key, access)?;
        // SAFETY: the key is open with the right to do this, the descriptor is a valid one
        code(unsafe { RegSetKeySecurity(k.0, what, descriptor.0) })?;
    }
    drop(open_itself(key, KEY_READ)?);
    for name in WindowsRegistry.subkeys(key) {
        unlock(&format!("{key}\\{name}"), depth + 1)?;
    }
    Ok(())
}

/// The key itself, even when it is a link to another one.
fn open_itself(key: &str, access: u32) -> io::Result<Key> {
    let (root, path) = split(key)?;
    let (path, mut out) = (wide(path), null_mut());
    let access = access | KEY_WOW64_64KEY;
    // SAFETY: the path ends with a zero, `out` lives through the call
    code(unsafe { RegOpenKeyExW(root, path.as_ptr(), REG_OPTION_OPEN_LINK, access, &mut out) })?;
    Ok(Key(out))
}
