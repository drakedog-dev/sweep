//! Web requests through Windows: against a small server in this process, and against GitHub itself.
#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use sweep_core::release::{self, Internet, Release, Trouble, Web};
use sweep_core::{Ctx, Env, Job};

const LENGTH: usize = 300_000;

fn body() -> Vec<u8> {
    (0..LENGTH).map(|n| (n * 7 % 251) as u8).collect()
}

/// Answers `/setup.exe` with the file, breaking the first `cuts` answers in the middle; `/moved` leads there.
fn serve(cuts: usize) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (log, left) = (asked.clone(), Arc::new(AtomicUsize::new(cuts)));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (log, left) = (log.clone(), left.clone());
            thread::spawn(move || answer(stream, &log, &left));
        }
    });
    (address, asked)
}

fn answer(mut stream: TcpStream, log: &Mutex<Vec<String>>, cuts: &AtomicUsize) {
    let mut request = Vec::new();
    let mut byte = [0u8];
    while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        request.push(byte[0]);
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split(' ').nth(1).unwrap_or_default();
    let range = request.lines().find_map(|l| l.strip_prefix("Range: bytes=")).unwrap_or_default().to_string();
    log.lock().unwrap().push(format!("{path} {range}"));
    let from: usize = range.trim_end_matches('-').parse().unwrap_or(0);
    let all = body();
    let _ = match path {
        "/moved" => write!(
            stream,
            "HTTP/1.1 302 Found\r\nLocation: /setup.exe\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
        "/setup.exe" if from < LENGTH => {
            let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", LENGTH - from);
            let cut = cuts.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
            let rest = &all[from..if cut { from + 100_000 } else { LENGTH }];
            stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(rest))
        }
        _ => write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno"),
    };
}

fn sandbox() -> (tempfile::TempDir, Ctx) {
    let t = tempfile::tempdir().unwrap();
    let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
    (t, c)
}

#[test]
fn a_page_with_its_address_after_redirects() {
    let (address, asked) = serve(0);
    let mut got = Vec::new();
    let head = Internet.get(&format!("{address}/moved"), 0, &mut |_, piece| {
        got.extend_from_slice(piece);
        Ok(())
    });
    let head = head.unwrap();
    assert_eq!((head.status, head.address, head.length), (200, format!("{address}/setup.exe"), Some(LENGTH as u64)));
    assert_eq!((got, asked.lock().unwrap().len()), (body(), 2));
    let head = Internet.get(&format!("{address}/none"), 0, &mut |_, _| Ok(())).unwrap();
    assert_eq!(head.status, 404);
    assert!(Internet.get("http://127.0.0.1:1/", 0, &mut |_, _| Ok(())).is_err());
}

#[test]
fn a_download_that_breaks_twice() {
    let (_t, c) = sandbox();
    let expected = {
        let file = c.dirs.root.join("expected");
        std::fs::write(&file, body()).unwrap();
        release::checksum(&file).unwrap()
    };
    let (address, asked) = serve(2);
    let r = Release {
        version: "9.9.9".into(),
        address: format!("{address}/setup.exe"),
        sha256: expected,
        notes: String::new(),
    };
    let file = release::download(&c, &Internet, &r, &Job::silent()).unwrap();
    assert_eq!(std::fs::read(file).unwrap(), body());
    println!("asked: {:?}", asked.lock().unwrap());
    let wrong = Release { sha256: "0".repeat(64), ..r };
    assert!(matches!(release::download(&c, &Internet, &wrong, &Job::silent()), Err(Trouble::Checksum)));
}

#[test]
fn the_latest_sweep_from_github() {
    if !std::env::var("SWEEP_SYSTEM_TESTS").is_ok_and(|v| v == "1") {
        println!("skipped, set SWEEP_SYSTEM_TESTS=1 to run it");
        return;
    }
    let (_t, c) = sandbox();
    let r = release::latest(&c, &Internet).unwrap();
    println!("{} {} {}", r.version, r.address, r.sha256);
    assert!(release::is_newer(&r.version, "1.0.30") && r.sha256.len() == 64);
    let file = release::download(&c, &Internet, &r, &Job::silent()).unwrap();
    println!("{} bytes, checksum right", std::fs::metadata(file).unwrap().len());
}
