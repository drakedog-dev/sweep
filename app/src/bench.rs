//! How long the window needs for what the user feels: `sweep --bench FILE`. No screen, the same drawing code.

use std::fmt::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use sweep_core::Lang;

use crate::glass::{Fit, Glass, Pictures, Wall};
use crate::pc::Pc;
use crate::shots::Headless;
use crate::state::{self, App, Tab};
use crate::{Main, setup};

/// Middle of several tries, in milliseconds.
fn time(mut f: impl FnMut()) -> f64 {
    let mut all: Vec<f64> = (0..15)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

pub fn run(file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    slint::platform::set_platform(Box::new(Headless(Rc::clone(&window))))?;
    let ui = Main::new()?;
    App::start(&ui, Pc::Demo { slow: false }, Lang::Ru);
    setup(&ui);
    ui.show()?;
    let picture =
        image::RgbImage::from_fn(3840, 2160, |x, y| image::Rgb([(x / 15) as u8, (y / 9) as u8, ((x + y) / 24) as u8]));
    let mut out = String::new();
    let t = Instant::now();
    let wall = Wall::new(Some(&picture), (2560, 1440), Fit::Fill, [0; 3], false);
    writeln!(out, "prepare a 4K wallpaper {:.1} ms", t.elapsed().as_secs_f64() * 1000.0)?;
    writeln!(
        out,
        "{:<22}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}",
        "ms", "lens", "glass", "paint", "page", "hover", "row", "tick", "eraser"
    )?;
    for (w, h, scale) in
        [(1220, 800, 1.0), (1220, 800, 1.5), (1920, 1040, 1.0), (2560, 1400, 1.0), (2560, 1400, 1.5), (3840, 2100, 2.0)]
    {
        // The first is the window as it opens, the others are maximised
        let k = if w == 1220 { scale } else { 1.0 };
        let size = PhysicalSize::new((w as f32 * k) as u32, (h as f32 * k) as u32);
        let mut pixels = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(size);
        let mut frame = || {
            slint::platform::update_timers_and_animations();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, size.width as usize);
            });
        };
        let (gw, gh) = (size.width as usize, size.height as usize);
        let lens = time(|| drop(Glass::new(gw, gh, scale, false)));
        let glass = Glass::new(gw, gh, scale, false);
        let (mut x, mut used) = (0, Pictures::default());
        let draw = time(|| {
            x += 1;
            drop(glass.draw(&wall, (x, 40), &mut used));
        });
        ui.set_glass(slint::Image::from_rgb8(glass.draw(&wall, (0, 0), &mut used)));
        state::with(|a| {
            a.look_now();
            a.tab = Tab::Overview;
            a.show();
        });
        frame();
        frame();
        let paint = time(|| {
            window.request_redraw();
            ui.set_glass(slint::Image::from_rgb8(glass.draw(&wall, (0, 0), &mut used)));
            frame();
        }) - draw;
        let mut n = 0;
        let page = time(|| {
            n += 1;
            state::with(|a| {
                a.tab = if n % 2 == 0 { Tab::Junk } else { Tab::Privacy };
                a.show();
            });
            frame();
        });
        let point =
            |x: f32, y: f32| window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
        let hover = time(|| {
            n += 1;
            point(100.0, if n % 2 == 0 { 208.0 } else { 244.0 });
            frame();
        });
        state::with(|a| {
            a.tab = Tab::Junk;
            a.show();
        });
        frame();
        let row = time(|| {
            n += 1;
            point(500.0, if n % 2 == 0 { 328.0 } else { 366.0 });
            frame();
        });
        let tick = time(|| {
            let position = LogicalPosition::new(284.0, 328.0);
            for e in [
                WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
                WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
            ] {
                window.dispatch_event(e);
            }
            frame();
        });
        state::with(|a| {
            a.tab = Tab::Overview;
            a.look_now();
            a.show();
        });
        frame();
        state::with(|a| a.act("clean"));
        let mut share = 0.3;
        let eraser = time(|| {
            share += 0.01;
            state::with(|a| a.still(share));
            frame();
        });
        state::with(|a| a.busy = None);
        let name = format!("{} x {} at {} %", size.width, size.height, scale * 100.0);
        writeln!(
            out,
            "{name:<22}{lens:>8.1}{draw:>8.1}{paint:>8.1}{page:>8.1}{hover:>8.1}{row:>8.1}{tick:>8.1}{eraser:>8.1}"
        )?;
    }
    std::fs::write(file, &out)?;
    print!("{out}");
    Ok(())
}
