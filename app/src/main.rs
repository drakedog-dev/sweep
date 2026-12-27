//! Sweep's window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;
mod glass;
mod icons;
mod installed;
mod lists;
mod market;
mod more;
mod own;
mod pages;
mod pc;
mod shots;
mod state;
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
use ui::{Act, Ask, Block, Cell, Column, Main, Mark, Nav, Page, Pair, Row, Run, Section, Theme, Toggle, Tool};

use crate::pc::Pc;
use crate::state::App;
use crate::words::Words;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if let Some(folder) = value("--shots") {
        return match shots::take(&folder, value("--wall").as_deref()) {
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
    if !demo && win::is_open_already() {
        return ExitCode::SUCCESS;
    }
    let log = pc.clone();
    let page = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).cloned();
    match run(pc, page) {
        Ok(()) => ExitCode::SUCCESS,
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
    ui.global::<Theme>().set_accent(lists::accent_of(&pc.settings()) as i32);
    let lang = state::language(&pc.settings().lang, sweep_core::sys::ui_language());
    pages::frame(Words(lang), &ui);
    let size = App::window_size(&pc.settings());
    let measured = pc.clone();
    App::start(&ui, pc, lang);
    setup(&ui);
    wall::follow(&ui, light);

    let weak = ui.as_weak();
    ui.on_theme(move || {
        if let (Some(ui), Some(light)) = (weak.upgrade(), state::with(App::switch_glass)) {
            wall::set_light(&ui, light);
            state::with(App::show);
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
        state::with(App::leave);
    });
    // Alt+F4, and Windows itself when it shuts down
    ui.window().on_close_requested(|| {
        state::with(App::leave);
        slint::CloseRequestResponse::KeepWindowShown
    });

    if let Some((w, h, maximised)) = size {
        let (w, h) = (w.clamp(900, 7680), h.clamp(600, 4320));
        ui.window().set_size(slint::LogicalSize::new(w as f32, h as f32));
        ui.window().set_maximized(maximised);
    }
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
            if a.settings.auto_purge {
                let pc = a.pc.clone();
                std::thread::spawn(move || pc.purge_old());
            }
            if a.needs_terms() {
                a.ask_for_terms();
            }
            a.look();
            a.glance_at_guard();
            a.read(state::Tab::Programs);
            if let Some(page) = page {
                a.go(&page);
            }
            a.ask_for_new_version();
            let updates = &a.settings.prog_updates;
            if updates.auto && sweep_core::settings::is_older(&updates.last_check, 24) {
                a.check_updates();
            }
        });
    });
    state::watch_load(measured);
    slint::run_event_loop_until_quit()
}

/// Fonts, and what every press leads to.
fn setup(ui: &Main) {
    let theme = ui.global::<Theme>();
    let (text, number) = win::fonts();
    theme.set_text_font(text.into());
    theme.set_number_font(number.into());
    let page = ui.global::<Page>();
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
    ui.global::<Nav>().on_go(|id| {
        state::with(|a| a.go(&id));
    });
    ui.global::<Ask>().on_switch(|| {
        state::with(App::other_language);
    });
    ui.global::<Ask>().on_answer(|yes| {
        state::with(|a| a.answer(yes));
    });
}
