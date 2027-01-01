//! Sweep's window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;
mod glass;
mod icons;
mod installed;
mod lists;
mod market;
mod more;
mod overview;
mod own;
mod pages;
mod pc;
mod peek;
mod relief;
mod shots;
mod space;
mod state;
mod tray;
mod wall;
mod watch;
mod win;
mod wipe;
mod words;

#[allow(clippy::all, clippy::undocumented_unsafe_blocks)]
mod ui {
    slint::include_modules!();
}

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use sweep_core::host::ThisPc;
use sweep_core::{Ctx, automatic, guard, sys, tuning};
use ui::{
    Act, Ask, Block, Cell, Column, DriveBox, Fact, Finder, Inner, Main, Mark, Nav, Note, Overview, Page, Pair, Row,
    Run, Section, Share, Tab, Theme, Tile, Toggle, Tool,
};

use crate::pc::Pc;
use crate::state::App;
use crate::words::Words;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if let Some(folder) = value("--shots") {
        let size = value("--size").and_then(|v| v.to_str()?.parse().ok()).unwrap_or(1.0);
        let only = value("--only").map(|v| v.to_string_lossy().split(',').map(String::from).collect::<Vec<_>>());
        return match shots::take(&folder, value("--wall").as_deref(), size, &only.unwrap_or_default()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("no screenshots: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(file) = value("--bench") {
        return if bench::run(&file).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if let Some(folder) = value(sweep_core::winget::user::HELPER) {
        return if sweep_core::winget::user::helper(&folder).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if let Some(quiet) = args.iter().find(|a| [guard::LOOK, tuning::AUTO].contains(&a.as_str())) {
        return without_a_window(quiet);
    }
    let demo = args.iter().any(|a| a == "--demo");
    let pc = if demo { Ok(Pc::Demo { slow: true }) } else { Pc::this() };
    // Made-up figures must never stand in for the real ones
    let pc = match pc {
        Ok(pc) => pc,
        Err(e) => {
            win::complain(&format!(
                "Sweep не может открыть свою папку с данными.\nSweep cannot open its data folder.\n\n{e}"
            ));
            return ExitCode::FAILURE;
        }
    };
    let log = pc.clone();
    let page = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).cloned();
    if !demo && win::is_open_already(tray::number_of(page.as_deref())) {
        return ExitCode::SUCCESS;
    }
    match run(pc, page) {
        Ok(()) => win::end(),
        Err(e) => {
            log.log(&format!("the window did not open: {e}"));
            win::complain(&format!("Окно Sweep не открылось.\nSweep's window did not open.\n\n{e}"));
            ExitCode::FAILURE
        }
    }
}

/// What the scheduled tasks start: a look for what Windows has brought back, or the weekly cleaning.
fn without_a_window(what: &str) -> ExitCode {
    let Ok(ctx) = Ctx::system() else { return ExitCode::FAILURE };
    let reg = sys::registry();
    {
        let _ears = sys::Tray::only_ears(|press| {
            if press == sys::Press::End {
                win::end();
            }
        });
        automatic::wait_for_the_screen(&ctx);
    }
    if what == tuning::AUTO {
        automatic::clean(&ctx, &reg);
        return ExitCode::SUCCESS;
    }
    if let Some(notice) = automatic::watch(&ctx, &reg, &ThisPc::new(&ctx)) {
        match sys::notice(notice.title, &notice.text, 25) {
            Ok(true) => {
                let sweep = std::env::current_exe()
                    .map(|exe| std::process::Command::new(exe).args(["--page", "guard"]).spawn());
                if let Ok(Err(e)) | Err(e) = sweep {
                    ctx.log(&format!("guard: the window did not open: {e}"));
                }
            }
            Ok(false) => {}
            Err(e) => ctx.log(&format!("guard: no notification: {e}")),
        }
    }
    ExitCode::SUCCESS
}

/// `page` opens at once instead of the overview.
fn run(pc: Pc, page: Option<String>) -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(win::attributes)
        .select()?;
    let ui = Main::new()?;
    let light = App::is_light(&pc.settings());
    ui.global::<Theme>().set_light(light);
    let folded = App::is_folded(&pc.settings());
    ui.global::<Nav>().set_folded(folded);
    let lang = state::language(&pc.settings().lang, sweep_core::sys::ui_language());
    pages::frame(Words(lang), &ui);
    let size = App::window_size(&pc.settings());
    let measured = pc.clone();
    App::start(&ui, pc, lang);
    setup(&ui);
    wall::follow(&ui, light, folded);

    let weak = ui.as_weak();
    ui.on_theme(move || {
        if let (Some(ui), Some(light)) = (weak.upgrade(), state::with(App::switch_glass)) {
            wall::set_light(&ui, light);
            state::with(App::show);
        }
    });

    let weak = ui.as_weak();
    ui.global::<Nav>().on_fold(move || {
        if let (Some(ui), Some(folded)) = (weak.upgrade(), state::with(App::fold)) {
            ui.global::<Nav>().set_folded(folded);
            wall::set_folded(&ui, folded);
        }
    });

    let weak = ui.as_weak();
    ui.on_minimise(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let weak = ui.as_weak();
    ui.on_maximise(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_maximized(!ui.window().is_maximized());
        }
    });
    ui.on_leave(|| {
        state::with(App::cross);
    });
    // Alt+F4, an installer that needs the file, and Windows itself when it shuts down: they mean it
    ui.window().on_close_requested(|| {
        if state::with(App::leave).is_none() {
            state::later(App::leave);
        }
        slint::CloseRequestResponse::KeepWindowShown
    });

    let (w, h, maximised) = size.unwrap_or((1220, 800, false));
    let (w, h) = place(w as f32, h as f32, win::work_area(), |at| ui.window().set_position(at));
    ui.window().set_size(slint::LogicalSize::new(w, h));
    ui.window().set_maximized(maximised);
    ui.show()?;
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().with_winit_window(|w| {
                win::dress(w, light);
                wall::check(w);
            });
        }
        state::with(|a| {
            let (pc, purge) = (a.pc.clone(), a.settings.auto_purge);
            std::thread::spawn(move || pc.tidy_up(purge));
            a.start_corner();
            if a.needs_terms() {
                a.ask_for_terms();
            }
            a.look();
            a.glance_at_guard();
            a.read(state::Tab::Programs);
            if let Some(page) = page {
                a.go(&page);
            }
            a.tell_what_is_new();
            a.ask_for_new_version(true);
            let updates = &a.settings.prog_updates;
            if updates.auto && sweep_core::settings::is_older(&updates.last_check, 24) {
                a.check_updates();
            }
        });
    });
    state::watch_load(measured);
    let end = slint::run_event_loop_until_quit();
    // The icon next to the clock goes with the window
    state::with(|a| a.corner = Default::default());
    end
}

/// The size in which the window opens: as it was, but never larger than the screen, and in the middle of it. A laptop with
/// a scale of 150 % has room for 1280 x 672 only.
fn place(w: f32, h: f32, screen: Option<([f32; 4], f32)>, to: impl FnOnce(slint::PhysicalPosition)) -> (f32, f32) {
    let Some(([left, top, width, height], scale)) = screen else { return (w.max(900.0), h.max(540.0)) };
    let fit = |size: f32, room: f32, least: f32| size.min(room / scale - 16.0).max(least);
    let (w, h) = (fit(w, width, 900.0), fit(h, height, 540.0));
    let middle = |from: f32, room: f32, size: f32| (from + ((room - size * scale) / 2.0).max(0.0)) as i32;
    to(slint::PhysicalPosition::new(middle(left, width, w), middle(top, height, h)));
    (w, h)
}

/// What every press leads to.
fn setup(ui: &Main) {
    let page = ui.global::<Page>();
    page.on_drive(|id| {
        state::with(|a| id.chars().next().map(|letter| a.switch_drive(letter)));
    });
    page.on_tool(|id| {
        state::with(|a| a.act(&id));
    });
    page.on_act(|id| {
        state::with(|a| a.act(&id));
    });
    page.on_tick(|n| {
        state::with(|a| a.tick(n as usize));
    });
    page.on_flip(|n| {
        state::with(|a| a.flip(n as usize));
    });
    page.on_run(|n| {
        state::with(|a| a.choose_run(n as usize));
    });
    page.on_pick(|n| {
        state::with(|a| a.pick(n as usize));
    });
    page.on_link(|n, _| {
        state::with(|a| a.press_link(n as usize));
    });
    page.on_bin(|n| {
        state::with(|a| {
            a.bin(n as usize);
            a.show();
        });
    });
    // A cell stands for the row with the same number
    page.on_cell(|n| {
        state::with(|a| a.pick(n as usize));
    });
    page.on_open(|n| {
        state::with(|a| a.open(n as usize));
    });
    page.on_block(|n| {
        state::with(|a| a.choose_group(n as usize));
    });
    page.on_sort(|n| {
        state::with(|a| a.sort(n as usize));
    });
    page.on_toggle(|n| {
        state::with(|a| a.toggle_guard(n as usize));
    });
    page.on_key(|key| {
        state::with(|a| a.key(&key));
    });
    page.on_searched(|text| {
        state::with(|a| a.searched(text.into()));
    });
    page.on_search_enter(|| {
        state::with(App::search_enter);
    });
    page.on_field_width(|w| state::later(move |a| a.field_width(w)));
    page.on_tab(|id| {
        state::with(|a| a.go(&id));
    });
    let view = ui.global::<Overview>();
    // Told while the window is being laid out, when the state may be in use
    view.on_map_size(|| {
        if state::with(App::map_room).is_none() {
            state::later(App::map_room);
        }
    });
    view.on_map_move(|x, y| {
        state::with(|a| {
            let share = a.map_under(x, y);
            a.map_point(share, true);
        });
    });
    view.on_map_leave(|| {
        state::with(|a| a.map_unpoint(None));
    });
    view.on_unpoint(|n| {
        state::with(|a| a.map_unpoint(Some(n)));
    });
    view.on_map_press(|x, y| {
        state::with(|a| {
            let share = a.map_under(x, y);
            if share >= 0 {
                a.open_share(share as usize);
            }
        });
    });
    view.on_point(|n| {
        state::with(|a| a.map_point(n, false));
    });
    view.on_tick(|n| {
        state::with(|a| a.tick_share(n as usize));
    });
    view.on_open(|n| {
        state::with(|a| a.open_share(n as usize));
    });
    view.on_every(|| {
        state::with(App::every_share);
    });
    view.on_note(|id| {
        state::with(|a| a.go(&id));
    });
    view.on_view(|flat| {
        state::with(|a| a.set_map(flat));
    });
    let finder = ui.global::<Finder>();
    finder.on_open(|| {
        state::with(App::find_open);
    });
    finder.on_close(|| {
        state::with(App::find_close);
    });
    finder.on_edited(|text| {
        state::with(|a| a.find(&text));
    });
    finder.on_go(|n| {
        state::with(|a| a.find_go(n as usize));
    });
    finder.on_move(|by| {
        state::with(|a| a.find_move(by));
    });
    ui.global::<Nav>().on_go(|id| {
        state::with(|a| a.go(&id));
    });
    ui.global::<Ask>().on_switch(|| {
        state::with(App::other_language);
    });
    ui.global::<Ask>().on_answer(|yes| {
        state::with(|a| a.answer(yes));
    });
    ui.global::<Ask>().on_none(|| {
        state::with(App::no_answer);
    });
}

#[cfg(test)]
mod tests {
    use super::place;

    /// Letters packed for the web are passed over without a word, and Windows shows its own in their place
    #[test]
    fn the_letters_are_plain_truetype() {
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts");
        let cuts = std::fs::read_dir(fonts).unwrap().filter_map(|f| f.ok().map(|f| f.path()));
        let cuts: Vec<_> = cuts.filter(|f| f.extension().is_some_and(|e| e == "ttf")).collect();
        assert_eq!(cuts.len(), 4);
        for cut in cuts {
            assert!(std::fs::read(&cut).unwrap().starts_with(&[0, 1, 0, 0]), "{}", cut.display());
        }
    }

    #[test]
    fn the_window_opens_inside_the_screen() {
        let mut at = slint::PhysicalPosition::default();
        let mut open = |w, h, screen| (place(w, h, screen, |p| at = p), (at.x, at.y));
        assert_eq!(open(1220.0, 800.0, Some(([0.0, 0.0, 1920.0, 1032.0], 1.0))), ((1220.0, 800.0), (350, 116)));
        // A laptop at 150 %, and one that is smaller than the smallest window
        assert_eq!(open(1220.0, 800.0, Some(([0.0, 0.0, 1920.0, 1008.0], 1.5))).0, (1220.0, 656.0));
        assert_eq!(open(1220.0, 800.0, Some(([0.0, 40.0, 1024.0, 560.0], 1.25))), ((900.0, 540.0), (0, 40)));
        assert_eq!(open(100.0, 100.0, None).0, (900.0, 540.0));
    }
}
