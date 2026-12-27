//! Sweep's core from the command line. It only looks: every command prints JSON and changes nothing on the PC.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Value, json};
use sweep_core::{Ctx, Env, Job, drives, junk, quarantine, regclean, sys};

const HELP: &str = "sweep-cli [--data FOLDER] COMMAND

  about            version, administrator rights
  junk             what each kind of junk holds, with the files
  registry         registry entries that cleaning would remove
  volumes          drives of this PC
  drive LETTER     junk on one drive, with the files
  sessions         quarantine and registry backups
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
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
            let junk = drives::scan(letter, &Job::silent());
            json!({ "seconds": took(), "bytes": junk.bytes(), "piles": junk })
        }
        ["sessions"] => json!({ "quarantine": quarantine::sessions(ctx), "registry": regclean::backups(ctx) }),
        _ => return None,
    })
}
