//! Path patterns with `*`, the only wildcard Sweep's lists use.
//!
//! The base folder comes from Windows and is taken literally (a user name may contain brackets); only the part
//! written in Sweep's own lists is matched, without regard to case.

use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Pattern {
    pub base: PathBuf,
    /// Relative to `base`, separated with `\`.
    pub rest: String,
}

impl Pattern {
    pub fn new(base: &Path, rest: impl Into<String>) -> Self {
        Self { base: base.to_path_buf(), rest: rest.into() }
    }

    /// Only patterns inside a real folder at least two levels deep: never a drive root, never a relative path,
    /// never the leftovers of an environment variable that was not set.
    pub fn is_safe(&self) -> bool {
        if !self.base.is_absolute() || self.base.components().any(|c| matches!(c, Component::ParentDir)) {
            return false;
        }
        let fixed = self.rest.split('\\').take_while(|p| !p.contains('*')).count();
        let depth = self.base.components().filter(|c| matches!(c, Component::Normal(_))).count();
        !self.rest.split('\\').any(|p| p == "..") && depth >= 1 && depth + fixed >= 2
    }

    /// Everything on the disk that fits. Names starting with a dot are left alone, as in Sweep 1.x.
    pub fn expand(&self) -> Vec<PathBuf> {
        let mut found = vec![self.base.clone()];
        for part in self.rest.split('\\').filter(|p| !p.is_empty()) {
            let mut next = Vec::new();
            for dir in &found {
                if part.contains('*') {
                    let Ok(entries) = fs::read_dir(dir) else { continue };
                    next.extend(
                        entries
                            .flatten()
                            .filter(|e| {
                                let name = e.file_name();
                                let name = name.to_string_lossy();
                                !name.starts_with('.') && matches(part, &name)
                            })
                            .map(|e| e.path()),
                    );
                } else {
                    let p = dir.join(part);
                    if fs::symlink_metadata(&p).is_ok() {
                        next.push(p);
                    }
                }
            }
            found = next;
        }
        found.sort();
        found
    }
}

/// `thumbcache_*.db` against `Thumbcache_96.db`.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_lowercase(), name.to_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let mut tail: Vec<&str> = parts.collect();
    let Some(last) = tail.pop() else { return rest.is_empty() };
    for part in tail {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(matches("*", "anything"));
        assert!(matches("thumbcache_*.db", "Thumbcache_96.DB"));
        assert!(!matches("thumbcache_*.db", "iconcache_96.db"));
        assert!(matches("Cookies*", "cookies-journal"));
        assert!(matches("a*b*c", "aXbYc") && !matches("a*b*c", "acb"));
        assert!(matches("*.log", ".log") && !matches("*.log", "log"));
        assert!(!matches("ab*ab", "ab"), "the start and the end may not overlap");
        assert!(matches("Кэш*", "КЭШ браузера"));
    }

    #[test]
    fn unsafe_places_are_refused() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let at = |p: &str| PathBuf::from(format!("{root}{p}"));
        assert!(Pattern::new(&at("Windows"), r"Temp\*").is_safe());
        assert!(!Pattern::new(&at("Windows"), "*").is_safe(), "one level is not enough");
        assert!(!Pattern::new(&at(""), r"Temp\*").is_safe(), "a drive root");
        assert!(!Pattern::new(Path::new(""), r"Google\Chrome\User Data\*\Cache\*").is_safe(), "LOCALAPPDATA not set");
        assert!(!Pattern::new(Path::new("Temp"), r"a\*").is_safe(), "a relative path");
        assert!(!Pattern::new(&at("Windows"), r"Temp\..\*").is_safe());
    }

    #[test]
    fn finds_files_and_takes_brackets_literally() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().join("User [1]");
        for p in ["Data/Default/Cache/a", "Data/Profile 1/Cache/b", "Data/Default/Cache/.hidden", "Data/Local State"] {
            let p = base.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let got = Pattern::new(&base, r"Data\*\Cache\*").expand();
        assert_eq!(got, [base.join("Data/Default/Cache/a"), base.join("Data/Profile 1/Cache/b")]);
        assert!(Pattern::new(&base, r"Nothing\*").expand().is_empty());
    }
}
