//! Finds the picture of the desktop and keeps the glass in step with the window.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::window::Window;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Weak};

use crate::glass::{Fit, Glass, Pictures, Wall};
use crate::{Main, Theme};

/// What Windows shows on one screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desk {
    /// The first of these that can be read is the picture.
    pub pictures: Vec<PathBuf>,
    /// When and how large: Windows writes a new picture under the old name.
    pub stamp: Vec<Option<(SystemTime, u64)>>,
    pub fit: Fit,
    pub behind: [u8; 3],
    pub screen: (u32, u32),
    pub light: bool,
}

impl Desk {
    pub fn new(pictures: Vec<PathBuf>, fit: Fit, behind: [u8; 3], screen: (u32, u32)) -> Self {
        let stamp = |p: &PathBuf| std::fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        Self { stamp: pictures.iter().map(stamp).collect(), pictures, fit, behind, screen, light: false }
    }

    /// Slow: reads the picture and prepares it. Not for the thread of the window.
    fn prepare(&self) -> Wall {
        let read = |p: &PathBuf| {
            let reader = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?;
            Some(reader.decode().ok()?.into_rgb8())
        };
        Wall::new(self.pictures.iter().find_map(read).as_ref(), self.screen, self.fit, self.behind, self.light)
    }
}

/// The glass of the window as it is now.
struct View {
    ui: Weak<Main>,
    light: bool,
    wall: Arc<Wall>,
    desk: Option<Desk>,
    glass: Option<Glass>,
    folded: bool,
    pictures: Pictures,
    /// Corner of the window on its screen, as last drawn.
    at: Option<(i32, i32)>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

/// From now on the glass follows the window and the desktop.
pub fn follow(ui: &Main, light: bool, folded: bool) {
    let wall = Arc::new(Wall::plain([26, 26, 30], light));
    let view = View {
        ui: ui.as_weak(),
        light,
        wall,
        desk: None,
        glass: None,
        folded,
        pictures: Pictures::default(),
        at: None,
    };
    VIEW.with(|v| *v.borrow_mut() = Some(view));
    ui.window().on_winit_window_event(|window, event| {
        match event {
            // A mouse reports up to a thousand moves a second. Windows asks for a picture only once it has nothing else
            // to say, so the glass is made there, once for every frame and for the newest place
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                window.with_winit_window(Window::request_redraw);
            }
            WindowEvent::RedrawRequested => {
                window.with_winit_window(|w| redraw(w, false));
            }
            WindowEvent::Focused(true) => {
                window.with_winit_window(check);
            }
            _ => {}
        }
        EventResult::Propagate
    });
    // The picture changes by itself when Windows shows a slide show
    let weak = ui.as_weak();
    let timer = Rc::new(slint::Timer::default());
    let keep = Rc::clone(&timer);
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(5), move || {
        let _ = &keep;
        let is_seen = |ui: &Main| !ui.window().is_minimized() && !crate::tray::HIDDEN.load(Ordering::Relaxed);
        if let Some(ui) = weak.upgrade().filter(is_seen) {
            ui.window().with_winit_window(check);
        }
    });
}

/// Dark or light glass. The colours of the interface change together with the glass, once it is ready.
pub fn set_light(ui: &Main, light: bool) {
    VIEW.with(|v| {
        if let Some(v) = v.borrow_mut().as_mut() {
            v.light = light;
        }
    });
    ui.window().with_winit_window(check);
    // If a look for the old glass was still going on, this one comes after it
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(400), move || {
        if let Some(ui) = weak.upgrade().filter(|ui| ui.global::<Theme>().get_light() != light) {
            ui.window().with_winit_window(check);
        }
    });
}

/// The menu is folded or not: the page begins somewhere else.
pub fn set_folded(ui: &Main, folded: bool) {
    VIEW.with(|v| {
        if let Some(v) = v.borrow_mut().as_mut() {
            v.folded = folded;
        }
    });
    ui.window().with_winit_window(|w| redraw(w, true));
}

/// Look whether the desktop has another picture now, or the window is on another screen. Asking Windows takes a while,
/// sometimes a long one, so the window does not wait for it.
pub fn check(window: &Window) {
    static ASKING: AtomicBool = AtomicBool::new(false);
    let Some(monitor) = window.current_monitor() else { return };
    let known = VIEW.with(|v| v.borrow().as_ref().map(|v| (v.desk.clone(), v.light)));
    let Some((known, light)) = known else { return };
    if ASKING.swap(true, Ordering::Relaxed) {
        return;
    }
    let (at, size) = (monitor.position(), monitor.size());
    std::thread::spawn(move || {
        let mut desk = desk_of((at.x, at.y), (size.width, size.height));
        desk.light = light;
        let new = known.as_ref() != Some(&desk);
        let wall = new.then(|| Arc::new(desk.prepare()));
        ASKING.store(false, Ordering::Relaxed);
        let Some(wall) = wall else { return };
        let _ = slint::invoke_from_event_loop(move || {
            let ui = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                let v = v.as_mut()?;
                if v.light != light {
                    return None; // switched meanwhile, the next look has the right one
                }
                (v.wall, v.desk) = (wall, Some(desk));
                v.ui.upgrade()
            });
            if let Some(ui) = ui {
                ui.global::<Theme>().set_light(light);
                ui.window().with_winit_window(|w| {
                    crate::win::dress(w, light);
                    redraw(w, true);
                });
                // The map has its own colours for black and white
                crate::state::with(crate::state::App::show);
            }
        });
    });
}

/// Draw the glass anew if the window has moved or changed its size.
fn redraw(window: &Window, always: bool) {
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 || window.is_minimized() == Some(true) {
        return;
    }
    let corner = window.inner_position().map(|p| (p.x, p.y)).unwrap_or_default();
    let screen = window.current_monitor().map(|m| (m.position().x, m.position().y)).unwrap_or_default();
    let at = (corner.0 - screen.0, corner.1 - screen.1);
    let (w, h, scale) = (size.width as usize, size.height as usize, window.scale_factor() as f32);
    let picture = VIEW.with(|v| {
        let mut v = v.try_borrow_mut().ok()?;
        let v = v.as_mut()?;
        if !v.glass.as_ref().is_some_and(|g| g.fits(w, h, scale, v.folded)) {
            v.glass = Some(Glass::new(w, h, scale, v.folded));
            v.at = None;
        }
        if v.at == Some(at) && !always {
            return None;
        }
        v.at = Some(at);
        let glass = v.glass.as_ref()?;
        Some((v.ui.upgrade()?, glass.draw(&v.wall, at, &mut v.pictures)))
    });
    if let Some((ui, picture)) = picture {
        ui.set_glass(slint::Image::from_rgb8(picture));
    }
}

/// The desktop of the screen whose corner is at `at`.
#[cfg(not(windows))]
fn desk_of(_at: (i32, i32), screen: (u32, u32)) -> Desk {
    let pictures = std::env::var_os("SWEEP_WALL").map(PathBuf::from).into_iter().collect();
    Desk::new(pictures, Fit::Fill, [24, 40, 72], screen)
}

#[cfg(windows)]
fn desk_of(at: (i32, i32), screen: (u32, u32)) -> Desk {
    // The copy Windows itself makes of the picture: it is there when the original is gone or of an unusual kind
    let themes = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Themes"));
    let copies = themes.iter().flat_map(|t| [t.join("Transcoded_000"), t.join("TranscodedWallpaper")]);
    match desktop::ask(at) {
        Ok((picture, fit, behind)) => {
            // No name means that the desktop has only a colour
            let pictures = picture.map(|p| std::iter::once(p).chain(copies).collect()).unwrap_or_default();
            Desk::new(pictures, fit, behind, screen)
        }
        Err(_) => Desk::new(copies.collect(), Fit::Fill, [26, 26, 30], screen),
    }
}

#[cfg(windows)]
mod desktop {
    use std::path::PathBuf;

    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FIT, DWPOS_STRETCH, DWPOS_TILE, DesktopWallpaper,
        IDesktopWallpaper,
    };
    use windows::core::PWSTR;

    use crate::glass::Fit;

    /// Text that Windows has allocated for us.
    fn take(s: PWSTR) -> String {
        if s.is_null() {
            return String::new();
        }
        // SAFETY: Windows returned a string that ends with a zero, and it is ours to free
        unsafe {
            let text = s.to_string().unwrap_or_default();
            CoTaskMemFree(Some(s.0.cast_const().cast()));
            text
        }
    }

    fn fit(p: DESKTOP_WALLPAPER_POSITION) -> Fit {
        match p {
            DWPOS_CENTER => Fit::Center,
            DWPOS_TILE => Fit::Tile,
            DWPOS_STRETCH => Fit::Stretch,
            DWPOS_FIT => Fit::Inside,
            _ => Fit::Fill,
        }
    }

    /// The picture, how it is laid out, and the colour around it, for the screen with its corner at `at`.
    pub fn ask(at: (i32, i32)) -> windows::core::Result<(Option<PathBuf>, Fit, [u8; 3])> {
        // SAFETY: COM may be set up in a thread more than once; every pointer comes from Windows and lives as long as used
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let desk: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            let mut screen = PWSTR::null();
            for n in 0..desk.GetMonitorDevicePathCount()? {
                let id = desk.GetMonitorDevicePathAt(n)?;
                let here = desk.GetMonitorRECT(id).is_ok_and(|r| (r.left, r.top) == at);
                if here || screen.is_null() {
                    let _ = take(std::mem::replace(&mut screen, id));
                } else {
                    let _ = take(id);
                }
                if here {
                    break;
                }
            }
            let picture = desk.GetWallpaper(screen).map(take);
            let _ = take(screen);
            let colour = desk.GetBackgroundColor().map(|c| c.0.to_le_bytes()).unwrap_or_default();
            let picture = Some(picture?).filter(|p| !p.is_empty()).map(PathBuf::from);
            Ok((picture, fit(desk.GetPosition()?), [colour[0], colour[1], colour[2]]))
        }
    }
}
