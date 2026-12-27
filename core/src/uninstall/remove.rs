//! Taking leftovers away so that every one of them can come back.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;

use super::leftovers::{self, Kind, Leftover, with_name};
use super::names;
use crate::host::{Host, write_utf16};
use crate::quarantine;
use crate::registry::Registry;
use crate::{Ctx, Job, fsx, sys};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Removed {
    pub items: usize,
    /// Moved to quarantine.
    pub bytes: u64,
    /// Open in a program that cannot be closed: a copy is in quarantine, the original goes at the next restart.
    pub after_restart: usize,
    /// Left where they are.
    pub failed: Vec<String>,
}

/// Remove `items` in one `session`. `label` is the name of the program. An item whose copy cannot be made stays.
pub fn remove(
    ctx: &Ctx,
    reg: &impl Registry,
    host: &impl Host,
    items: &[Leftover],
    label: &str,
    session: &str,
    job: &Job,
) -> Removed {
    let mut out = Removed::default();
    let bucket: String = label.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).take(40).collect();
    let bucket = format!("uninstall_{bucket}");
    // First what could start the program again, its files last
    let turn = |l: &&Leftover| match l.kind {
        Kind::Service => 0,
        Kind::Task => 1,
        Kind::Startup => 2,
        Kind::Key => 3,
        Kind::Shortcut => 4,
        Kind::Folder => 5,
    };
    let mut ordered: Vec<&Leftover> = items.iter().collect();
    ordered.sort_by_key(turn);
    for (n, item) in ordered.into_iter().enumerate() {
        if job.cancelled() {
            break;
        }
        job.step(&item.path, n as u64, items.len() as u64);
        let work = Work { ctx, reg, host, session, bucket: &bucket, number: n + 1 };
        match work.take(item) {
            Ok(Taken::Now(bytes)) => {
                out.items += 1;
                out.bytes += bytes;
            }
            Ok(Taken::AfterRestart(bytes)) => {
                out.items += 1;
                out.bytes += bytes;
                out.after_restart += 1;
            }
            Err(e) => {
                ctx.log(&format!("leftover {:?} {}: {e}", item.kind, item.path));
                out.failed.push(item.path.clone());
            }
        }
    }
    job.step("", items.len() as u64, items.len() as u64);
    out
}

enum Taken {
    Now(u64),
    AfterRestart(u64),
}

struct Work<'a, R, H> {
    ctx: &'a Ctx,
    reg: &'a R,
    host: &'a H,
    session: &'a str,
    bucket: &'a str,
    number: usize,
}

impl<R: Registry, H: Host> Work<'_, R, H> {
    fn take(&self, item: &Leftover) -> io::Result<Taken> {
        let path = item.path.as_str();
        match item.kind {
            // Looked at when the list was made; much may have happened since
            Kind::Folder if !leftovers::may_go(&self.ctx.env, Path::new(path)) => {
                Err(io::Error::other("holds somebody's work, left alone"))
            }
            Kind::Folder | Kind::Shortcut => self.files(Path::new(path)),
            Kind::Key => self.key(path).map(|()| Taken::Now(0)),
            Kind::Startup => {
                let (key, name) = path.rsplit_once('\\').ok_or(io::ErrorKind::InvalidInput)?;
                self.save_key(key)?;
                self.reg.delete_value(key, name).map(|()| Taken::Now(0))
            }
            Kind::Task => {
                let xml = self.host.task(path).ok_or(io::ErrorKind::NotFound)?;
                write_utf16(&self.backup("task", "xml"), &with_name(&xml, path))?;
                self.host.delete_task(path).map(|()| Taken::Now(0))
            }
            Kind::Service => {
                let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{path}");
                self.save_key(&key)?;
                if self.host.start_type(path).is_none() {
                    // Windows does not know it until the next restart, for example after it came back from a backup
                    return self.reg.delete_key(&key).map(|()| Taken::Now(0));
                }
                if let Err(e) = self.host.stop_service(path) {
                    self.ctx.log(&format!("service {path} goes at the next restart: {e}"));
                }
                self.host.delete_service(path).map(|()| Taken::Now(0))
            }
        }
    }

    fn backup(&self, what: &str, extension: &str) -> std::path::PathBuf {
        // Several programs may be cleaned in one session, so the first free number is taken
        let name = |n: usize| self.ctx.dirs.reg_backup.join(format!("{}_{what}_{n:03}.{extension}", self.session));
        (self.number..).map(name).find(|f| !f.exists()).unwrap_or_else(|| name(self.number))
    }

    fn save_key(&self, key: &str) -> io::Result<()> {
        let file = self.backup("uninstall", "reg");
        self.reg.export(key, &file).inspect_err(|_| {
            let _ = fsx::remove(&file);
        })
    }

    fn key(&self, key: &str) -> io::Result<()> {
        let first = self.save_key(key).and_then(|()| self.reg.delete_key(key));
        if first.is_ok() || !may_be_unlocked(key) {
            return first;
        }
        // Some installers lock their keys so that only they may change them, or even look inside. Administrators take
        // such a key over, and only now the copy of it is complete
        self.reg.unlock(key)?;
        self.save_key(key)?;
        self.reg.delete_key(key)?;
        self.ctx.log(&format!("registry: {key} was locked by its program, now removed"));
        Ok(())
    }

    fn files(&self, path: &Path) -> io::Result<Taken> {
        let bytes = fsx::size(path);
        let done = quarantine::stash(self.ctx, self.session, self.bucket, &[path.to_path_buf()], &Job::silent())?;
        if done.items == 1 {
            self.tidy_parent(path);
            return Ok(Taken::Now(bytes));
        }
        fs::symlink_metadata(path)?;
        quarantine::stash_copy(self.ctx, self.session, self.bucket, path)?;
        sys::delete_after_restart(path)?;
        Ok(Taken::AfterRestart(bytes))
    }

    /// The publisher's folder, when nothing is left in it.
    fn tidy_parent(&self, path: &Path) {
        let Some(parent) = path.parent() else { return };
        if names::may_be_own_folder(&self.ctx.env, &parent.to_string_lossy()) {
            let _ = fs::remove_dir(parent); // only ever succeeds on an empty folder
        }
    }
}

/// Only a key deep enough to be a program's own, and never one of Windows.
fn may_be_unlocked(key: &str) -> bool {
    let key = key.to_lowercase();
    let Some((root, path)) = key.split_once('\\') else { return false };
    let containers = ["software", "software\\wow6432node"];
    let shared = ["microsoft", "classes", "policies", "wow6432node"];
    let own = containers.iter().any(|c| {
        let name = path.strip_prefix(c).and_then(|rest| rest.strip_prefix('\\'));
        name.is_some_and(|name| {
            !name.is_empty() && !shared.iter().any(|s| name == *s || name.starts_with(&format!("{s}\\")))
        })
    });
    let entry = path.contains(r"\microsoft\windows\currentversion\uninstall\");
    matches!(root, "hkcu" | "hklm") && (own || entry)
}

#[cfg(test)]
mod tests {
    use super::super::leftovers::tests::*;
    use super::*;
    use crate::host::StartType;
    use crate::host::fake::FakeHost;
    use crate::regclean;

    #[test]
    fn away_and_back() {
        let mut pc = Pc::new();
        let home = pc.folder("Program Files/Maker/Foo Player");
        let foo = pc.installed("Foo Player", "Maker", &home);
        pc.folder("Users/Test/AppData/Local/Foo Player");
        pc.reg.set(r"HKCU\Software\Foo Player", "a", &value("b")).unwrap();
        let run = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        pc.reg.set(run, "Foo Player", &value("x")).unwrap();
        pc.reg.set(run, "Other", &value("x")).unwrap();
        pc.service("FooSvc", 0x10, &format!("{home}/svc.exe"));
        let xml = format!("<Task><Command>{home}/a.exe</Command></Task>");
        pc.host = FakeHost::default().with_service("FooSvc", StartType::Manual).with_task(r"\Foo", &xml);

        let found = leftovers::of(&pc.ctx, &pc.reg, &pc.traces(), &foo, &[]);
        assert_eq!(found.len(), 7, "{found:?}");
        let s = quarantine::new_session(&pc.ctx);
        let done = remove(&pc.ctx, &pc.reg, &pc.host, &found, "Foo Player 1.0", &s, &Job::silent());
        assert_eq!((done.items, done.bytes, done.after_restart, done.failed.len()), (7, 10, 0, 0), "{done:?}");
        assert!(!Path::new(&home).exists());
        assert!(!pc.temp.path().join("Program Files").join("Maker").exists(), "the empty folder of the publisher too");
        assert!(pc.reg.value(run, "Other").is_some() && pc.reg.value(run, "Foo Player").is_none());
        assert!(pc.host.tasks().is_empty() && pc.host.start_type("FooSvc").is_none());
        let left = leftovers::of(&pc.ctx, &pc.reg, &pc.traces(), &foo, &[]);
        assert!(left.iter().all(|l| l.kind == Kind::Service), "only Windows clears that key: {left:?}");

        assert_eq!(quarantine::restore(&pc.ctx, &s).unwrap().items, 2);
        assert!(Path::new(&home).join("file").exists());
        assert_eq!(regclean::backups(&pc.ctx)[0].files, 5);
    }

    #[test]
    fn locked_keys() {
        let pc = Pc::new();
        let key = r"HKLM\SOFTWARE\Stubborn";
        pc.reg.set(key, "a", &value("b")).unwrap();
        pc.reg.lock(key);
        let program = pc.installed("Stubborn", "", "");
        pc.reg.delete_key(&program.key).unwrap();
        let found = leftovers::of(&pc.ctx, &pc.reg, &pc.traces(), &program, &[]);
        let s = quarantine::new_session(&pc.ctx);
        let done = remove(&pc.ctx, &pc.reg, &pc.host, &found, "Stubborn", &s, &Job::silent());
        assert_eq!((done.items, done.failed.len()), (1, 0));
        assert!(!pc.reg.key_exists(key));
        for no in [
            r"HKLM\SOFTWARE",
            r"HKLM\SOFTWARE\Microsoft",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SOFTWARE\WOW6432Node",
            r"HKLM\SOFTWARE\WOW6432Node\Classes\x",
            r"HKLM\SYSTEM\CurrentControlSet\Services\x",
            r"HKCU\Software\Classes",
            "HKLM",
        ] {
            assert!(!may_be_unlocked(no), "{no}");
        }
        assert!(may_be_unlocked(r"HKCU\Software\Foo\Bar") && may_be_unlocked(r"HKLM\SOFTWARE\WOW6432Node\Foo"));
        assert!(may_be_unlocked(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Foo"));
    }

    #[test]
    fn without_a_copy_nothing_is_removed() {
        let pc = Pc::new();
        let key = r"HKCU\Software\Careful";
        pc.reg.set(key, "a", &value("b")).unwrap();
        let program = pc.installed("Careful", "", "");
        let found = leftovers::of(&pc.ctx, &pc.reg, &pc.traces(), &program, &[]);
        fs::remove_dir(&pc.ctx.dirs.reg_backup).unwrap();
        let s = quarantine::new_session(&pc.ctx);
        let done = remove(&pc.ctx, &pc.reg, &pc.host, &found, "", &s, &Job::silent());
        assert_eq!((done.items, done.failed.len()), (0, 2));
        assert!(pc.reg.key_exists(key) && pc.reg.key_exists(&program.key));
    }
}
