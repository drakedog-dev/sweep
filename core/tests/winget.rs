//! winget for real: its catalogue, a real update, a real install. Runs in CI (`SWEEP_SYSTEM_TESTS=1`).
#![cfg(any(windows, feature = "wincheck"))]

use std::sync::Mutex;
use std::time::{Duration, Instant};

use sweep_core::catalog::PROGRAMS;
use sweep_core::winget::progress::{Phase, State};
use sweep_core::winget::reason::Reason;
use sweep_core::winget::updates::{Around, Done, Upgrade, with_a_retry};
use sweep_core::winget::{End, Winget, source, user};
use sweep_core::{Ctx, Env, Job, sys};

/// The vendor's server failing is not a fault of Sweep: say so and skip what needs it.
fn vendor_is_down(id: &str, done: &Done) -> bool {
    let down = matches!(done.reason, Some(Reason::Net | Reason::Server));
    if down {
        println!("{id}: the vendor's server failed twice ({done:?}), skipped");
    }
    down
}

#[test]
fn winget_for_real() {
    if !std::env::var("SWEEP_SYSTEM_TESTS").is_ok_and(|v| v == "1") {
        println!("skipped, set SWEEP_SYSTEM_TESTS=1 to run it");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let ctx = Ctx::at(Env::from_system(), t.path().join("data")).unwrap();
    let job = Job::silent();
    let w = Winget::find(&ctx).expect("winget is on this PC");
    println!("winget {:?}", w.version);
    assert!(w.version.len() >= 2 && !w.is_old());

    let reg = sys::registry();
    let around = Around::this_pc(&reg);
    let start = Instant::now();
    let list = w.updates(&around, &job).unwrap();
    println!("{} updates in {:?}", list.len(), start.elapsed());
    for u in &list {
        println!(
            "  {} {} -> {} @{} {}",
            u.id,
            u.current,
            u.available,
            u.host,
            u.proof.map_or_else(|| format!("no: {:?}", u.doubt.unwrap()), |p| format!("{p:?}"))
        );
    }
    assert!(!list.is_empty());
    assert!(
        list.iter().all(|u| u.id.contains('.') && !u.title.is_empty() && !u.id.ends_with('…')),
        "nothing is shortened"
    );
    let known = list.iter().filter(|u| u.package.sha256 && !u.host.is_empty()).count();
    assert!(known * 10 >= list.len() * 8, "address and checksum known for {known} of {}", list.len());
    let matched = list.iter().filter(|u| u.program.is_some()).count();
    assert!(matched * 10 >= list.len() * 7, "{matched} of {} found in Windows' list", list.len());
    let proven = list.iter().filter(|u| u.proof.is_some()).count();
    println!("{proven} of {} have a proof", list.len());
    assert!(list.iter().all(|u| u.proof.is_some() != u.doubt.is_some()));
    assert!(list.iter().rposition(|u| u.proof.is_some()).unwrap() < proven, "what can be done stands first");
    for (id, expected) in [("Google.Chrome", true), ("7zip.7zip", true), ("Microsoft.Edge", false)] {
        if let Some(u) = list.iter().find(|u| u.id == id) {
            assert_eq!(u.proof.is_some(), expected, "{id}: {:?}", u.doubt);
        }
    }

    // every program Sweep offers comes from its maker, by the catalogue of today
    let start = Instant::now();
    let strangers: Vec<String> = PROGRAMS
        .iter()
        .filter_map(|o| {
            let card = w.show(o.id);
            let doubt = source::may_install(o.id, &card).err()?;
            Some(format!("{}: {doubt:?}, {:?}", o.id, card.installer))
        })
        .collect();
    println!("{} offers looked at in {:?}, not proven: {strangers:#?}", PROGRAMS.len(), start.elapsed());
    // A maker that moves house is a reason to look at the list, several at once are a fault
    assert!(strangers.len() <= 2, "{strangers:#?}");

    // a list that fails is a failure, not "up to date"
    let out = w.run(&["upgrade", "--source", "sweep-no-such-source"], Duration::from_secs(120), &mut |_| {});
    println!("a source that is not there: {:?} {:?}", out.end, out.lines().last());
    assert!(out.drawn, "winget runs in a pseudo console");
    assert!(!matches!(out.end, End::Exit(0)));

    // a real update
    let wanted = ["GitHub.cli", "7zip.7zip", "JRSoftware.InnoSetup", "Microsoft.PowerShell"];
    if let Some(u) = wanted.iter().find_map(|id| list.iter().find(|u| u.id == *id)) {
        let seen = Mutex::new(Vec::<State>::new());
        let what = Upgrade {
            id: &u.id,
            before: &u.version,
            target: &u.available,
            msix: false,
            program: u.program.as_ref(),
            still_there: &|| true,
            helper: None,
        };
        let done =
            with_a_retry(Duration::from_secs(15), &job, || w.upgrade(&what, &mut |s| seen.lock().unwrap().push(s)));
        let seen = seen.into_inner().unwrap();
        println!("{}: {done:?}, {} steps, last {:?}", u.id, seen.len(), seen.last());
        if !vendor_is_down(&u.id, &done) {
            assert!(done.ok && done.reason.is_none() && done.after != u.version, "{done:?}");
            assert!(seen.iter().any(|s| s.phase == Phase::Download && s.got > 0.0));
            assert_eq!(seen.last().unwrap().phase, Phase::Install);
            let again = w.upgrade(&what, &mut |_| {});
            assert_eq!(again.reason, Some(Reason::UpToDate), "nothing left to do: {again:?}");
        }
    }

    // search and a real install
    assert!(w.search("vlc").iter().any(|r| r.id == "VideoLAN.VLC"));
    assert!(w.search("sweep no such program anywhere").is_empty());
    let id = "SumatraPDF.SumatraPDF";
    let steps = Mutex::new(0);
    let done =
        with_a_retry(Duration::from_secs(15), &job, || w.install(id, None, &mut |_| *steps.lock().unwrap() += 1));
    println!("{id}: {done:?}, {} steps", steps.lock().unwrap());
    if !vendor_is_down(id, &done) {
        assert!(done.ok, "{done:?}");
        assert!(w.installed_ids().unwrap().iter().any(|(i, _)| i == id));
        assert!(!w.installed_version(id).is_empty());
        let again = w.install(id, None, &mut |_| {});
        println!("again: {again:?}");
        assert!(again.ok);
    }

    // installers that refuse administrator rights run as the signed-in user
    let helper = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/sweep-cli.exe");
    match user::run(&ctx, &helper, &["--version"], Duration::from_secs(120)) {
        Ok(out) => {
            println!("as {:?}: {:?} {:?}", sys::signed_in_user(), out.end, out.text);
            assert!(out.end == End::Exit(0) && out.text.trim().starts_with('v'));
        }
        Err(e) => println!("as {:?}: not possible on this machine: {e}", sys::signed_in_user()),
    }
    let left = std::fs::read_dir(ctx.dirs.root.join("for-user")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left, 0, "nothing is left behind");
    println!("--- log\n{}", std::fs::read_to_string(ctx.dirs.root.join("log.txt")).unwrap());
}
