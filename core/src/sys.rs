//! What the rest of the core asks from the operating system. On Windows the answers come from `win`;
//! elsewhere there is nothing to ask, so tests of everything above this layer run on any machine.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::host::StartType;
use crate::pc::{Disk, Memory};
use crate::registry::{Registry, Value};
use crate::release::{Head, Sink};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinInfo {
    pub bytes: u64,
    pub items: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Volume {
    pub letter: char,
    pub label: String,
    pub total: u64,
    pub free: u64,
    /// Built in, not a USB stick or a card.
    pub fixed: bool,
    pub ntfs: bool,
}

impl Volume {
    pub fn used_percent(&self) -> u32 {
        if self.total == 0 { 0 } else { ((self.total - self.free) as f64 * 100.0 / self.total as f64).round() as u32 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Process {
    pub id: u32,
    /// `firefox.exe`
    pub name: String,
    /// Empty when Windows does not tell, for its own processes.
    pub path: String,
    /// When it started, on the clock of [`now`].
    pub started: u64,
    /// The process that started it; it may have ended since.
    pub parent: u32,
}

/// What some processes have done so far and how their windows feel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pulse {
    /// Time of the processor, in units of 100 ns.
    pub work: u64,
    /// Requests to disks and to other programs.
    pub requests: u64,
    pub has_window: bool,
    /// One of the windows does not answer Windows any more.
    pub is_hung: bool,
}

/// How a program in a hidden console ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Exit(u32),
    TimedOut,
}

macro_rules! per_system {
    ($($(#[$doc:meta])* pub fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = $win:path, else $other:expr;)*) => {$(
        $(#[$doc])*
        pub fn $name($($arg: $ty),*) -> $ret {
            #[cfg(any(windows, feature = "wincheck"))]
            return $win($($arg),*);
            #[cfg(not(any(windows, feature = "wincheck")))]
            { $(let _ = $arg;)* $other }
        }
    )*};
}

per_system! {
    /// The process has administrator rights.
    pub fn is_admin() -> bool = crate::win::is_admin, else false;
    /// Names of running programs, lower case: `firefox.exe`.
    pub fn process_names() -> HashSet<String> = crate::win::process::names, else HashSet::new();
    /// Full paths of running programs, lower case.
    pub fn process_paths() -> Vec<String> = crate::win::process::paths, else Vec::new();
    pub fn processes() -> Vec<Process> = crate::win::process::all, else Vec::new();
    /// Ask the windows of these processes to close, the way the cross in the corner does.
    pub fn close_windows(processes: &[u32]) -> () = crate::win::process::close_windows, else ();
    /// A game, a film or a presentation takes the whole screen: whatever Sweep does by itself waits.
    pub fn is_screen_taken() -> bool = crate::win::process::is_screen_taken, else false;
    /// Another program has this file open or runs from it.
    pub fn is_in_use(file: &Path) -> bool = crate::win::disk::is_in_use, else false;
    /// The next window of another program may come to the front.
    pub fn let_others_in_front() -> () = crate::win::process::let_others_in_front, else ();
    pub fn pulse(processes: &[u32]) -> Pulse = crate::win::process::pulse, else Pulse::default();
    /// End a process at once.
    pub fn end_process(id: u32) -> io::Result<()> = crate::win::process::end, else Err(io::ErrorKind::Unsupported.into());
    /// Name and folder of the user's apps from Microsoft Store.
    pub fn store_packages() -> Vec<(String, PathBuf)> = crate::win::packages::list, else Vec::new();
    /// The user's apps from Microsoft Store: family name (`SpotifyAB.SpotifyMusic_zpdnekdrzrea0`) and title.
    pub fn store_titles() -> Vec<(String, String)> = crate::win::packages::titles, else Vec::new();
    /// Names of the apps of every user of this PC. Empty without administrator rights.
    pub fn everyones_packages() -> Vec<String> = crate::win::packages::of_everyone, else Vec::new();
    /// What the Recycle Bin holds: on one drive, or on all of them.
    pub fn recycle_bin(drive: Option<char>) -> BinInfo = crate::win::shell::recycle_bin, else BinInfo::default();
    /// Empty the Recycle Bin. Cannot be undone.
    pub fn empty_recycle_bin(drive: Option<char>) -> io::Result<()> = crate::win::shell::empty_recycle_bin, else Ok(());
    /// Fixed and removable drives with a disk in them. Network drives are other people's files and are left out.
    pub fn volumes() -> Vec<Volume> = crate::win::disk::volumes, else Vec::new();
    /// Free space on the disk that holds this folder; `None` when unknown.
    pub fn free_space(folder: &Path) -> Option<u64> = crate::win::disk::free_space, else None;
    pub fn memory() -> Memory = crate::win::hardware::memory, else Memory::default();
    /// Physical cores and logical processors.
    pub fn processors() -> (u32, u32) = crate::win::hardware::processors, else (0, 0);
    /// Idle and total processor time since the start.
    pub fn processor_times() -> (u64, u64) = crate::win::hardware::processor_times, else (0, 0);
    /// Bytes read and written by all disks.
    pub fn disk_traffic() -> u64 = crate::win::hardware::disk_traffic, else 0;
    pub fn disks() -> Vec<Disk> = crate::win::hardware::disks, else Vec::new();
    /// See [`is_portable`], which remembers the answer.
    pub fn ask_portable(letter: char) -> bool = crate::win::hardware::is_portable, else { let _ = letter; false };
    /// Names of the graphics cards.
    pub fn graphics() -> Vec<String> = crate::win::hardware::graphics, else Vec::new();
    /// What the maker of the PC wrote into its firmware: SMBIOS structures.
    pub fn firmware_tables() -> Vec<u8> = crate::win::hardware::firmware_tables, else Vec::new();
    /// Events of a Windows log that match a query, as XML, newest first.
    pub fn events(log: &str, query: &str, most: usize) -> Vec<String> = crate::win::events::read, else Vec::new();
    /// Ask a web server, see [`crate::release::Web`].
    pub fn http_get(address: &str, from: u64, sink: Sink<'_>) -> io::Result<Head>
        = crate::win::http::get, else Err(io::ErrorKind::Unsupported.into());
    /// Seconds since Windows started.
    pub fn uptime() -> u64 = crate::win::hardware::uptime, else 0;
    /// A Windows notification; says whether the user pressed it. For starts without a window.
    pub fn notice(title: &str, text: &str, seconds: u32) -> io::Result<bool> = crate::win::notice::show, else Ok(false);
    /// Tell the Sweep that is open already to come to the front and show this page.
    pub fn call_the_other(page: usize) -> bool = crate::win::tray::call_the_other, else false;
    /// The picture of a program: `size` x `size` points of red, green, blue and how solid they are.
    pub fn icon(file: &str, size: u16) -> Option<Vec<u8>> = crate::win::icon::read, else None;
    /// Show changed visual effects without signing out.
    pub fn refresh_desktop() -> () = crate::win::shell::refresh_desktop, else ();
    /// Stop a service and wait for it. Returns whether it was running before.
    pub fn stop_service(name: &str) -> io::Result<bool> = crate::win::service::stop, else Ok(false);
    pub fn start_service(name: &str) -> io::Result<()> = crate::win::service::start, else Ok(());
    /// How a service starts; `None` when there is no such service.
    pub fn service_start_type(name: &str) -> Option<StartType> = crate::win::service::start_type, else None;
    pub fn set_service_start_type(name: &str, to: StartType) -> io::Result<()>
        = crate::win::service::set_start_type, else Err(io::ErrorKind::Unsupported.into());
    /// Windows forgets the service; its files stay.
    pub fn delete_service(name: &str) -> io::Result<()>
        = crate::win::service::delete, else Err(io::ErrorKind::Unsupported.into());
    /// Run a command line in a hidden console window and hand over what it draws, see [`Drawn`].
    pub fn console(
        command: &str, size: (i16, i16), timeout: Duration, on_text: &mut (dyn FnMut(&str) + Send)
    ) -> io::Result<Drawn> = crate::win::conpty::run, else Err(io::ErrorKind::Unsupported.into());
    /// Who is signed in at this screen, `PC\\Name`. Not the administrator whose password Sweep was started with.
    pub fn signed_in_user() -> Option<String> = crate::win::signed_in_user, else None;
    /// The language Windows speaks to the user, as its number (0x0419 is Russian); 0 when unknown.
    pub fn ui_language() -> u16 = crate::win::ui_language, else 0;
    /// Text in the old single-byte encoding of this Windows.
    pub fn ansi_text(bytes: &[u8]) -> String = crate::win::ansi_text, else String::from_utf8_lossy(bytes).into_owned();
    /// The file behind a list of shell items, the way shortcuts store their targets.
    pub fn path_of_items(list: &[u8]) -> Option<String> = crate::win::shell::path_of_items, else { let _ = list; None };
    /// The desktop, Documents, Downloads, Pictures, Music, Videos and OneDrive, wherever the user has moved them.
    pub fn personal_folders() -> Vec<PathBuf> = crate::win::shell::personal_folders, else Vec::new();
    /// The dialog of Windows for choosing a folder. It needs a thread of its own. `None` when it was closed.
    pub fn choose_folder(title: &str) -> Option<PathBuf> = crate::win::dialog::choose_folder, else { let _ = title; None };
    /// A path without short names such as `ANNSMI~1`.
    pub fn long_path(path: PathBuf) -> PathBuf = crate::win::long_path, else path;
    /// `%SystemRoot%\x` with the variables filled in.
    pub fn expand_vars(text: &str) -> String = crate::win::expand_vars, else text.to_string();
}

/// Now, in the units of Windows: 100 ns since 1601.
pub fn now() -> u64 {
    let since_1970 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    since_1970.as_nanos() as u64 / 100 + 116_444_736_000_000_000
}

/// A program started by [`start`].
pub struct Started {
    #[cfg(any(windows, feature = "wincheck"))]
    process: crate::win::Handle,
}

impl Started {
    pub fn id(&self) -> u32 {
        #[cfg(any(windows, feature = "wincheck"))]
        return crate::win::process::id(&self.process);
        #[cfg(not(any(windows, feature = "wincheck")))]
        0
    }

    /// `None` while it runs.
    pub fn exit_code(&self) -> Option<u32> {
        #[cfg(any(windows, feature = "wincheck"))]
        return crate::win::process::exit_code(&self.process);
        #[cfg(not(any(windows, feature = "wincheck")))]
        Some(0)
    }
}

/// Start a command line as it is, with its own window.
pub fn start(command: &str) -> io::Result<Started> {
    #[cfg(any(windows, feature = "wincheck"))]
    return Ok(Started { process: crate::win::process::start(command)? });
    #[cfg(not(any(windows, feature = "wincheck")))]
    {
        let _ = command;
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// A drive as one long file, only for reading. Windows gives it to administrators.
pub fn open_drive(letter: char) -> io::Result<std::fs::File> {
    if !cfg!(windows) || !letter.is_ascii_alphabetic() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    std::fs::File::open(format!(r"\\.\{letter}:"))
}

/// The disk behind this letter may be taken away, and another one may have the letter tomorrow. What is missing on such a
/// disk now may be back with the right one. Never the disk of Windows itself. Asked for every missing file, so the answer
/// is kept for a few seconds.
pub fn is_portable(letter: char) -> bool {
    static KNOWN: Mutex<BTreeMap<char, (Instant, bool)>> = Mutex::new(BTreeMap::new());
    let letter = letter.to_ascii_uppercase();
    if expand_vars("%SystemDrive%").starts_with(letter) {
        return false;
    }
    let mut known = KNOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match known.get(&letter) {
        Some((when, answer)) if when.elapsed() < Duration::from_secs(5) => *answer,
        _ => {
            let answer = ask_portable(letter);
            known.insert(letter, (Instant::now(), answer));
            answer
        }
    }
}

/// What the user, Windows or a second copy of Sweep wants from the icon next to the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Icon,
    /// The notification that was shown last.
    Notice,
    /// A line of the menu.
    Menu(usize),
    /// Sweep was started once more, for this page.
    Open(usize),
    /// An installer or Windows wants the program to close.
    End,
}

/// The icon next to the clock with its menu and notifications. It goes when this is dropped.
pub struct Tray {
    #[cfg(any(windows, feature = "wincheck"))]
    icon: crate::win::tray::Tray,
}

#[cfg_attr(not(any(windows, feature = "wincheck")), allow(clippy::unused_self))]
impl Tray {
    /// `tell` is called in a thread of its own. The icon is not shown until [`Tray::stay`] or [`Tray::say`].
    pub fn new(tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        #[cfg(any(windows, feature = "wincheck"))]
        return Ok(Self { icon: crate::win::tray::Tray::new(tell)? });
        #[cfg(not(any(windows, feature = "wincheck")))]
        {
            let _ = tell;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// For a Sweep without a window that waits for something: it only hears [`Press::End`]. An installer could not replace
    /// the program otherwise.
    pub fn only_ears(tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        #[cfg(any(windows, feature = "wincheck"))]
        return Ok(Self { icon: crate::win::tray::Tray::only_ears(tell)? });
        #[cfg(not(any(windows, feature = "wincheck")))]
        {
            let _ = tell;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// The icon stays next to the clock, or comes only with a notification.
    pub fn stay(&self, stays: bool) {
        #[cfg(any(windows, feature = "wincheck"))]
        self.icon.stay(stays);
        #[cfg(not(any(windows, feature = "wincheck")))]
        let _ = stays;
    }

    /// A notification of Windows. A press on it is [`Press::Notice`]. While Windows keeps notifications back, it waits.
    pub fn say(&self, title: &str, text: &str) {
        #[cfg(any(windows, feature = "wincheck"))]
        self.icon.say(title, text);
        #[cfg(not(any(windows, feature = "wincheck")))]
        let _ = (title, text);
    }

    /// The user knows already: a notification that still waits is not shown.
    pub fn hush(&self) {
        #[cfg(any(windows, feature = "wincheck"))]
        self.icon.hush();
    }

    /// The lines of its menu; an empty one is a line between the others.
    pub fn menu(&self, lines: Vec<String>) {
        #[cfg(any(windows, feature = "wincheck"))]
        self.icon.menu(lines);
        #[cfg(not(any(windows, feature = "wincheck")))]
        drop(lines);
    }
}

/// Windows deletes the file, or the folder with everything in it, at the next restart. Links are deleted, never followed.
pub fn delete_after_restart(path: &Path) -> io::Result<()> {
    #[cfg(any(windows, feature = "wincheck"))]
    {
        let mut inside = Vec::new();
        crate::fsx::walk(path, &mut |p, _| {
            inside.push(p.to_path_buf());
            true
        });
        // walk shows a folder before what is in it, so backwards every folder is empty when its turn comes
        for p in inside.iter().rev() {
            crate::win::disk::delete_at_restart(p)?;
        }
        crate::win::disk::delete_at_restart(path)
    }
    #[cfg(not(any(windows, feature = "wincheck")))]
    {
        let _ = path;
        Err(io::ErrorKind::Unsupported.into())
    }
}

const SESSION_MANAGER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager";

/// Take back what [`delete_after_restart`] arranged for `path`. Returns whether there was anything to take back.
pub fn keep_after_restart(reg: &impl Registry, path: &Path) -> io::Result<bool> {
    let name = "PendingFileRenameOperations";
    let Some(Value::Multi(mut list)) = reg.value(SESSION_MANAGER, name) else { return Ok(false) };
    if list.len() % 2 == 1 {
        list.push(String::new()); // pairs of "what" and "where to"; the last empty line is not kept by the reader
    }
    let folder = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let is_ours = |pair: &[String]| {
        let what = pending_path(&pair[0]);
        let inside = what.strip_prefix(&folder).is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']));
        inside && pair[1].is_empty()
    };
    let left: Vec<String> = list.chunks(2).filter(|p| !is_ours(p)).flatten().cloned().collect();
    if left.len() == list.len() {
        return Ok(false);
    }
    if left.is_empty() {
        reg.delete_value(SESSION_MANAGER, name)?;
    } else {
        reg.set(SESSION_MANAGER, name, &Value::Multi(left))?;
    }
    Ok(true)
}

/// The registry of this PC. Elsewhere it is empty and refuses changes.
pub fn registry() -> impl Registry {
    #[cfg(any(windows, feature = "wincheck"))]
    return crate::win::registry::WindowsRegistry;
    #[cfg(not(any(windows, feature = "wincheck")))]
    crate::registry::MemoryRegistry::default()
}

/// A console program that shows no window.
pub fn hidden(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// What Explorer calls it.
pub const RECYCLE_BIN: &str = "shell:RecycleBinFolder";

/// Show a file in the folder where it lies.
pub fn reveal(path: &Path) -> io::Result<()> {
    if !path.exists() {
        return Err(io::ErrorKind::NotFound.into());
    }
    // Explorer reads its command line in its own way: the quotes stand around the path alone
    start(&format!("explorer.exe /select,\"{}\"", path.display())).map(drop)
}

/// Open a web page, a page of Microsoft Store or a folder. Explorer does it, so the browser does not get the
/// administrator rights Sweep has.
pub fn open(what: &str) -> io::Result<()> {
    if what == RECYCLE_BIN {
        return hidden("explorer.exe").arg(what).spawn().map(drop);
    }
    let link = ["https://", "http://", "ms-windows-store://"].iter().any(|s| what.starts_with(s));
    if !link && !Path::new(what).is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    hidden("explorer.exe").arg(what).spawn().map(drop)
}

/// Run a hidden program to its end; an exit code other than 0 is an error with what the program printed.
pub fn run_hidden(program: &str, args: &[&str]) -> io::Result<()> {
    let mut said = String::new();
    let mut command = hidden(program);
    command.args(args);
    match capture(command, Duration::from_secs(120), &mut |t| said.push_str(t))? {
        Some(0) => Ok(()),
        Some(code) => Err(io::Error::other(format!("{program}: exit code {code} {}", said.trim()))),
        None => Err(io::Error::new(io::ErrorKind::TimedOut, format!("{program} did not finish"))),
    }
}

/// Run a program and hand over everything it prints as it arrives. Returns its exit code, `None` after a timeout
/// (the program is ended then).
pub fn capture(
    mut command: Command,
    timeout: Duration,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> io::Result<Option<i32>> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (send, pieces) = mpsc::channel::<Vec<u8>>();
    let out = child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>);
    let err = child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>);
    for mut stream in [out, err].into_iter().flatten() {
        let send = send.clone();
        thread::spawn(move || {
            let mut buf = vec![0u8; 8192];
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 || send.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    drop(send);
    let end = Instant::now() + timeout;
    let mut decoder = Decoder::default();
    let mut code = None;
    let mut last_words = None;
    loop {
        match pieces.recv_timeout(Duration::from_millis(100)) {
            Ok(piece) => on_text(&decoder.push(&piece)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // everything is read; the exit code may come a moment later
                thread::sleep(Duration::from_millis(20));
                last_words = Some(Instant::now());
            }
        }
        if code.is_none() {
            code = child.try_wait()?.map(|s| s.code().unwrap_or(-1));
        }
        match (code, last_words) {
            // a helper the program left running may keep its output open: do not wait for that one
            (Some(code), Some(since)) if since <= Instant::now() => return Ok(Some(code)),
            (Some(_), None) => last_words = Some(Instant::now() + Duration::from_secs(2)),
            (None, _) if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            _ => {}
        }
    }
}

/// Windows PowerShell, for the few things Windows offers no other way to. Returns what the script printed.
pub fn powershell(script: &str, timeout: Duration) -> io::Result<String> {
    // Its own modules only: a path inherited from PowerShell 7 points at modules it cannot load.
    // Its output goes through the console code page unless told otherwise, which garbles Cyrillic
    let script = format!("try {{ [Console]::OutputEncoding = [Text.Encoding]::UTF8 }} catch {{}}; {script}");
    let mut command = hidden("powershell.exe");
    command.env_remove("PSModulePath").args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    let mut said = String::new();
    match capture(command, timeout, &mut |t| said.push_str(t))? {
        Some(_) => Ok(said.trim().to_string()),
        None => Err(io::Error::new(io::ErrorKind::TimedOut, "PowerShell did not finish")),
    }
}

/// The text of a file that Windows may have written as UTF-16 or as UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// UTF-8 that arrives in pieces: a letter cut in half waits for its second half.
#[derive(Default)]
pub struct Decoder {
    rest: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, piece: &[u8]) -> String {
        self.rest.extend_from_slice(piece);
        let whole = match std::str::from_utf8(&self.rest) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => self.rest.len(),
        };
        let tail = self.rest.split_off(whole);
        String::from_utf8_lossy(&std::mem::replace(&mut self.rest, tail)).into_owned()
    }
}

/// Create a folder that only administrators can add to; everyone may read. Without administrator rights (the program
/// can run limited) it is an ordinary folder.
pub fn create_admins_folder(folder: &Path) -> io::Result<()> {
    #[cfg(any(windows, feature = "wincheck"))]
    if is_admin() {
        return crate::win::disk::create_admins_folder(folder);
    }
    std::fs::create_dir(folder)
}

/// Files Windows will replace or delete at the next restart: an update or an installer finishing its work.
/// Lower case, without the `\??\` prefix.
pub fn pending_renames(reg: &impl Registry) -> HashSet<String> {
    let Some(Value::Multi(list)) = reg.value(SESSION_MANAGER, "PendingFileRenameOperations") else {
        return HashSet::new();
    };
    list.iter().map(|v| pending_path(v)).filter(|v| v.len() > 3).collect()
}

/// `!\??\C:\x` and `*1\??\C:\x` are both `c:\x`.
fn pending_path(line: &str) -> String {
    let line = line.trim().trim_start_matches(['!', '*', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
    line.strip_prefix(r"\??\").unwrap_or(line).trim_end_matches('\\').to_lowercase()
}

/// Everything that waits for a restart right now. Compared before and after an installer, it tells whether the
/// installer left work for the restart.
pub fn waiting_for_restart(reg: &impl Registry) -> HashSet<String> {
    let mut out = pending_renames(reg);
    if update_waits_for_restart(reg) {
        out.insert("windows update".into());
    }
    out
}

/// Windows waits for a restart to finish installing an update.
pub fn update_waits_for_restart(reg: &impl Registry) -> bool {
    reg.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired")
        || reg.key_exists(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending")
}

/// A command line that Windows programs take apart into exactly these arguments.
pub fn command_line(args: &[&str]) -> String {
    args.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ")
}

fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1)); // slashes before a quote count double
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out + &"\\".repeat(slashes) + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        assert_eq!(command_line(&[r"C:\a b\w.exe", "--id", "7zip.7zip"]), r#""C:\a b\w.exe" --id 7zip.7zip"#);
        assert_eq!(
            command_line(&["", r"a\", r"a b\", "say \"hi\"", r#"x\"y"#]),
            r#""" a\ "a b\\" "say \"hi\"" "x\\\"y""#
        );
    }

    #[test]
    fn files_in_both_encodings() {
        let utf16: Vec<u8> = [0xFEFF].into_iter().chain("Имя".encode_utf16()).flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_text(&utf16), "Имя");
        assert_eq!(decode_text("\u{feff}Имя".as_bytes()), "Имя");
        assert_eq!(decode_text(b"a\xFFb"), "a\u{fffd}b");
        assert_eq!(decode_text(&[]), "");
    }

    #[test]
    fn a_deletion_at_restart_can_be_taken_back() {
        let r = crate::registry::MemoryRegistry::default();
        let list = |r: &crate::registry::MemoryRegistry| r.value(SESSION_MANAGER, "PendingFileRenameOperations");
        assert!(!keep_after_restart(&r, Path::new(r"C:\App")).unwrap());
        let lines =
            [r"\??\C:\App\a.dll", "", r"\??\C:\App2\b.dll", "", r"\??\C:\App\new", r"!\??\C:\App\old", r"\??\c:\APP"];
        let lines = Value::Multi(lines.map(String::from).into());
        r.set(SESSION_MANAGER, "PendingFileRenameOperations", &lines).unwrap();
        assert!(keep_after_restart(&r, Path::new(r"C:\App")).unwrap());
        let left = [r"\??\C:\App2\b.dll", "", r"\??\C:\App\new", r"!\??\C:\App\old"];
        assert_eq!(list(&r), Some(Value::Multi(left.map(String::from).into())), "an update's own work stays");
        assert!(!keep_after_restart(&r, Path::new(r"C:\App")).unwrap());
        assert!(keep_after_restart(&r, Path::new(r"C:\App2")).unwrap());
    }

    #[test]
    fn letters_cut_in_half() {
        let bytes = "Загрузка █ 5%".as_bytes();
        for size in 1..7 {
            let mut d = Decoder::default();
            let text: String = bytes.chunks(size).map(|c| d.push(c)).collect();
            assert_eq!(text, "Загрузка █ 5%");
        }
        assert_eq!(Decoder::default().push(&[b'a', 0xFF, b'b']), "a\u{fffd}b");
    }

    #[cfg(unix)]
    #[test]
    fn output_and_time_limits() {
        let sh = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            c
        };
        let mut said = String::new();
        let code = capture(sh("echo one; echo two >&2; exit 3"), Duration::from_secs(5), &mut |t| said.push_str(t));
        assert_eq!(code.unwrap(), Some(3));
        assert!(said.contains("one") && said.contains("two"));
        let start = Instant::now();
        assert_eq!(capture(sh("sleep 30"), Duration::from_millis(300), &mut |_| {}).unwrap(), None);
        // a helper left behind holds the output open
        assert_eq!(capture(sh("sleep 30 & exit 0"), Duration::from_secs(20), &mut |_| {}).unwrap(), Some(0));
        assert!(start.elapsed() < Duration::from_secs(6));
    }
}
