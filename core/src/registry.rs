//! The registry behind a small interface, so everything that decides what to clean is tested without Windows.
//!
//! Keys are written the way people write them: `HKCU\Software\...` or `HKLM\SOFTWARE\...`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Text(String),
    /// Text with `%VARIABLES%` that whoever reads it fills in.
    Expand(String),
    Multi(Vec<String>),
    Number(u32),
    Big(u64),
    /// Anything else, with its registry type.
    Bytes(u32, Vec<u8>),
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(s) | Value::Expand(s) => Some(s),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<u64> {
        match self {
            Value::Number(n) => Some(u64::from(*n)),
            Value::Big(n) => Some(*n),
            _ => None,
        }
    }
}

pub trait Registry {
    fn key_exists(&self, key: &str) -> bool;
    fn subkeys(&self, key: &str) -> Vec<String>;
    /// Name and content of every value; the default value has an empty name.
    fn values(&self, key: &str) -> Vec<(String, Value)>;
    fn value(&self, key: &str, name: &str) -> Option<Value>;
    /// Creates the key when needed.
    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()>;
    fn delete_value(&self, key: &str, name: &str) -> io::Result<()>;
    /// The key with everything in it.
    fn delete_key(&self, key: &str) -> io::Result<()>;
    /// Save the key with everything in it to a `.reg` file.
    fn export(&self, key: &str, file: &Path) -> io::Result<()>;
    fn import(&self, file: &Path) -> io::Result<()>;
    /// Administrators become the owners of a key and of everything in it, and may do anything with it.
    fn unlock(&self, key: &str) -> io::Result<()>;
}

/// A registry in memory, for tests and for systems that have none. Names keep their case and are found in any.
#[derive(Default)]
pub struct MemoryRegistry {
    keys: Mutex<Keys>,
    locked: Mutex<BTreeSet<String>>,
}

/// Lower-case path to the path as written and the values by lower-case name.
type Keys = BTreeMap<String, (String, BTreeMap<String, (String, Value)>)>;

impl MemoryRegistry {
    fn keys(&self) -> std::sync::MutexGuard<'_, Keys> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.locked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// From now on the key cannot be saved or deleted, the way some installers protect theirs.
    pub fn lock(&self, key: &str) {
        self.locked().insert(key.to_lowercase());
    }

    fn allowed(&self, key: &str) -> io::Result<()> {
        if self.locked().contains(&key.to_lowercase()) { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(()) }
    }
}

fn not_found(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, what.to_string())
}

impl Registry for MemoryRegistry {
    fn key_exists(&self, key: &str) -> bool {
        self.keys().contains_key(&key.to_lowercase())
    }

    fn subkeys(&self, key: &str) -> Vec<String> {
        let depth = key.split('\\').count();
        let start = key.to_lowercase() + "\\";
        let mut out: Vec<String> = Vec::new();
        for (path, (written, _)) in self.keys().iter() {
            if path.starts_with(&start)
                && let Some(name) = written.split('\\').nth(depth)
                && !out.iter().any(|x| x.eq_ignore_ascii_case(name))
            {
                out.push(name.to_string());
            }
        }
        out
    }

    fn values(&self, key: &str) -> Vec<(String, Value)> {
        self.keys().get(&key.to_lowercase()).map(|(_, v)| v.values().cloned().collect()).unwrap_or_default()
    }

    fn value(&self, key: &str, name: &str) -> Option<Value> {
        self.keys().get(&key.to_lowercase())?.1.get(&name.to_lowercase()).map(|(_, v)| v.clone())
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        let mut keys = self.keys();
        // the keys above it come into being too
        let parts: Vec<&str> = key.split('\\').collect();
        for n in 2..=parts.len() {
            let path = parts[..n].join("\\");
            keys.entry(path.to_lowercase()).or_insert((path, BTreeMap::new()));
        }
        if let Some((_, values)) = keys.get_mut(&key.to_lowercase()) {
            values.insert(name.to_lowercase(), (name.to_string(), value.clone()));
        }
        Ok(())
    }

    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        let mut keys = self.keys();
        let values = keys.get_mut(&key.to_lowercase()).ok_or_else(|| not_found(key))?;
        values.1.remove(&name.to_lowercase()).map(|_| ()).ok_or_else(|| not_found(name))
    }

    fn delete_key(&self, key: &str) -> io::Result<()> {
        self.allowed(key)?;
        let (key, start) = (key.to_lowercase(), key.to_lowercase() + "\\");
        let mut keys = self.keys();
        if !keys.contains_key(&key) {
            return Err(not_found(&key));
        }
        keys.retain(|k, _| *k != key && !k.starts_with(&start));
        Ok(())
    }

    fn export(&self, key: &str, file: &Path) -> io::Result<()> {
        self.allowed(key)?;
        if !self.key_exists(key) {
            return Err(not_found(key));
        }
        std::fs::write(file, format!("{key}\n"))
    }

    fn import(&self, file: &Path) -> io::Result<()> {
        std::fs::read_to_string(file).map(|_| ())
    }

    fn unlock(&self, key: &str) -> io::Result<()> {
        self.locked().remove(&key.to_lowercase());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_registry_behaves_like_the_real_one() {
        let r = MemoryRegistry::default();
        r.set(r"HKCU\Software\App\Sub", "Name", &Value::Text("x".into())).unwrap();
        assert!(r.key_exists(r"hkcu\software\APP"));
        assert_eq!(r.subkeys(r"HKCU\Software"), ["App"]);
        assert_eq!(r.subkeys(r"HKCU\Software\App"), ["Sub"]);
        assert_eq!(r.value(r"HKCU\Software\App\Sub", "NAME").unwrap().text(), Some("x"));
        assert!(r.delete_value(r"HKCU\Software\App\Sub", "other").is_err());
        r.delete_key(r"HKCU\Software\App").unwrap();
        assert!(!r.key_exists(r"HKCU\Software\App\Sub") && r.key_exists(r"HKCU\Software"));
    }
}
