//! Where Sweep works: the user's and Windows' folders, and Sweep's own data folder.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Name of the data folder. The Rust version lives next to Sweep 1.x and never touches its files.
pub const DATA_NAME: &str = "Sweep";

/// The folders Windows gives through environment variables. An empty path means "unknown", and everything
/// that would be looked for inside it is skipped.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub local_app_data: PathBuf,
    pub app_data: PathBuf,
    pub program_data: PathBuf,
    pub windows: PathBuf,
    pub temp: PathBuf,
    /// The user's own folder, `C:\Users\Name`.
    pub user: PathBuf,
    /// Where programs are installed: the 64-bit and the 32-bit folder.
    pub program_files: Vec<PathBuf>,
    /// Where the user keeps files: the desktop, Documents, Downloads, Pictures and so on. Nothing in them is a program's.
    pub personal: Vec<PathBuf>,
}

impl Env {
    pub fn from_system() -> Self {
        // TEMP often comes in the short form, `C:\Users\ANNSMI~1\...`
        let var = |name: &str| std::env::var_os(name).map(|p| crate::sys::long_path(p.into())).unwrap_or_default();
        Self {
            local_app_data: var("LOCALAPPDATA"),
            app_data: var("APPDATA"),
            program_data: var("ProgramData"),
            windows: var("WINDIR"),
            temp: var("TEMP"),
            user: var("USERPROFILE"),
            program_files: {
                let mut folders: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].map(var).into();
                folders.sort();
                folders.dedup();
                folders.retain(|f| !f.as_os_str().is_empty());
                folders
            },
            personal: crate::sys::personal_folders(),
        }
    }

    /// Folders in which every program has a folder of its own.
    pub fn program_places(&self) -> Vec<PathBuf> {
        let local_low = || self.user.join("AppData").join("LocalLow");
        let mut out = self.program_files.clone();
        out.extend([self.program_data.clone(), self.local_app_data.clone(), self.app_data.clone()]);
        out.extend([self.local_app_data.join("Programs"), local_low()]);
        out.retain(|p| p.is_absolute() || p.components().count() > 2);
        out
    }

    /// The same layout as on Windows, inside one folder. For tests.
    pub fn sandbox(root: &Path) -> Self {
        let user = root.join("Users").join("Test");
        let data = user.join("AppData");
        let personal = ["Desktop", "Documents", "Downloads", "Pictures"].map(|name| user.join(name));
        Self {
            local_app_data: data.join("Local"),
            app_data: data.join("Roaming"),
            program_data: root.join("ProgramData"),
            windows: root.join("Windows"),
            temp: data.join("Local").join("Temp"),
            user,
            program_files: vec![root.join("Program Files"), root.join("Program Files (x86)")],
            personal: personal.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Dirs {
    pub root: PathBuf,
    pub quarantine: PathBuf,
    pub reg_backup: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Ctx {
    pub env: Env,
    pub dirs: Dirs,
}

impl Ctx {
    /// The real PC, with Sweep's data in `%ProgramData%\Sweep`.
    pub fn system() -> io::Result<Self> {
        let env = Env::from_system();
        let base = if env.program_data.as_os_str().is_empty() {
            match std::env::var_os("HOME") {
                Some(home) if !cfg!(windows) => PathBuf::from(home).join(".local").join("share"),
                _ => return Err(io::Error::new(io::ErrorKind::NotFound, "ProgramData is not set")),
            }
        } else {
            env.program_data.clone()
        };
        Self::at(env, base.join(DATA_NAME))
    }

    pub fn at(env: Env, root: PathBuf) -> io::Result<Self> {
        let dirs = Dirs { quarantine: root.join("Quarantine"), reg_backup: root.join("RegBackup"), root };
        fs::create_dir_all(&dirs.root)?;
        let ctx = Self { env, dirs };
        for dir in [&ctx.dirs.quarantine, &ctx.dirs.reg_backup] {
            if !dir.exists() {
                // What lies here is later moved back into Windows folders with administrator rights,
                // so other accounts on the PC may read it but not add to it
                crate::sys::create_admins_folder(dir)?;
            }
        }
        Ok(ctx)
    }

    /// One line in `log.txt`. A log that cannot be written never stops the work.
    pub fn log(&self, message: &str) {
        let line = format!("{}  {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), message.replace('\n', " | "));
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(self.dirs.root.join("log.txt")) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}
