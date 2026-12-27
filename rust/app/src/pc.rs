//! What the window asks the PC for. On a system that is not Windows, and with `--demo`, a made-up PC answers instead.

use std::sync::Arc;
use std::time::Duration;

use sweep_core::drives::{self, DriveJunk, Pile, ROWS};
use sweep_core::history::{self, Entry};
use sweep_core::junk::{self, CATEGORIES, Kind, Look};
use sweep_core::pc::{Load, Memory};
use sweep_core::quarantine::{self, Moved, Restored};
use sweep_core::settings::{self, Settings};
use sweep_core::sys::Volume;
use sweep_core::{Ctx, Job, Text, boot, privacy, regclean, startup, sys};

#[derive(Clone)]
pub enum Pc {
    This(Arc<Ctx>),
    /// The flag is off for screenshots: nothing waits.
    Demo {
        slow: bool,
    },
}

/// One thing to clean: a kind of junk, or a pile on a drive (its row in [`ROWS`] and what was found).
#[derive(Clone)]
pub enum Part {
    Junk(usize),
    Drive(char, usize, Pile),
}

/// Everything the overview says besides junk.
#[derive(Clone, Copy, Debug, Default)]
pub struct Overall {
    pub registry: Option<usize>,
    pub startup: Option<usize>,
    /// Switched off and all of them.
    pub privacy: Option<(usize, usize)>,
    /// Seconds: the last start and the usual one.
    pub boot: Option<(f64, f64)>,
}

/// What a cleaning did.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub session: String,
    pub moved: Moved,
    /// Bytes of the Recycle Bin, which is emptied at once.
    pub emptied: u64,
    pub errors: Vec<String>,
}

impl Pc {
    pub fn this() -> std::io::Result<Self> {
        Ok(if cfg!(windows) { Self::This(Arc::new(Ctx::system()?)) } else { Self::Demo { slow: true } })
    }

    fn wait(&self, ms: u64) {
        if matches!(self, Self::Demo { slow: true }) {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    pub fn log(&self, message: &str) {
        match self {
            Self::This(ctx) => ctx.log(message),
            Self::Demo { .. } => eprintln!("{message}"),
        }
    }

    pub fn settings(&self) -> Settings {
        match self {
            Self::This(ctx) => settings::load(ctx),
            Self::Demo { .. } => Settings::default(),
        }
    }

    pub fn save(&self, settings: &Settings) {
        if let Self::This(ctx) = self {
            settings::save(ctx, settings);
        }
    }

    /// What was promised at the cleaning: after 30 days the space becomes free.
    pub fn purge_old(&self) {
        if let Self::This(ctx) = self {
            quarantine::purge(ctx, Some(quarantine::KEEP));
        }
    }

    pub fn junk(&self, n: usize) -> Look {
        match self {
            Self::This(ctx) => junk::look(ctx, &CATEGORIES[n], &sys::registry()),
            Self::Demo { .. } => {
                self.wait(90);
                demo_junk(CATEGORIES[n].kind)
            }
        }
    }

    pub fn volumes(&self) -> Vec<Volume> {
        match self {
            Self::This(_) => sys::volumes().into_iter().filter(|v| v.fixed).collect(),
            Self::Demo { .. } => {
                let v = |letter, label: &str, total: u64, free: u64| Volume {
                    letter,
                    label: label.into(),
                    total: total << 30,
                    free: free << 30,
                    fixed: true,
                    ntfs: true,
                };
                vec![v('C', "Windows", 931, 700), v('D', "Игры", 1863, 512)]
            }
        }
    }

    pub fn drive(&self, letter: char, job: &Job) -> DriveJunk {
        if let Self::This(_) = self {
            return drives::scan(letter, job);
        }
        self.wait(500);
        let pile = |mb: u64, items| Pile { bytes: mb << 20, items, paths: Vec::new() };
        if letter == 'C' {
            DriveJunk { tmp: pile(214, 41), logs: pile(128, 212), thumbs: pile(3, 9), ..DriveJunk::default() }
        } else {
            DriveJunk { bin: pile(612, 38), tmp: pile(2465, 17), logs: pile(364, 96), ..DriveJunk::default() }
        }
    }

    pub fn overall(&self) -> Overall {
        let Self::This(ctx) = self else {
            self.wait(300);
            return Overall { registry: Some(28), startup: Some(7), privacy: Some((3, 17)), boot: Some((29.4, 48.0)) };
        };
        let reg = sys::registry();
        let boots = boot::report();
        Overall {
            registry: Some(regclean::problems(&reg)),
            startup: Some(startup::entries(ctx, &reg, &[]).iter().filter(|e| e.enabled).count()),
            privacy: Some((
                privacy::ITEMS.iter().filter(|i| privacy::is_protected(i, &reg)).count(),
                privacy::ITEMS.len(),
            )),
            boot: boots.last().zip(boots.average()),
        }
    }

    /// Move the parts to quarantine, one after another. `progress` gets the share that is done, 0 to 1.
    pub fn clean(&self, parts: &[(Part, u64)], job: &Arc<Job>, what: &str) -> Done {
        let total = parts.iter().map(|(_, bytes)| bytes).sum::<u64>().max(1) as f64;
        let mut before = 0;
        let Self::This(ctx) = self else {
            for n in 0..60 {
                if job.cancelled() {
                    break;
                }
                job.step("", n * 1000 / 60, 1000);
                self.wait(30);
            }
            let bytes = parts.iter().map(|(_, b)| b).sum();
            let moved = Moved { bytes, items: 14_231, skipped: 0 };
            return Done { session: "demo".into(), moved, ..Done::default() };
        };
        let reg = sys::registry();
        let mut done = Done { session: quarantine::new_session(ctx), ..Done::default() };
        for (part, bytes) in parts {
            if job.cancelled() {
                break;
            }
            // Every part reports its own files; the window wants the share of everything
            let (outer, before_now, own) = (Arc::clone(job), before as f64, *bytes as f64);
            let inner = Job::linked(job, move |_, n, all| {
                let share = (before_now + own * n as f64 / all.max(1) as f64) / total;
                outer.step("", (share * 1000.0) as u64, 1000);
            });
            let (result, for_good) = match part {
                Part::Junk(n) => {
                    let c = &CATEGORIES[*n];
                    (junk::clean(ctx, c, &done.session, &reg, &inner), c.for_good)
                }
                Part::Drive(letter, row, pile) => {
                    let row = &ROWS[*row];
                    (drives::clean(ctx, *letter, row, pile, &done.session, &inner), row.kind == drives::Kind::Bin)
                }
            };
            match result {
                Ok(moved) if for_good => done.emptied += moved.bytes,
                Ok(moved) => done.moved += moved,
                Err(e) => done.errors.push(e.to_string()),
            }
            before += bytes;
        }
        let freed = done.moved.bytes + done.emptied;
        ctx.log(&format!(
            "{what} {}: {} files, {} bytes to quarantine, {} left in use, {} bytes from the Recycle Bin, errors: {:?}",
            done.session, done.moved.items, done.moved.bytes, done.moved.skipped, done.emptied, done.errors
        ));
        if freed > 0 {
            let session = done.session.clone();
            history::add(ctx, Entry { freed: Some(freed as f64), session, ..Entry::new(what) });
        }
        done
    }

    pub fn restore(&self, session: &str) -> std::io::Result<Restored> {
        let Self::This(ctx) = self else {
            self.wait(600);
            return Ok(Restored { items: 14_231, ..Restored::default() });
        };
        let back = quarantine::restore(ctx, session)?;
        history::add(ctx, Entry { n: Some(back.items as i64), what: session.into(), ..Entry::new("restored") });
        Ok(back)
    }

    pub fn free_now(&self, session: &str, demo_bytes: u64) -> std::io::Result<u64> {
        match self {
            Self::This(ctx) => quarantine::free_now(ctx, session),
            Self::Demo { .. } => {
                self.wait(300);
                Ok(demo_bytes)
            }
        }
    }

    /// The date of the last cleaning, `2026-12-03T14:05:09`.
    pub fn last_cleaning(&self) -> Option<String> {
        match self {
            Self::This(ctx) => {
                history::load(ctx).into_iter().find(|e| matches!(e.kind.as_str(), "clean" | "found")).map(|e| e.t)
            }
            Self::Demo { .. } => Some("2026-12-03T14:05:09".into()),
        }
    }

    pub fn demo_load() -> Load {
        Load { processor: 18.0, memory: Memory { total: 32 << 30, free: 21 << 30 }, disk_mb: 3.0 }
    }
}

fn demo_junk(kind: Kind) -> Look {
    let mb = |v: f64| (v * 1_048_576.0) as u64;
    let look = |size: f64, files, parts: &[(Text, f64)]| Look {
        bytes: mb(size),
        files,
        parts: parts.iter().map(|(name, size)| (*name, mb(*size))).collect(),
    };
    let same = Text::same;
    let yandex = Text::new("Яндекс Браузер", "Yandex Browser");
    match kind {
        Kind::Temp => look(
            1843.0,
            4812,
            &[
                (Text::new("Ваша папка Temp", "Your Temp folder"), 1530.0),
                (Text::new("Папка Temp Windows", "Windows Temp folder"), 313.0),
            ],
        ),
        Kind::Bin => look(612.0, 38, &[]),
        Kind::Thumbs => look(140.0, 15, &[]),
        Kind::WindowsUpdate => look(1126.0, 64, &[]),
        Kind::Dumps => look(96.0, 21, &[]),
        Kind::Logs => look(38.0, 340, &[]),
        Kind::Cache => look(1566.0, 9207, &[(same("Chrome"), 1136.0), (yandex, 318.0), (same("Edge"), 112.0)]),
        Kind::History => look(212.0, 12, &[(same("Chrome"), 180.0), (yandex, 32.0)]),
        Kind::Cookies => look(24.0, 6, &[(same("Chrome"), 17.0), (yandex, 7.0)]),
    }
}
