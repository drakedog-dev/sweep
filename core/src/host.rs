//! What Sweep changes in Windows besides files and the registry: services, scheduled tasks and built-in apps. They sit
//! behind a small interface, so everything that decides about them is tested without Windows.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{Ctx, sys};

/// How a service starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartType {
    Automatic,
    /// Automatic, a few minutes after everything else.
    Delayed,
    /// When something asks for it.
    Manual,
    Disabled,
}

impl StartType {
    /// The words Windows uses, which are also those in the backup file of Sweep 1.x.
    pub fn word(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Delayed => "AutomaticDelayedStart",
            Self::Manual => "Manual",
            Self::Disabled => "Disabled",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Automatic, Self::Delayed, Self::Manual, Self::Disabled].into_iter().find(|t| t.word() == word)
    }
}

pub trait Host {
    /// `None` when this Windows has no such service.
    fn start_type(&self, service: &str) -> Option<StartType>;
    fn set_start_type(&self, service: &str, to: StartType) -> io::Result<()>;
    fn stop_service(&self, service: &str) -> io::Result<()>;
    fn start_service(&self, service: &str) -> io::Result<()>;
    /// Windows forgets the service; its files stay.
    fn delete_service(&self, service: &str) -> io::Result<()>;

    /// Every scheduled task, by its path: `\Microsoft\Windows\DiskCleanup\SilentCleanup`.
    fn tasks(&self) -> Vec<String>;
    /// The definition of a task, as Windows keeps it.
    fn task(&self, path: &str) -> Option<String>;
    /// Create a task or replace it.
    fn save_task(&self, path: &str, xml: &str) -> io::Result<()>;
    fn enable_task(&self, path: &str, on: bool) -> io::Result<()>;
    fn delete_task(&self, path: &str) -> io::Result<()>;

    /// Names of the apps of every user of this PC.
    fn packages(&self) -> Vec<String>;
    /// Remove an app for every user, and from what new users get.
    fn remove_package(&self, name: &str) -> io::Result<()>;
}

/// The PC Sweep runs on.
pub struct ThisPc {
    tasks: PathBuf,
    temp: PathBuf,
}

impl ThisPc {
    pub fn new(ctx: &Ctx) -> Self {
        Self { tasks: ctx.env.windows.join("System32").join("Tasks"), temp: ctx.dirs.root.clone() }
    }
}

impl Host for ThisPc {
    fn start_type(&self, service: &str) -> Option<StartType> {
        sys::service_start_type(service)
    }

    fn set_start_type(&self, service: &str, to: StartType) -> io::Result<()> {
        sys::set_service_start_type(service, to)
    }

    fn stop_service(&self, service: &str) -> io::Result<()> {
        sys::stop_service(service).map(|_| ())
    }

    fn start_service(&self, service: &str) -> io::Result<()> {
        sys::start_service(service)
    }

    fn delete_service(&self, service: &str) -> io::Result<()> {
        sys::delete_service(service)
    }

    fn tasks(&self) -> Vec<String> {
        fn visit(folder: &Path, path: &str, out: &mut Vec<String>) {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = format!("{path}\\{}", entry.file_name().to_string_lossy());
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => visit(&entry.path(), &path, out),
                    Ok(kind) if kind.is_file() => out.push(path),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        visit(&self.tasks, "", &mut out);
        out.sort_by_cached_key(|t| t.to_lowercase());
        out
    }

    fn task(&self, path: &str) -> Option<String> {
        let parts = path.split('\\').filter(|p| !p.is_empty());
        let mut file = self.tasks.clone();
        for part in parts {
            if part == ".." {
                return None;
            }
            file.push(part);
        }
        fs::read(file).ok().map(|bytes| sys::decode_text(&bytes))
    }

    fn save_task(&self, path: &str, xml: &str) -> io::Result<()> {
        let file = self.temp.join(format!("task-{}.xml", std::process::id()));
        write_utf16(&file, xml)?;
        let made = sys::run_hidden("schtasks.exe", &["/Create", "/TN", path, "/XML", &file.to_string_lossy(), "/F"]);
        let _ = fs::remove_file(&file);
        made
    }

    fn enable_task(&self, path: &str, on: bool) -> io::Result<()> {
        sys::run_hidden("schtasks.exe", &["/Change", "/TN", path, if on { "/ENABLE" } else { "/DISABLE" }])
    }

    fn delete_task(&self, path: &str) -> io::Result<()> {
        sys::run_hidden("schtasks.exe", &["/Delete", "/TN", path, "/F"])
    }

    fn packages(&self) -> Vec<String> {
        sys::everyones_packages()
    }

    fn remove_package(&self, name: &str) -> io::Result<()> {
        // It goes into a script, so nothing but the name of a package may get there
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a package name: {name}")));
        }
        let script = format!(
            "Get-AppxPackage -Name '{name}' -AllUsers | Remove-AppxPackage -AllUsers; \
             Get-AppxProvisionedPackage -Online | ? DisplayName -eq '{name}' | \
             Remove-AppxProvisionedPackage -Online | Out-Null"
        );
        sys::powershell(&script, Duration::from_secs(300)).map(|_| ())
    }
}

/// The way Windows writes task definitions, and the only one `schtasks.exe` surely understands.
pub fn write_utf16(path: &Path, text: &str) -> io::Result<()> {
    let bytes: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(path, bytes)
}

/// Text inside XML.
pub(crate) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn unescaped(text: &str) -> String {
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    text.replace("&amp;", "&")
}

/// The text of the first `<tag>` in a document.
pub(crate) fn between<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{tag}>"))?;
    rest.split_once(&format!("</{tag}>")).map(|(text, _)| text.trim())
}

/// Someone switched the task off in the Task Scheduler.
pub(crate) fn is_switched_off(xml: &str) -> bool {
    xml.split_once("<Settings>").is_some_and(|(_, settings)| between(settings, "Enabled") == Some("false"))
}

/// A task that starts Sweep by itself.
pub struct OwnTask<'a> {
    pub program: &'a str,
    pub arguments: &'a str,
    /// `PC\Name`: it runs only while this user is signed in.
    pub user: &'a str,
    /// With administrator rights, if the user has them.
    pub admin: bool,
    /// `<CalendarTrigger>` and the like; empty for a task that is only started by hand.
    pub triggers: &'a str,
    /// It is ended after this many minutes; 0 is never.
    pub minutes: u32,
}

impl OwnTask<'_> {
    pub fn xml(&self) -> String {
        let level = if self.admin { "HighestAvailable" } else { "LeastPrivilege" };
        let limit = match self.minutes {
            0 => "PT0S".to_string(),
            m if m % 60 == 0 => format!("PT{}H", m / 60),
            m => format!("PT{m}M"),
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>{}</Triggers>
  <Principals><Principal id="User"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>
  <Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><ExecutionTimeLimit>{limit}</ExecutionTimeLimit></Settings>
  <Actions Context="User"><Exec><Command>{}</Command><Arguments>{}</Arguments></Exec></Actions>
</Task>"#,
            self.triggers,
            escaped(self.user),
            escaped(self.program),
            escaped(self.arguments)
        )
    }
}

/// The task starts this program and has time to wait until a game is over. Tasks of Sweep 2.3 had ten minutes or thirty.
pub fn is_up_to_date(xml: &str, program: &str) -> bool {
    let short = ["PT10M", "PT30M"].iter().any(|t| xml.contains(&format!("<ExecutionTimeLimit>{t}<")));
    xml.contains(&escaped(program)) && !short
}

/// Start a program with the rights of the signed-in user. Sweep is an administrator, and so would be everything it starts:
/// Steam, and after it every game until the next restart.
pub fn start_for_user(program: &str, arguments: &str) -> io::Result<()> {
    let user = sys::signed_in_user().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nobody is signed in"))?;
    let task = format!(r"\Sweep\start-{}-{}", std::process::id(), chrono::Local::now().format("%H%M%S%3f"));
    let own = OwnTask { program, arguments, user: &user, admin: false, triggers: "", minutes: 0 };
    let file = std::env::temp_dir().join(format!("{}.xml", task.trim_start_matches(r"\Sweep\")));
    sys::let_others_in_front();
    let result = (|| {
        write_utf16(&file, &own.xml())?;
        sys::run_hidden("schtasks.exe", &["/Create", "/TN", &task, "/XML", &file.to_string_lossy(), "/F"])?;
        sys::run_hidden("schtasks.exe", &["/Run", "/TN", &task])?;
        // The program goes on without its task, but the task has to start it first
        std::thread::sleep(std::time::Duration::from_secs(2));
        Ok(())
    })();
    let _ = sys::run_hidden("schtasks.exe", &["/Delete", "/TN", &task, "/F"]);
    let _ = std::fs::remove_file(&file);
    result
}

/// The account this program runs under, `PC\Name`.
pub fn current_user() -> String {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    match (var("USERDOMAIN"), var("USERNAME")) {
        (domain, name) if !domain.is_empty() && !name.is_empty() => format!("{domain}\\{name}"),
        (_, name) => name,
    }
}

/// Windows made of memory, for tests.
#[cfg(test)]
pub(crate) mod fake {
    use std::collections::BTreeMap;
    use std::io::{Error, ErrorKind, Result};
    use std::sync::Mutex;

    use super::{Host, StartType};

    #[derive(Default)]
    pub struct FakeHost {
        pub services: Mutex<BTreeMap<String, StartType>>,
        pub tasks: Mutex<BTreeMap<String, String>>,
        pub packages: Mutex<Vec<String>>,
        /// What was asked, in order: `stop DiagTrack`.
        pub said: Mutex<Vec<String>>,
        /// Services and apps Windows does not let anyone change.
        pub protected: Vec<String>,
    }

    impl FakeHost {
        pub fn with_service(self, name: &str, start: StartType) -> Self {
            self.services.lock().unwrap().insert(name.into(), start);
            self
        }

        pub fn with_task(self, path: &str, xml: &str) -> Self {
            self.tasks.lock().unwrap().insert(path.into(), xml.into());
            self
        }

        pub fn with_packages(self, names: &[&str]) -> Self {
            self.packages.lock().unwrap().extend(names.iter().map(|n| n.to_string()));
            self
        }

        pub fn said(&self) -> Vec<String> {
            std::mem::take(&mut self.said.lock().unwrap())
        }

        fn say(&self, what: String) -> Result<()> {
            self.said.lock().unwrap().push(what);
            Ok(())
        }
    }

    impl Host for FakeHost {
        fn start_type(&self, service: &str) -> Option<StartType> {
            self.services.lock().unwrap().get(service).copied()
        }

        fn set_start_type(&self, service: &str, to: StartType) -> Result<()> {
            if self.protected.iter().any(|p| p == service) {
                return Err(ErrorKind::PermissionDenied.into());
            }
            match self.services.lock().unwrap().get_mut(service) {
                Some(start) => *start = to,
                None => return Err(ErrorKind::NotFound.into()),
            }
            self.say(format!("set {service} {}", to.word()))
        }

        fn stop_service(&self, service: &str) -> Result<()> {
            self.say(format!("stop {service}"))
        }

        fn start_service(&self, service: &str) -> Result<()> {
            self.say(format!("start {service}"))
        }

        fn delete_service(&self, service: &str) -> Result<()> {
            let gone = self.services.lock().unwrap().remove(service);
            gone.map(|_| ()).ok_or_else(|| Error::from(ErrorKind::NotFound))
        }

        fn tasks(&self) -> Vec<String> {
            self.tasks.lock().unwrap().keys().cloned().collect()
        }

        fn task(&self, path: &str) -> Option<String> {
            self.tasks.lock().unwrap().get(path).cloned()
        }

        fn save_task(&self, path: &str, xml: &str) -> Result<()> {
            self.tasks.lock().unwrap().insert(path.into(), xml.into());
            Ok(())
        }

        fn enable_task(&self, path: &str, on: bool) -> Result<()> {
            self.say(format!("{} {path}", if on { "enable" } else { "disable" }))
        }

        fn delete_task(&self, path: &str) -> Result<()> {
            let gone = self.tasks.lock().unwrap().remove(path);
            gone.map(|_| ()).ok_or_else(|| Error::from(ErrorKind::NotFound))
        }

        fn packages(&self) -> Vec<String> {
            self.packages.lock().unwrap().clone()
        }

        fn remove_package(&self, name: &str) -> Result<()> {
            self.packages.lock().unwrap().retain(|p| p != name || self.protected.contains(p));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;

    #[test]
    fn tasks_are_read_from_their_folder() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let folder = ctx.env.windows.join("System32").join("Tasks");
        fs::create_dir_all(folder.join("Папка")).unwrap();
        write_utf16(&folder.join("Папка").join("Обновление"), "<Task><URI>x</URI></Task>").unwrap();
        fs::write(folder.join("One"), "<Task/>").unwrap();
        let pc = ThisPc::new(&ctx);
        assert_eq!(pc.tasks(), [r"\One", r"\Папка\Обновление"]);
        assert_eq!(between(&pc.task(r"\Папка\Обновление").unwrap(), "URI"), Some("x"));
        assert!(pc.task(r"\no such task").is_none() && pc.task(r"\..\..\x").is_none());
    }

    #[test]
    fn names_with_special_characters() {
        let xml = OwnTask {
            program: r"C:\a <b>\sweep.exe",
            arguments: r#"--x "C:\a b""#,
            user: r"PC\Tom & Co",
            admin: false,
            triggers: "",
            minutes: 60,
        }
        .xml();
        assert!(xml.contains(r"PC\Tom &amp; Co") && xml.contains(r"C:\a &lt;b&gt;\sweep.exe"));
        assert!(
            xml.contains("&quot;C:\\a b&quot;")
                && xml.contains("LeastPrivilege")
                && xml.contains("<ExecutionTimeLimit>PT1H<")
        );
    }

    #[test]
    fn start_types_by_name() {
        for t in [StartType::Automatic, StartType::Delayed, StartType::Manual, StartType::Disabled] {
            assert_eq!(StartType::from_word(t.word()), Some(t));
        }
        assert_eq!(StartType::from_word("Auto"), None);
    }
}
