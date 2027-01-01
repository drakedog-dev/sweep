//! Pictures of the window without a screen: `sweep --shots FOLDER [--wall PICTURE] [--size 2] [--only NAME,NAME]`. CI looks at them on Windows, where the real fonts are.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use sweep_core::Lang;
use sweep_core::quarantine::Moved;

use crate::glass::{Fit, Glass, Pictures, Wall};
use crate::pc::{Done, Pc};
use crate::state::{self, App, Outcome, Tab};
use crate::words::Words;
use crate::{Main, Nav, Page, Theme, pages, setup};

pub struct Headless(pub Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(Rc::clone(&self.0) as _)
    }
}

/// `size` makes every picture that many times larger, `only` leaves out those whose names do not begin with it.
pub fn take(
    folder: &Path,
    wallpaper: Option<&Path>,
    size: f32,
    only: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(folder)?;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(Rc::clone(&window))))?;
    let ui = Main::new()?;
    let picture = wallpaper.map(image::open).transpose()?.map(|p| p.into_rgb8());
    let screen = ((1920.0 * size) as u32, (1200.0 * size) as u32);
    let walls = [false, true].map(|light| Wall::new(picture.as_ref(), screen, Fit::Fill, [24, 40, 72], light));
    ui.show()?;

    // There is no event loop here to pass on how wide the field turned out to be
    let field = Rc::new(Cell::new(0.0));
    let shot = |name: &str, (w, h): (u32, u32), scale: f32| -> Result<(), Box<dyn std::error::Error>> {
        if !only.is_empty() && !only.iter().any(|o| name.starts_with(o.as_str())) {
            return Ok(());
        }
        let scale = scale * size;
        let size = PhysicalSize::new((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(size);
        let folded = ui.global::<Nav>().get_folded();
        let glass = Glass::new(size.width as usize, size.height as usize, scale, folded);
        let at = ((screen.0 as i32 - size.width as i32) / 2, (screen.1 as i32 - size.height as i32) / 2);
        ui.set_glass(slint::Image::from_rgb8(glass.draw(
            &walls[usize::from(ui.global::<Theme>().get_light())],
            at,
            &mut Pictures::default(),
        )));
        slint::platform::update_timers_and_animations();
        // The width of the field is known after the first pass, and the cells follow it
        let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        for n in 0..4 {
            if n == 3 {
                std::thread::sleep(std::time::Duration::from_millis(230)); // until every cell has its colour
                slint::platform::update_timers_and_animations();
            }
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, size.width as usize);
            });
            slint::platform::update_timers_and_animations();
            state::with(|a| a.field_width(field.get()));
        }
        let raw: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        image::RgbImage::from_raw(size.width, size.height, raw)
            .ok_or("size")?
            .save(folder.join(format!("{name}.png")))?;
        Ok(())
    };

    let full = (1220, 800);
    for lang in [Lang::Ru, Lang::En] {
        App::start(&ui, Pc::Demo { slow: false }, lang);
        setup(&ui);
        let width = Rc::clone(&field);
        ui.global::<Page>().on_field_width(move |w| width.set(w));
        pages::frame(Words(lang), &ui);
        let tag = if lang == Lang::Ru { "ru" } else { "en" };
        let show = |tab: Tab, chosen: usize| {
            state::with(|a| {
                (a.tab, a.chosen) = (tab, chosen);
                a.show();
            });
        };
        show(Tab::Overview, 0);
        shot(&format!("{tag}-start"), full, 1.0)?;
        state::with(App::ask_for_terms);
        shot(&format!("{tag}-terms"), full, 1.0)?;
        state::with(|a| a.answer(true));
        state::with(|a| {
            a.look_now();
            a.market_now();
        });
        for (name, tab, chosen) in [("overview", Tab::Overview, 0), ("junk", Tab::Junk, 6), ("drives", Tab::Drives, 1)]
        {
            show(tab, chosen);
            shot(&format!("{tag}-{name}"), full, 1.0)?;
            shot(&format!("{tag}-{name}-small"), (900, 600), 1.0)?;
        }
        // Not every drive is looked through, and the overview says so; then a PC with many drives
        state::with(|a| a.switch_drive('D'));
        show(Tab::Drives, 1);
        shot(&format!("{tag}-drives-one"), full, 1.0)?;
        shot(&format!("{tag}-drives-one-small"), (900, 600), 1.0)?;
        show(Tab::Overview, 0);
        shot(&format!("{tag}-overview-one-drive"), full, 1.0)?;
        state::with(|a| a.switch_drive('C'));
        show(Tab::Drives, 0);
        shot(&format!("{tag}-drives-none"), full, 1.0)?;
        state::with(|a| ['C', 'D'].map(|l| a.switch_drive(l)));
        state::with(|a| a.many_drives(5));
        show(Tab::Drives, 1);
        shot(&format!("{tag}-drives-many"), full, 1.0)?;
        shot(&format!("{tag}-drives-many-small"), (900, 600), 1.0)?;
        state::with(|a| (a.tab, a.chosen) = (Tab::Space, 0));
        state::with(|a| a.space_now('C', &[], false));
        shot(&format!("{tag}-space-many"), (900, 600), 1.0)?;
        state::with(|a| a.many_drives(0));
        // What takes the room: while it looks, in a folder, the largest files, a low window
        state::with(|a| a.tab = Tab::Space);
        state::with(App::space_half);
        shot(&format!("{tag}-space-looking"), full, 1.0)?;
        state::with(|a| a.space_now('C', &[2], false));
        shot(&format!("{tag}-space-folder"), full, 1.0)?;
        state::with(|a| a.space_now('D', &[], false));
        shot(&format!("{tag}-space-drive"), full, 1.0)?;
        state::with(|a| a.space_now('C', &[], true));
        shot(&format!("{tag}-space-files"), full, 1.0)?;
        state::with(|a| a.space_now('C', &[], false));
        // Every page but the three above, so a new one cannot be forgotten
        for (tab, _) in state::TABS.into_iter().skip(3) {
            state::with(|a| a.pc.read(tab).map(|r| a.take(r)));
            show(tab, usize::from(tab == Tab::Privacy));
            shot(&format!("{tag}-{tab:?}").to_lowercase(), full, 1.0)?;
            shot(&format!("{tag}-{tab:?}-small").to_lowercase(), (900, 600), 1.0)?;
        }
        // The sections that go through several states
        for (name, tab, set) in [
            (
                "programs-several",
                Tab::Programs,
                (|a| [0, 2, 5].map(|n| a.tick_program(n)).into_iter().collect()) as fn(&mut App),
            ),
            ("removal-ask", Tab::Programs, |a| a.removal_now(&["Steam", "Discord", "Zoom Workplace"], 0)),
            ("removal-ready", Tab::Programs, |a| a.removal_now(&["Steam", "Discord", "Zoom Workplace"], 2)),
            ("removal-going", Tab::Programs, |a| a.removal_now(&["Steam", "Discord", "Zoom Workplace"], 1)),
            ("removal-stuck", Tab::Programs, |a| a.removal_now(&["Discord"], 1)),
            ("removal-game", Tab::Programs, |a| a.removal_now(&["Portal 2"], 1)),
            ("removal-saves", Tab::Programs, |a| a.removal_now(&["Portal 2"], 3)),
            ("removal-choice", Tab::Programs, |a| a.removal_now(&["Steam", "Discord", "Zoom Workplace"], 3)),
            ("removal-over", Tab::Programs, |a| a.removal_now(&["Steam", "Discord", "Zoom Workplace"], 5)),
            ("updates-ticked", Tab::Updates, |a| [0, 2].map(|n| a.tick_update(n)).into_iter().collect()),
            ("updates-store", Tab::Updates, |a| a.pick(5)),
            ("updates-author", Tab::Updates, |a| a.pick(6)),
            ("queue", Tab::Updates, |a| a.queue_now(false)),
            ("queue-over", Tab::Updates, |a| a.queue_now(true)),
            ("about", Tab::Settings, |a| a.pick(crate::own::ABOUT)),
            ("install-ticked", Tab::Install, |a| a.act("preset-games")),
            ("install-search", Tab::Install, |a| a.searched("note".into())),
        ] {
            show(tab, 0);
            state::with(set);
            shot(&format!("{tag}-{name}"), full, 1.0)?;
            shot(&format!("{tag}-{name}-small"), (900, 600), 1.0)?;
        }
        // The files behind a row
        for (name, tab, chosen, ticks) in [
            ("files-junk", Tab::Junk, 0, &[][..]),
            ("files-drive", Tab::Drives, 1, &[]),
            ("files-session", Tab::Quarantine, 0, &[0, 1]),
            ("files-kept", Tab::Settings, 9, &[]),
        ] {
            show(tab, chosen);
            state::with(|a| {
                a.settings.keep = vec![r"D:\Projects".into(), r"D:\Photos".into()];
                a.peek_now(ticks);
            });
            shot(&format!("{tag}-{name}"), full, 1.0)?;
            shot(&format!("{tag}-{name}-small"), (900, 600), 1.0)?;
            state::with(App::peek_close);
        }
        shot(&format!("{tag}-settings-kept"), full, 1.0)?;
        state::with(|a| a.settings.keep.clear());
        ui.global::<Nav>().set_folded(true);
        show(Tab::Overview, 0);
        shot(&format!("{tag}-folded"), full, 1.0)?;
        ui.global::<Nav>().set_folded(false);
        state::with(|a| a.map_point(1, false));
        shot(&format!("{tag}-pointed"), full, 1.0)?;
        state::with(|a| {
            a.map_point(-1, false);
            a.set_map(true);
        });
        shot(&format!("{tag}-grid"), full, 1.0)?;
        state::with(|a| {
            a.set_map(false);
            a.find_open();
        });
        shot(&format!("{tag}-find"), full, 1.0)?;
        state::with(App::find_close);
        show(Tab::Settings, 0);
        state::with(crate::own::show_one);
        shot(&format!("{tag}-new-version"), full, 1.0)?;
        shot(&format!("{tag}-new-version-small"), (900, 600), 1.0)?;
        state::with(|a| a.own = Default::default());
        show(Tab::Settings, crate::own::ABOUT);
        shot(&format!("{tag}-news"), full, 1.0)?;
        shot(&format!("{tag}-news-small"), (900, 600), 1.0)?;
        show(Tab::Settings, 8);
        shot(&format!("{tag}-close"), full, 1.0)?;
        state::with(App::ask_about_corner);
        shot(&format!("{tag}-close-ask"), full, 1.0)?;
        state::with(App::no_answer);
        ui.global::<Theme>().set_light(true);
        for (name, tab, chosen) in [
            ("overview", Tab::Overview, 0),
            ("junk", Tab::Junk, 6),
            ("space", Tab::Space, 1),
            ("programs", Tab::Programs, 3),
            ("updates", Tab::Updates, 1),
            ("privacy", Tab::Privacy, 1),
            ("settings", Tab::Settings, 2),
        ] {
            show(tab, chosen);
            shot(&format!("{tag}-{name}-light"), full, 1.0)?;
        }
        ui.global::<Theme>().set_light(false);
        show(Tab::Overview, 0);
        shot(&format!("{tag}-overview-150"), full, 1.5)?;
        shot(&format!("{tag}-overview-low"), (900, 540), 1.0)?;
        state::with(|a| {
            a.act("clean");
            a.still(0.45);
        });
        shot(&format!("{tag}-cleaning"), full, 1.0)?;
        let done = Done {
            session: "demo".into(),
            moved: Moved { bytes: 8_300_000_000, items: 14_231, skipped: 3, no_room: 0 },
            ..Done::default()
        };
        state::with(|a| {
            a.busy = None;
            a.cleaned(Tab::Overview, &[], done);
        });
        shot(&format!("{tag}-stored"), full, 1.0)?;
        state::with(|a| a.act("free"));
        shot(&format!("{tag}-ask"), full, 1.0)?;
        state::with(|a| {
            a.answer(false);
            a.outcome = Some((Tab::Overview, Outcome::Freed { bytes: 8_300_000_000 }));
            a.show();
        });
        shot(&format!("{tag}-freed"), full, 1.0)?;
    }
    Ok(())
}
