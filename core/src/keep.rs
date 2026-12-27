//! What the user never wants touched: files and folders from the settings. They are not counted, not offered and not moved,
//! whatever any rule says.

use std::path::Path;

use crate::uninstall::names::is_inside;
use crate::{Ctx, settings};

#[derive(Clone, Debug, Default)]
pub struct Keep(Vec<String>);

impl Keep {
    pub fn load(ctx: &Ctx) -> Self {
        Self::of(&settings::load(ctx).keep)
    }

    pub fn of(list: &[String]) -> Self {
        Self(list.iter().filter(|p| !p.trim().is_empty()).cloned().collect())
    }

    /// It is on the list, or lies in a folder that is.
    pub fn covers(&self, path: &Path) -> bool {
        let path = path.to_string_lossy();
        self.0.iter().any(|kept| is_inside(&path, kept))
    }

    /// It must stay as a whole: it is on the list, lies in something on the list, or something on the list lies in it.
    pub fn has(&self, path: &Path) -> bool {
        let text = path.to_string_lossy();
        self.covers(path) || self.0.iter().any(|kept| is_inside(kept, &text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_keeps_what_is_in_it_and_what_it_is_in() {
        let keep = Keep::of(&[r"D:\Music\Session".into(), String::new()]);
        for yes in [r"D:\Music\Session", r"d:\music\SESSION\old.tmp", r"D:\Music"] {
            assert!(keep.has(Path::new(yes)), "{yes}");
        }
        assert!(!keep.covers(Path::new(r"D:\Music")), "the rest of the folder around it may be looked at");
        for no in [r"D:\Music\Session 2\old.tmp", r"D:\Other", r"C:\Music\Session"] {
            assert!(!keep.has(Path::new(no)), "{no}");
        }
        // A whole drive, the way the dialog of Windows gives it
        let drive = Keep::of(&[r"D:\".into()]);
        assert!(drive.covers(Path::new(r"D:\")) && drive.covers(Path::new(r"D:\Music\old.tmp")));
        assert!(!drive.has(Path::new(r"C:\Music\old.tmp")));
    }
}
