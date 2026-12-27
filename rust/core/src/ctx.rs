//! Where Sweep works: the user's and Windows' folders, and Sweep's own data folder.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Name of the data folder. The Rust version lives next to Sweep 1.x and never touches its files.
pub const DATA_NAME: &str = "Sweep Beta";

/// The folders Windows gives through environment variables. An empty path means "unknown", and everything
/// that would be looked for inside it is skipped.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub local_app_data: PathBuf,
    pub app_data: PathBuf,
    pub program_data: PathBuf,
    pub windows: PathBuf,
    pub temp: PathBuf,
}

impl Env {
    pub fn from_system() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
        Self {
            local_app_data: var("LOCALAPPDATA"),
            app_data: var("APPDATA"),
            program_data: var("ProgramData"),
            windows: var("WINDIR"),
            temp: var("TEMP"),
        }
    }

    /// The same layout as on Windows, inside one folder. For tests.
    pub fn sandbox(root: &Path) -> Self {
        let user = root.join("Users").join("Test").join("AppData");
        Self {
            local_app_data: user.join("Local"),
            app_data: user.join("Roaming"),
            program_data: root.join("ProgramData"),
            windows: root.join("Windows"),
            temp: user.join("Local").join("Temp"),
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
    /// The real PC, with Sweep's data in `%ProgramData%\Sweep Beta`.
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
                fs::create_dir_all(dir)?;
                // What lies here is later moved back into Windows folders with administrator rights,
                // so other accounts on the PC may read it but not add to it
                if let Err(e) = crate::sys::admins_only(dir) {
                    ctx.log(&format!("{}: rights not narrowed: {e}", dir.display()));
                }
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
