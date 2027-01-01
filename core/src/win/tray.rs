//! The icon next to the clock: a press opens the window, the right button shows a menu, and notifications come from it.
//!
//! The icon has a hidden window with a thread of its own, so it answers while the window of the program is drawn. The same
//! hidden window receives the word of a second copy of the program that this one should come to the front.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::ptr::{null, null_mut, without_provenance, without_provenance_mut};
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowThreadProcessId,
    IDI_APPLICATION, KillTimer, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_ENDSESSION, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

use super::{ok, wide};
use crate::sys::Press;

const CLASS: &str = "SweepTray";
/// A second copy never takes this one for the open Sweep.
const EARS: &str = "SweepEars";
/// What the icon reports, and "there are orders".
const SAID: u32 = WM_APP + 1;
const ORDERS: u32 = WM_APP + 2;
// The notification was pressed, or went away by itself
const PRESSED: u32 = 0x405;
const GONE: u32 = 0x404;

/// A notification that goes away this soon was never seen: "Do not disturb" is on, or a game takes the whole screen.
/// Windows throws it away then, and not even its list of notifications has it.
const UNSEEN: Duration = Duration::from_millis(700);
/// So it is said again after these minutes; the last number repeats.
const AGAIN: [u32; 4] = [1, 5, 15, 30];
/// Sometimes Windows throws it away without a word. One that was shown goes within five minutes, whatever the settings.
const SILENCE: u32 = 6;
const AGAIN_TIMER: usize = 1;

enum Order {
    /// The icon stays there, or only comes with a notification.
    Stay(bool),
    Say(String, String),
    /// The user knows already: what still waits to be said is not said any more.
    Hush,
    /// The lines of the menu; an empty one is a line between them.
    Menu(Vec<String>),
}

type Orders = Arc<Mutex<VecDeque<Order>>>;

/// The icon goes when this is dropped.
pub struct Tray {
    window: usize,
    orders: Orders,
}

/// What only the thread of the icon knows.
struct Line {
    orders: Orders,
    tell: Box<dyn Fn(Press)>,
    now: RefCell<Now>,
    /// Numbers Windows gives to messages with a name: the taskbar was started anew, and "come to the front".
    taskbar: u32,
    open: u32,
}

#[derive(Default)]
struct Now {
    menu: Vec<String>,
    stays: bool,
    shown: bool,
    words: Option<Words>,
}

/// A notification until somebody has seen it.
struct Words {
    title: String,
    text: String,
    /// When Windows got it; nothing while it waits for the next time.
    said: Option<Instant>,
    times: usize,
}

thread_local! {
    static LINE: RefCell<Option<Rc<Line>>> = const { RefCell::new(None) };
}

fn put<const N: usize>(text: &str, to: &mut [u16; N]) {
    let units = text.encode_utf16().take(N - 1);
    to.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
}

fn about(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: the icon is one of the program itself or of Windows and is never freed
    let icon = unsafe {
        let own = LoadIconW(GetModuleHandleW(null()), without_provenance(1));
        if own.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { own }
    };
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: SAID,
        hIcon: icon,
        hBalloonIcon: icon,
        dwInfoFlags: NIIF_USER | NIIF_LARGE_ICON,
        ..Default::default()
    };
    put("Sweep", &mut data.szTip);
    data
}

fn send(what: u32, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: the structure is whole and outlives the call
    unsafe { Shell_NotifyIconW(what, data) != 0 }
}

/// The window belongs to the thread that calls this, here and below.
fn say_again_in(minutes: u32, window: HWND) {
    // SAFETY: a plain timer without a function of its own; a second one with the same number takes the place of the first
    unsafe { SetTimer(window, AGAIN_TIMER, minutes * 60_000, None) };
}

fn never_mind(window: HWND) {
    // SAFETY: a timer that is not there does no harm
    unsafe { KillTimer(window, AGAIN_TIMER) };
}

impl Line {
    fn icon(&self, window: HWND, wanted: bool) {
        // Windows may call `answer` before the taskbar has replied, so nothing is held meanwhile
        if wanted != self.now.borrow().shown {
            let done = send(if wanted { NIM_ADD } else { NIM_DELETE }, &about(window));
            self.now.borrow_mut().shown = done && wanted;
        }
    }

    fn say(&self, window: HWND) {
        let mut data = about(window);
        {
            let mut now = self.now.borrow_mut();
            let Some(words) = &mut now.words else { return };
            put(&words.title, &mut data.szInfoTitle);
            put(&words.text, &mut data.szInfo);
            words.times += 1;
        }
        self.icon(window, true); // a busy taskbar takes seconds to answer
        self.note_the_time();
        data.uFlags |= NIF_INFO;
        say_again_in(SILENCE, window);
        if !send(NIM_MODIFY, &data) {
            self.note_the_time();
            self.quiet(window, false);
        }
    }

    fn note_the_time(&self) {
        if let Some(words) = &mut self.now.borrow_mut().words {
            words.said = Some(Instant::now());
        }
    }

    /// The notification has gone. Without a reason of its own the icon goes too.
    fn quiet(&self, window: HWND, pressed: bool) {
        let stays = {
            let mut now = self.now.borrow_mut();
            let unseen = |w: &Words| w.said.is_none_or(|said| said.elapsed() < UNSEEN);
            if let Some(words) = now.words.as_mut().filter(|w| !pressed && unseen(w)) {
                // Windows says so twice
                if words.said.take().is_some() {
                    say_again_in(AGAIN[(words.times - 1).min(AGAIN.len() - 1)], window);
                }
            } else {
                now.words = None;
                never_mind(window);
            }
            now.stays
        };
        self.icon(window, stays);
    }

    fn hush(&self, window: HWND) {
        never_mind(window);
        self.now.borrow_mut().words = None;
        let stays = self.now.borrow().stays;
        self.icon(window, stays);
    }

    fn follow_orders(&self, window: HWND) {
        loop {
            let order = self.orders.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
            match order {
                None => return,
                Some(Order::Menu(menu)) => self.now.borrow_mut().menu = menu,
                Some(Order::Say(title, text)) => {
                    self.now.borrow_mut().words = Some(Words { title, text, said: None, times: 0 });
                    self.say(window);
                }
                Some(Order::Hush) => self.hush(window),
                Some(Order::Stay(stays)) => {
                    self.now.borrow_mut().stays = stays;
                    self.icon(window, stays);
                }
            }
        }
    }

    /// Returns the chosen line. Windows runs the messages of this thread meanwhile.
    fn menu(&self, window: HWND) -> Option<usize> {
        let lines = self.now.borrow().menu.clone();
        // SAFETY: the menu belongs to this function, the texts outlive the calls, and the window is alive
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            for (n, line) in lines.iter().enumerate() {
                let kind = if line.is_empty() { MF_SEPARATOR } else { MF_STRING };
                AppendMenuW(menu, kind, n + 1, wide(line).as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            let mut at = POINT::default();
            GetCursorPos(&mut at);
            // Without these two the menu would not go away when something else is pressed
            SetForegroundWindow(window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, window, null());
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            chosen
        };
        usize::try_from(chosen).ok()?.checked_sub(1)
    }
}

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the values are the ones Windows has just given
    let usual = || unsafe { DefWindowProcW(window, message, w, l) };
    let Some(line) = LINE.with(|line| line.borrow().clone()) else { return usual() };
    match message {
        SAID => match (l & 0xffff) as u32 {
            PRESSED => {
                line.quiet(window, true);
                (line.tell)(Press::Notice);
            }
            GONE => line.quiet(window, false),
            WM_LBUTTONUP => (line.tell)(Press::Icon),
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                if let Some(n) = line.menu(window) {
                    (line.tell)(Press::Menu(n));
                }
            }
            _ => {}
        },
        ORDERS => line.follow_orders(window),
        WM_TIMER => {
            never_mind(window);
            line.say(window);
        }
        // An installer, or Windows itself on its way out
        WM_CLOSE => (line.tell)(Press::End),
        WM_ENDSESSION => {
            if w != 0 {
                (line.tell)(Press::End);
            }
        }
        _ if message == line.taskbar => {
            line.now.borrow_mut().shown = false;
            let stays = line.now.borrow().stays;
            line.icon(window, stays);
        }
        _ if message == line.open => (line.tell)(Press::Open(w)),
        _ => return usual(),
    }
    0
}

fn named(message: &str) -> u32 {
    // SAFETY: the name ends with a zero and outlives the call
    unsafe { RegisterWindowMessageW(wide(message).as_ptr()) }
}

const OPEN: &str = "Sweep, come to the front";

/// The window behind the icon and its messages, for as long as the program runs.
fn run(line: Line, class: &str, made: &Sender<io::Result<usize>>) {
    let class = wide(class);
    let names = [SAID, line.taskbar, line.open];
    LINE.with(|l| *l.borrow_mut() = Some(Rc::new(line)));
    // SAFETY: the strings and structures outlive the calls they are given to; the window belongs to this thread, which
    // also runs its messages
    unsafe {
        let module = GetModuleHandleW(null());
        let about = WNDCLASSW {
            lpfnWndProc: Some(answer),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&about);
        // Not a window for messages only: those are not told when the taskbar is started anew
        let window =
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), module, null());
        if let Err(e) = ok(i32::from(!window.is_null())) {
            let _ = made.send(Err(e));
            return;
        }
        // The taskbar has fewer rights than Sweep, and Windows would keep its messages back
        for message in names {
            ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, null_mut());
        }
        let _ = made.send(Ok(window.addr()));
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

impl Tray {
    /// `tell` is called in the thread of the icon.
    pub fn new(tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        Self::with(CLASS, tell)
    }

    /// Never shown: it only hears that an installer or Windows wants the program to close.
    pub fn only_ears(tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        Self::with(EARS, tell)
    }

    fn with(class: &'static str, tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        let orders = Orders::default();
        let (made, window) = channel();
        let theirs = Arc::clone(&orders);
        std::thread::Builder::new().name("tray".into()).spawn(move || {
            let now = RefCell::default();
            let line =
                Line { orders: theirs, tell: Box::new(tell), now, taskbar: named("TaskbarCreated"), open: named(OPEN) };
            run(line, class, &made);
        })?;
        let window = window.recv().map_err(io::Error::other)??;
        Ok(Self { window, orders })
    }

    fn order(&self, order: Order) {
        self.orders.lock().unwrap_or_else(PoisonError::into_inner).push_back(order);
        // SAFETY: a message to a window that is gone is refused and does no harm
        unsafe { PostMessageW(without_provenance_mut(self.window), ORDERS, 0, 0) };
    }

    /// The icon stays next to the clock, or comes only with a notification.
    pub fn stay(&self, stays: bool) {
        self.order(Order::Stay(stays));
    }

    /// A notification of Windows.
    pub fn say(&self, title: &str, text: &str) {
        self.order(Order::Say(title.into(), text.into()));
    }

    /// The user knows already: a notification that nobody could see is not repeated.
    pub fn hush(&self) {
        self.order(Order::Hush);
    }

    /// The first line is what a press on the icon does; an empty one draws a line.
    pub fn menu(&self, lines: Vec<String>) {
        self.order(Order::Menu(lines));
    }
}

impl Drop for Tray {
    /// Otherwise the icon stays there until the mouse comes over it.
    fn drop(&mut self) {
        send(NIM_DELETE, &about(without_provenance_mut(self.window)));
    }
}

/// Tell the Sweep that is open already to come to the front. `page` is a number that means something to it.
pub fn call_the_other(page: usize) -> bool {
    // SAFETY: the name ends with a zero and outlives the call, the rest are values
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        if window.is_null() {
            return false;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        // Only who was just started by the user may give this right away
        AllowSetForegroundWindow(process);
        PostMessageW(window, named(OPEN), page, 0) != 0
    }
}
