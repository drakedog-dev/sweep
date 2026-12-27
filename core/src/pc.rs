//! What this PC is made of, how strong it is, and how busy it is right now.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::registry::{Registry, Value};
use crate::sys;

const GIB: f64 = 1_073_741_824.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub total: u64,
    /// Free for programs right now.
    pub free: u64,
}

impl Memory {
    pub fn used_percent(&self) -> u32 {
        if self.total == 0 { 0 } else { ((self.total - self.free) as f64 * 100.0 / self.total as f64).round() as u32 }
    }
}

/// One memory stick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Module {
    pub slot: String,
    pub maker: String,
    pub bytes: u64,
    /// What it is made for, in MT/s, and what it runs at; 0 when unknown.
    pub speed: u32,
    pub runs_at: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Graphics {
    pub name: String,
    pub bytes: u64,
    pub driver: String,
}

/// A physical disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub name: String,
    pub bytes: u64,
    /// `None` when the disk does not say: a USB stick, a card, a virtual disk.
    pub ssd: Option<bool>,
    /// `NVMe`, `SATA`, `USB`; empty when unknown.
    pub bus: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Info {
    /// `Windows 11 Pro 24H2`, and its build `26100.4061`.
    pub windows: String,
    pub build: String,
    pub maker: String,
    pub model: String,
    pub laptop: bool,
    pub board: String,
    pub bios: String,
    pub processor: String,
    pub mhz: u64,
    pub cores: u32,
    pub threads: u32,
    pub memory: Memory,
    pub modules: Vec<Module>,
    pub graphics: Vec<Graphics>,
    pub disks: Vec<Disk>,
    /// Seconds since Windows started.
    pub uptime: u64,
}

pub fn info(reg: &impl Registry) -> Info {
    let bios = |name: &str| known(reg.value(r"HKLM\HARDWARE\DESCRIPTION\System\BIOS", name));
    let cpu = r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    let (windows, build) = windows(reg);
    let tables = sys::firmware_tables();
    let (cores, threads) = sys::processors();
    Info {
        windows,
        build,
        maker: bios("SystemManufacturer"),
        model: bios("SystemProductName"),
        laptop: is_laptop(&tables),
        board: format!("{} {}", bios("BaseBoardManufacturer"), bios("BaseBoardProduct")).trim().to_string(),
        bios: format!("{} {}", bios("BIOSVersion"), bios("BIOSReleaseDate")).trim().to_string(),
        processor: known(reg.value(cpu, "ProcessorNameString")),
        mhz: reg.value(cpu, "~MHz").and_then(|v| v.number()).unwrap_or(0),
        cores,
        threads,
        memory: sys::memory(),
        modules: modules(&tables),
        graphics: sys::graphics().into_iter().map(|name| graphics(reg, name)).collect(),
        disks: sys::disks(),
        uptime: sys::uptime(),
    }
}

/// Text that says something: boards without a maker carry "To be filled by O.E.M." and the like.
fn known(value: Option<Value>) -> String {
    let text = value.as_ref().and_then(Value::text).unwrap_or_default();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = text.to_lowercase();
    let empty = ["to be filled by o.e.m.", "default string", "system manufacturer", "system product name", "o.e.m."];
    if empty.contains(&low.as_str()) { String::new() } else { text }
}

const CURRENT: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// `26100.4061`: the number changes with every update of Windows.
pub fn windows_build(reg: &impl Registry) -> String {
    let build = known(reg.value(CURRENT, "CurrentBuild"));
    match reg.value(CURRENT, "UBR").and_then(|v| v.number()) {
        Some(update) if !build.is_empty() => format!("{build}.{update}"),
        _ => build,
    }
}

/// `Windows 11 Pro`
pub fn windows_name(reg: &impl Registry) -> String {
    let name = known(reg.value(CURRENT, "ProductName"));
    let number: u32 = windows_build(reg).split('.').next().unwrap_or_default().parse().unwrap_or(0);
    // Windows 11 still calls itself 10 in there
    if number >= 22000 { name.replace("Windows 10", "Windows 11") } else { name }
}

fn windows(reg: &impl Registry) -> (String, String) {
    let (name, build) = (windows_name(reg), windows_build(reg));
    let release = known(reg.value(CURRENT, "DisplayVersion"));
    (format!("{name} {release}").trim().to_string(), build)
}

/// Memory size and driver of an adapter. Windows' own answer to "how much memory" stops at 4 GB, this one does not.
fn graphics(reg: &impl Registry, name: String) -> Graphics {
    let class = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut out = Graphics { name, ..Graphics::default() };
    for key in reg.subkeys(class) {
        let key = format!(r"{class}\{key}");
        if reg.value(&key, "DriverDesc").as_ref().and_then(Value::text) != Some(out.name.as_str()) {
            continue;
        }
        let bytes = ["HardwareInformation.qwMemorySize", "HardwareInformation.MemorySize"].iter().find_map(|name| {
            match reg.value(&key, name)? {
                Value::Bytes(_, b) if b.len() == 8 => Some(u64::from_le_bytes(b.try_into().ok()?)),
                Value::Bytes(_, b) if b.len() == 4 => Some(u32::from_le_bytes(b.try_into().ok()?).into()),
                other => other.number(),
            }
        });
        // an older driver of the same card may have left its key behind: the larger number is the real one
        if bytes.unwrap_or(0) >= out.bytes {
            out.bytes = bytes.unwrap_or(0);
            out.driver = known(reg.value(&key, "DriverVersion"));
        }
    }
    out
}

/// One SMBIOS structure: its kind, its fixed part and the texts after it.
fn structures(mut data: &[u8]) -> Vec<(u8, &[u8], Vec<String>)> {
    let mut out = Vec::new();
    while let [kind, len, ..] = *data {
        let len = usize::from(len);
        if len < 4 || len > data.len() || kind == 127 {
            break;
        }
        let (fixed, rest) = data.split_at(len);
        let end = rest.windows(2).position(|w| w == [0, 0]).unwrap_or(rest.len());
        let texts = rest[..end].split(|&b| b == 0).map(|t| String::from_utf8_lossy(t).trim().to_string()).collect();
        out.push((kind, fixed, texts));
        data = rest.get(end + 2..).unwrap_or_default();
    }
    out
}

fn is_laptop(tables: &[u8]) -> bool {
    // Portable, laptop, notebook, sub-notebook, tablet, convertible, detachable
    let kinds = [8, 9, 10, 14, 30, 31, 32];
    structures(tables)
        .iter()
        .any(|(kind, fixed, _)| *kind == 3 && fixed.get(5).is_some_and(|k| kinds.contains(&(k & 0x7F))))
}

fn modules(tables: &[u8]) -> Vec<Module> {
    let read = |(kind, fixed, texts): (u8, &[u8], Vec<String>)| {
        let u16_at = |at: usize| Some(u16::from_le_bytes(fixed.get(at..at + 2)?.try_into().ok()?));
        let text = |at: usize| {
            let n = usize::from(*fixed.get(at)?);
            texts.get(n.checked_sub(1)?).cloned()
        };
        let known = |speed: Option<u16>| speed.filter(|s| *s != 0xFFFF).unwrap_or(0).into();
        if kind != 17 {
            return None;
        }
        let bytes = match u16_at(0x0C)? {
            0 | 0xFFFF => return None, // an empty slot
            0x7FFF => u64::from(u32::from_le_bytes(fixed.get(0x1C..0x20)?.try_into().ok()?) & 0x7FFF_FFFF) << 20,
            kib if kib & 0x8000 != 0 => u64::from(kib & 0x7FFF) << 10,
            mib => u64::from(mib) << 20,
        };
        Some(Module {
            slot: text(0x10).unwrap_or_default(),
            maker: text(0x17).filter(|m| !m.eq_ignore_ascii_case("unknown")).unwrap_or_default(),
            bytes,
            speed: known(u16_at(0x15)),
            runs_at: known(u16_at(0x20)),
        })
    };
    structures(tables).into_iter().filter_map(read).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Weak,
    Mid,
    Strong,
}

/// How strong the PC is, for the advice on services and visual effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Profile {
    pub class: Class,
    pub score: u32,
    pub ram_gb: u32,
    pub threads: u32,
    pub ssd: bool,
}

pub fn profile(info: &Info) -> Profile {
    let ram = info.memory.total as f64 / GIB;
    let ssd = info.disks.iter().any(|d| d.ssd == Some(true) || d.bus == "NVMe");
    let memory = if ram < 6.0 {
        0
    } else if ram < 12.0 {
        1
    } else if ram < 24.0 {
        2
    } else {
        3
    };
    let processor = match info.threads {
        0..=2 => 0,
        3..=4 => 1,
        5..=8 => 2,
        _ => 3,
    };
    let score = memory + processor + if ssd { 2 } else { 0 };
    let class = match score {
        0..=3 => Class::Weak,
        4..=6 => Class::Mid,
        _ => Class::Strong,
    };
    Profile { class, score, ram_gb: ram.round() as u32, threads: info.threads, ssd }
}

/// Temperatures the board reports, in °C. Most desktop boards report none.
pub fn temperatures() -> Vec<f64> {
    let script = "Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -EA SilentlyContinue \
                  | % { $_.CurrentTemperature }";
    let said = sys::powershell(script, Duration::from_secs(30)).unwrap_or_default();
    let celsius =
        said.lines().filter_map(|l| l.trim().parse::<f64>().ok()).map(|t| ((t / 10.0 - 273.15) * 10.0).round() / 10.0);
    celsius.filter(|t| (1.0..130.0).contains(t)).collect()
}

/// How busy the PC is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Load {
    /// 0 to 100.
    pub processor: f32,
    pub memory: Memory,
    /// Read and written by all disks together, in MB per second.
    pub disk_mb: f32,
}

/// Measures the load between two calls of [`Monitor::sample`].
pub struct Monitor {
    times: (u64, u64),
    traffic: u64,
    at: Instant,
}

impl Default for Monitor {
    fn default() -> Self {
        Self { times: sys::processor_times(), traffic: sys::disk_traffic(), at: Instant::now() }
    }
}

impl Monitor {
    pub fn sample(&mut self) -> Load {
        let now = Self::default();
        let seconds = (now.at - self.at).as_secs_f32().max(0.001);
        let load = Load {
            processor: busy(self.times, now.times),
            memory: sys::memory(),
            disk_mb: now.traffic.saturating_sub(self.traffic) as f32 / seconds / 1_048_576.0,
        };
        *self = now;
        load
    }
}

/// Percent of the time between two readings (idle, total) that the processor worked.
fn busy(before: (u64, u64), now: (u64, u64)) -> f32 {
    let (idle, total) = (now.0.saturating_sub(before.0), now.1.saturating_sub(before.1));
    if total == 0 { 0.0 } else { (100.0 * (1.0 - idle as f32 / total as f32)).clamp(0.0, 100.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::MemoryRegistry;

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    #[test]
    fn windows_by_its_real_name() {
        let r = MemoryRegistry::default();
        assert_eq!(windows(&r), (String::new(), String::new()));
        r.set(CURRENT, "ProductName", &text("Windows 10 Pro")).unwrap();
        r.set(CURRENT, "CurrentBuild", &text("19045")).unwrap();
        r.set(CURRENT, "DisplayVersion", &text("22H2")).unwrap();
        assert_eq!(windows(&r), ("Windows 10 Pro 22H2".into(), "19045".into()));
        r.set(CURRENT, "CurrentBuild", &text("26100")).unwrap();
        r.set(CURRENT, "UBR", &Value::Number(4061)).unwrap();
        assert_eq!(windows(&r), ("Windows 11 Pro 22H2".into(), "26100.4061".into()));
    }

    #[test]
    fn the_graphics_card_and_its_real_memory() {
        let r = MemoryRegistry::default();
        let class = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let card = "NVIDIA GeForce RTX 3060";
        for (key, name, memory, driver) in [
            ("0000", card, Value::Big(12 << 30), "32.0.15.6614"),
            ("0001", card, Value::Bytes(3, (4u32 << 29).to_le_bytes().to_vec()), "old"),
            ("0002", "Other", Value::Big(1 << 40), "x"),
        ] {
            let key = format!(r"{class}\{key}");
            r.set(&key, "DriverDesc", &text(name)).unwrap();
            r.set(&key, "HardwareInformation.qwMemorySize", &memory).unwrap();
            r.set(&key, "DriverVersion", &text(driver)).unwrap();
        }
        let got = graphics(&r, card.into());
        assert_eq!((got.bytes, got.driver.as_str()), (12 << 30, "32.0.15.6614"));
        assert_eq!(graphics(&r, "Basic".into()), Graphics { name: "Basic".into(), ..Graphics::default() });
    }

    fn structure(kind: u8, fixed: &[u8], texts: &[&str]) -> Vec<u8> {
        let mut out = vec![kind, fixed.len() as u8 + 4, 0, 0];
        out.extend(fixed);
        for t in texts {
            out.extend(t.as_bytes());
            out.push(0);
        }
        out.push(0);
        if texts.is_empty() {
            out.push(0);
        }
        out
    }

    #[test]
    fn memory_sticks_and_the_case() {
        let stick = |size: u16, extended: u32| {
            let mut f = vec![0u8; 0x22 - 4];
            f[0x0C - 4..0x0E - 4].copy_from_slice(&size.to_le_bytes());
            f[0x10 - 4] = 1;
            f[0x15 - 4..0x17 - 4].copy_from_slice(&3600u16.to_le_bytes());
            f[0x17 - 4] = 2;
            f[0x1C - 4..0x20 - 4].copy_from_slice(&extended.to_le_bytes());
            f[0x20 - 4..0x22 - 4].copy_from_slice(&2666u16.to_le_bytes());
            f
        };
        let tables = [
            structure(0, &[0; 14], &["American Megatrends", "2203"]),
            structure(3, &[0, 0x80 | 10], &[]),
            structure(17, &stick(16384, 0), &["DIMM_A2", "Kingston "]),
            structure(17, &stick(0, 0), &["DIMM_B1"]),
            structure(17, &stick(0x7FFF, 65536), &["DIMM_B2", "Unknown"]),
            structure(127, &[], &[]),
            structure(17, &stick(1, 0), &["after the end"]),
        ]
        .concat();
        let got = modules(&tables);
        assert_eq!(got.len(), 2);
        let first =
            Module { slot: "DIMM_A2".into(), maker: "Kingston".into(), bytes: 16 << 30, speed: 3600, runs_at: 2666 };
        assert_eq!(got[0], first);
        assert_eq!((got[1].bytes, got[1].maker.as_str()), (64 << 30, ""));
        assert!(is_laptop(&tables) && !is_laptop(&structure(3, &[0, 3], &[])) && !is_laptop(&[]));
        for end in 0..tables.len() {
            modules(&tables[..end]);
        }
    }

    #[test]
    fn weak_and_strong() {
        let pc = |gb: u64, threads, ssd| Info {
            memory: Memory { total: gb << 30, free: 0 },
            threads,
            disks: vec![Disk { ssd: Some(ssd), ..Disk::default() }],
            ..Info::default()
        };
        for (gb, threads, ssd, class) in [
            (4, 4, false, Class::Weak),
            (8, 4, true, Class::Mid),
            (16, 8, true, Class::Mid),
            (32, 12, true, Class::Strong),
        ] {
            assert_eq!(profile(&pc(gb, threads, ssd)).class, class, "{gb} GB, {threads} threads, SSD {ssd}");
        }
        assert_eq!(profile(&Info::default()).class, Class::Weak);
    }

    #[test]
    fn the_load() {
        assert_eq!(busy((0, 0), (50, 200)), 75.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        assert_eq!(Memory { total: 200, free: 50 }.used_percent(), 75);
        assert_eq!(Memory::default().used_percent(), 0);
        let load = Monitor::default().sample();
        assert!((0.0..=100.0).contains(&load.processor) && load.disk_mb >= 0.0);
    }
}
