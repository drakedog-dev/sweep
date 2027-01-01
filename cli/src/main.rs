//! Sweep's core from the command line. It only looks: every command prints JSON and changes nothing on the PC.
//! (`--winget-for-user` is how the core calls itself for installers that refuse administrator rights.)

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Value, json};
use sweep_core::host::ThisPc;
use sweep_core::uninstall::leftovers::{self, Traces};
use sweep_core::winget::updates::Around;
use sweep_core::winget::{self, Winget};
use sweep_core::{
    Ctx, Env, Job, apps, boot, drives, junk, pc, privacy, programs, quarantine, regclean, services, settings, space,
    startup, sys, tuning,
};

const HELP: &str = "sweep-cli [--data FOLDER] COMMAND

  about            version, administrator rights
  junk             what each kind of junk holds, with the files
  registry         registry entries that cleaning would remove
  volumes          drives of this PC
  drive LETTER     junk on one drive, with the files
  space FOLDER     what takes the room in a folder or on a drive (C:), the largest files
  sessions         quarantine and registry backups
  programs         installed programs and Store apps
  leftovers        what every installed program would leave behind
  gone             traces of programs that are not on the PC any more
  apps             built-in apps that can be removed
  privacy          tracking and ads: what is switched off
  services         services that can be switched off
  startup          what starts with Windows
  system           what the PC is made of, how strong it is, its speed settings
  boot             how long Windows starts and what slows it down
  updates          programs with a newer version
  search WORDS     programs in the winget catalogue
  show ID          one package of the catalogue
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let [word, folder] = args.as_slice()
        && word == winget::user::HELPER
    {
        return if winget::user::helper(folder.as_ref()).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let mut data = None;
    if args.first().is_some_and(|a| a == "--data") && args.len() > 1 {
        data = Some(PathBuf::from(args.remove(1)));
        args.remove(0);
    }
    let ctx = match data {
        Some(root) => Ctx::at(Env::from_system(), root),
        None => Ctx::system(),
    };
    let ctx = match ctx {
        Ok(ctx) => ctx,
        Err(e) => {
            eprintln!("the data folder cannot be used: {e}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match answer(&ctx, &args) {
        Some(v) => {
            println!("{v:#}");
            ExitCode::SUCCESS
        }
        None => {
            eprint!("{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn answer(ctx: &Ctx, args: &[&str]) -> Option<Value> {
    let start = Instant::now();
    let took = || (start.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
    Some(match args {
        ["about"] => json!({ "version": sweep_core::VERSION, "admin": sys::is_admin(), "data": ctx.dirs.root }),
        ["junk"] => {
            let reg = sys::registry();
            let rows: Vec<Value> = junk::CATEGORIES
                .iter()
                .map(|c| {
                    json!({ "id": c.id, "name": c.name.en, "bytes": junk::scan(ctx, c, &reg), "items": junk::items(ctx, c, &reg) })
                })
                .collect();
            json!({ "seconds": took(), "rows": rows })
        }
        ["registry"] => {
            let reg = sys::registry();
            let rows: Vec<Value> = regclean::CATEGORIES
                .iter()
                .map(|c| json!({ "id": c.id, "problem": c.problem, "found": regclean::scan(c, &reg) }))
                .collect();
            json!({ "seconds": took(), "rows": rows })
        }
        ["volumes"] => json!(sys::volumes()),
        ["drive", letter] => {
            let letter = letter.chars().next().filter(char::is_ascii_alphabetic)?.to_ascii_uppercase();
            let junk = drives::scan(ctx, letter, &Job::silent());
            json!({ "seconds": took(), "bytes": junk.bytes(), "piles": junk })
        }
        ["space", folder] => {
            let (found, way) = match folder.trim_end_matches('\\').as_bytes() {
                [letter, b':'] => {
                    let letter = letter.to_ascii_uppercase() as char;
                    let used = sys::volumes().iter().find(|v| v.letter == letter).map_or(0, |v| v.total - v.free);
                    space::look_at_drive(letter, used, &Job::silent(), || ())
                }
                _ => (space::look(folder.as_ref(), &Job::silent(), || ()), "folder by folder".into()),
            };
            let found = found?;
            let one = |(n, node): (usize, &space::Node)| {
                let about = space::about(&found.path(&[n])).map(|a| a.text.en);
                json!({ "name": node.name, "bytes": node.bytes, "files": node.files, "folder": node.is_folder, "about": about })
            };
            let inside: Vec<Value> = found.root.inside.iter().enumerate().map(one).collect();
            json!({ "seconds": took(), "way": way, "bytes": found.root.bytes, "files": found.root.files, "rest": found.root.rest, "inside": inside, "largest": found.largest })
        }
        ["sessions"] => json!({ "quarantine": quarantine::sessions(ctx), "registry": regclean::backups(ctx) }),
        ["programs"] => {
            let reg = sys::registry();
            json!({ "programs": programs::installed(&reg), "store": programs::store_apps(sys::store_packages()), "seconds": took() })
        }
        ["leftovers"] => {
            let reg = sys::registry();
            let traces = Traces::read(&reg, &ThisPc::new(ctx));
            let one = |p: &programs::Program| json!({ "key": p.key, "name": p.name, "items": leftovers::of(ctx, &reg, &traces, p, &[]) });
            let rows: Vec<Value> = programs::installed(&reg).iter().map(one).collect();
            json!({ "rows": rows, "seconds": took() })
        }
        ["gone"] => {
            let reg = sys::registry();
            let traces = Traces::read(&reg, &ThisPc::new(ctx));
            json!({ "rows": leftovers::of_gone(ctx, &reg, &traces, &programs::installed(&reg)), "seconds": took() })
        }
        ["apps"] => json!({ "rows": apps::present(&sys::registry(), &ThisPc::new(ctx)), "seconds": took() }),
        ["privacy"] => {
            let reg = sys::registry();
            let one =
                |i: &privacy::Item| json!({ "id": i.id, "name": i.name.en, "off": privacy::is_protected(i, &reg) });
            json!({ "rows": privacy::ITEMS.iter().map(one).collect::<Vec<_>>(), "seconds": took() })
        }
        ["services"] => {
            let host = ThisPc::new(ctx);
            let one = |s: &services::Service| json!({ "name": s.name, "on": services::is_enabled(&host, s.name) });
            json!({ "rows": services::SERVICES.iter().map(one).collect::<Vec<_>>(), "seconds": took() })
        }
        ["startup"] => {
            json!({ "rows": startup::entries(ctx, &sys::registry(), &sys::store_titles()), "seconds": took() })
        }
        ["system"] => {
            let reg = sys::registry();
            let info = pc::info(&reg);
            json!({ "info": info, "profile": pc::profile(&info), "effects": tuning::effects(&reg), "power": tuning::power(&reg),
                    "settings": settings::load(ctx), "seconds": took() })
        }
        ["boot"] => {
            let report = boot::report();
            json!({ "last": report.last(), "average": report.average(), "verdict": report.verdict(), "report": report, "seconds": took() })
        }
        ["updates"] => {
            let Some(w) = Winget::find(ctx) else { return Some(json!({ "error": "no winget" })) };
            match w.updates(&Around::this_pc(&sys::registry()), &Job::silent()) {
                Ok(list) => json!({ "winget": w.version, "updates": list, "seconds": took() }),
                Err(e) => json!({ "winget": w.version, "error": e, "seconds": took() }),
            }
        }
        ["search", words @ ..] => {
            let Some(w) = Winget::find(ctx) else { return Some(json!({ "error": "no winget" })) };
            json!(w.search(&words.join(" ")))
        }
        ["show", id] => {
            let Some(w) = Winget::find(ctx) else { return Some(json!({ "error": "no winget" })) };
            json!(w.show(id))
        }
        _ => return None,
    })
}
