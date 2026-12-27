//! Sweep's own updates: the latest release on GitHub and its installer.
//!
//! A dropped connection is common on the way to GitHub (a VPN that switches, a provider that cuts long transfers), so
//! the download goes on from where it broke. The installer is started only when its SHA-256 is the one published with
//! the release, and it lies in a folder where nobody but an administrator could swap it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::Duration;

use regex_lite::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Ctx, Job, fsx, sys};

pub const REPOSITORY: &str = "drakedog-dev/sweep";

/// The answer to a request: its status, the address after all redirects, and how long the body is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub status: u32,
    pub address: String,
    pub length: Option<u64>,
}

/// Receives the head once and then the body piece by piece; an error stops the transfer.
pub type Sink<'a> = &'a mut dyn FnMut(&Head, &[u8]) -> io::Result<()>;

/// Asks a web server. `from` skips the beginning of a file that is already here.
pub trait Web {
    fn get(&self, address: &str, from: u64, sink: Sink) -> io::Result<Head>;
}

/// The internet as Windows sees it, with its proxy settings and its certificates.
pub struct Internet;

impl Web for Internet {
    fn get(&self, address: &str, from: u64, sink: Sink) -> io::Result<Head> {
        sys::http_get(address, from, sink)
    }
}

#[derive(Debug)]
pub enum Trouble {
    /// GitHub cannot be reached.
    Network(io::Error),
    /// GitHub answers nobody at this address for a while.
    Limit,
    /// The installer could not be downloaded.
    Download(io::Error),
    /// The installer is not the published one, or the release has no checksum.
    Checksum,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(e) => write!(f, "GitHub cannot be reached: {e}"),
            Self::Limit => write!(f, "GitHub limits requests for a while"),
            Self::Download(e) => write!(f, "not downloaded: {e}"),
            Self::Checksum => write!(f, "the checksum is missing or does not match"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Release {
    /// `2.0.1`
    pub version: String,
    pub address: String,
    pub sha256: String,
    /// The notes as they are written on GitHub; empty when only the web page answered.
    pub notes: String,
}

impl Release {
    pub fn is_newer(&self) -> bool {
        is_newer(&self.version, crate::VERSION)
    }
}

/// `2.0.0` is newer than `2.0.0-alpha.3`, that is newer than `1.9`.
pub fn is_newer(version: &str, than: &str) -> bool {
    let parts = |v: &str| {
        let v = v.trim_start_matches('v');
        let (main, pre) = v.split_once('-').map_or((v, None), |(main, pre)| (main, Some(pre)));
        let mut numbers: Vec<u64> = main.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        numbers.resize(numbers.len().max(4), 0);
        let step = pre.map(|p| p.rsplit('.').next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0));
        (numbers, step.map_or((1, 0), |n| (0, n)))
    };
    parts(version) > parts(than)
}

/// Every address is asked this often before giving up; the pauses grow.
struct Patience {
    tries: u32,
    pause: Duration,
}

const QUESTIONS: Patience = Patience { tries: 3, pause: Duration::from_secs(2) };
const TRANSFERS: Patience = Patience { tries: 5, pause: Duration::from_secs(2) };

fn page(web: &impl Web, address: &str) -> io::Result<(Head, String)> {
    let mut body = Vec::new();
    let head = web.get(address, 0, &mut |_, piece| {
        body.extend_from_slice(piece);
        if body.len() > 8 << 20 { Err(io::Error::other("the page has no end")) } else { Ok(()) }
    })?;
    Ok((head, String::from_utf8_lossy(&body).into_owned()))
}

/// A page, asked again after a dropped connection or an error of the server.
fn ask(ctx: &Ctx, web: &impl Web, address: &str, patience: &Patience) -> Result<(Head, String), Trouble> {
    let mut last = io::Error::other("not asked");
    for n in 0..patience.tries {
        if n > 0 {
            sleep(patience.pause * n);
        }
        last = match page(web, address) {
            Ok((head, _)) if matches!(head.status, 403 | 429) => return Err(Trouble::Limit),
            Ok((head, text)) if head.status < 500 => return Ok((head, text)),
            Ok((head, _)) => io::Error::other(format!("status {}", head.status)),
            Err(e) => e,
        };
        ctx.log(&format!("self update: {address}, try {}: {last}", n + 1));
    }
    Err(Trouble::Network(last))
}

/// The latest release. When GitHub's API cannot be reached or limits requests (60 an hour for one address, which a VPN
/// shares among many), the ordinary web page of the release answers instead.
pub fn latest(ctx: &Ctx, web: &impl Web) -> Result<Release, Trouble> {
    latest_from(ctx, web, "https://api.github.com", "https://github.com", &QUESTIONS)
}

fn latest_from(ctx: &Ctx, web: &impl Web, api: &str, site: &str, patience: &Patience) -> Result<Release, Trouble> {
    let first =
        ask(ctx, web, &format!("{api}/repos/{REPOSITORY}/releases/latest"), patience).and_then(|(head, text)| {
            let nothing = || Trouble::Network(io::Error::other(format!("status {}, no release in it", head.status)));
            from_api(&text, site).ok_or_else(nothing)
        });
    let why = match first {
        Ok(release) => return Ok(release),
        Err(why) => why,
    };
    ctx.log(&format!("self update: {why}, asking the web page"));
    from_page(ctx, web, site, patience).map_err(|e| if matches!(why, Trouble::Limit) { why } else { e })
}

fn from_api(text: &str, site: &str) -> Option<Release> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let version = json["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let notes = json["body"].as_str().unwrap_or_default().to_string();
    let asset = json["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str().is_some_and(|n| n.starts_with("Sweep-Setup") && n.ends_with(".exe")))?;
    // Only what this repository itself has published
    let address = asset["browser_download_url"].as_str()?;
    if !address.starts_with(&format!("{site}/{REPOSITORY}/releases/download/")) {
        return None;
    }
    let digest = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64);
    let sha256 = digest.map(str::to_lowercase).or_else(|| checksum_near(asset["name"].as_str()?, &notes));
    Some(Release { version, address: address.to_string(), sha256: sha256.unwrap_or_default(), notes })
}

/// `/releases/latest` leads to `/releases/tag/v2.0.1`; the names of the files follow from that.
fn from_page(ctx: &Ctx, web: &impl Web, site: &str, patience: &Patience) -> Result<Release, Trouble> {
    let releases = format!("{site}/{REPOSITORY}/releases");
    let (head, html) = ask(ctx, web, &format!("{releases}/latest"), patience)?;
    let version = head.address.trim_end_matches('/').strip_prefix(&format!("{releases}/tag/")).unwrap_or_default();
    let version = version.trim_start_matches('v');
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) {
        return Err(Trouble::Network(io::Error::other(format!("unexpected address {}", head.address))));
    }
    let name = format!("Sweep-Setup-{version}.exe");
    let folder = format!("{releases}/download/v{version}");
    let sums = ask(ctx, web, &format!("{folder}/SHA256SUMS.txt"), patience).ok().filter(|(h, _)| h.status == 200);
    let sha256 = sums.and_then(|(_, text)| checksum_near(&name, &text)).or_else(|| checksum_near(&name, &html));
    Ok(Release {
        version: version.to_string(),
        address: format!("{folder}/{name}"),
        sha256: sha256.unwrap_or_default(),
        notes: String::new(),
    })
}

/// The 64 hexadecimal digits nearest to a file name: a line of `SHA256SUMS.txt`, a row of the table in the notes.
fn checksum_near(name: &str, text: &str) -> Option<String> {
    static SUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9a-fA-F]{64,}").expect("a valid pattern"));
    let names: Vec<usize> = text.match_indices(name).map(|(at, _)| at).collect();
    SUM.find_iter(text)
        .filter(|m| m.len() == 64)
        .filter_map(|m| Some((names.iter().map(|at| at.abs_diff(m.start())).min()?, m)))
        .filter(|(distance, _)| *distance < 1000)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, m)| m.as_str().to_lowercase())
}

/// A cleaner leaves nothing of its own behind: installers of this version and older ones have done their work.
pub fn tidy(ctx: &Ctx) {
    let folder = ctx.dirs.root.join("Update");
    for file in fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if name.strip_prefix("Sweep-Setup-").is_some_and(|version| !is_newer(version, crate::VERSION)) {
            let _ = fsx::remove(&file); // the one that has just started Sweep is still open: next time
        }
    }
}

/// Download the installer and check it. Returns the file, ready to be started.
pub fn download(ctx: &Ctx, web: &impl Web, release: &Release, job: &Job) -> Result<PathBuf, Trouble> {
    download_with(ctx, web, release, job, &TRANSFERS)
}

fn download_with(
    ctx: &Ctx,
    web: &impl Web,
    release: &Release,
    job: &Job,
    patience: &Patience,
) -> Result<PathBuf, Trouble> {
    if release.sha256.len() != 64 {
        return Err(Trouble::Checksum);
    }
    let folder = ctx.dirs.root.join("Update");
    if !folder.exists() {
        sys::create_admins_folder(&folder).map_err(Trouble::Download)?;
    }
    let file = folder.join(format!("Sweep-Setup-{}.exe", release.version));
    let part = file.with_extension("part");
    let mut last = io::Error::other("not tried");
    let mut from_scratch = false;
    let mut n = 0;
    while n < patience.tries {
        if job.cancelled() {
            return Err(Trouble::Download(io::ErrorKind::Interrupted.into()));
        }
        let resumed = fs::metadata(&part).map_or(0, |m| m.len());
        match transfer(web, &release.address, &part, resumed, job) {
            Ok(()) => {
                if checksum(&part).map_err(Trouble::Download)? == release.sha256.to_lowercase() {
                    fs::rename(&part, &file).map_err(Trouble::Download)?;
                    return Ok(file);
                }
                let _ = fsx::remove(&part);
                if from_scratch || resumed == 0 {
                    return Err(Trouble::Checksum); // a clean download that does not match is never started
                }
                from_scratch = true; // the old beginning was wrong: once more from nothing
                continue;
            }
            // the server has answered, and asking again will not change it
            Err(Stop::Refused(e)) => return Err(Trouble::Download(e)),
            Err(Stop::Broken(e)) => last = e,
        }
        n += 1;
        ctx.log(&format!("self update: download, try {n}: {last}"));
        if n < patience.tries {
            sleep(patience.pause * n);
        }
    }
    Err(Trouble::Download(last))
}

enum Stop {
    Broken(io::Error),
    Refused(io::Error),
}

fn transfer(web: &impl Web, address: &str, part: &Path, from: u64, job: &Job) -> Result<(), Stop> {
    let mut out: Option<File> = None;
    let mut got = 0;
    let mut total = 0;
    let answer = web.get(address, from, &mut |head, piece| {
        if !matches!(head.status, 200 | 206) {
            return Ok(()); // the text of an error page
        }
        if out.is_none() {
            let goes_on = head.status == 206; // 200 means the server starts from the beginning
            got = if goes_on { from } else { 0 };
            total = head.length.map_or(0, |l| got + l);
            let mut options = OpenOptions::new();
            options.create(true);
            out = Some(if goes_on { options.append(true) } else { options.write(true).truncate(true) }.open(part)?);
        }
        if let Some(out) = &mut out {
            out.write_all(piece)?;
        }
        got += piece.len() as u64;
        job.step("", got, total);
        if job.cancelled() { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) }
    });
    let head = answer.map_err(Stop::Broken)?;
    match head.status {
        200 | 206 if total > 0 && got < total => Err(Stop::Broken(io::ErrorKind::UnexpectedEof.into())),
        200 | 206 => Ok(()),
        416 if from > 0 => Ok(()), // nothing after the end: the part is whole
        500.. => Err(Stop::Broken(io::Error::other(format!("status {}", head.status)))),
        status => Err(Stop::Refused(io::Error::other(format!("status {status}")))),
    }
}

/// The SHA-256 of a file, in lower-case digits.
pub fn checksum(file: &Path) -> io::Result<String> {
    let mut file = File::open(file)?;
    let (mut sum, mut buf) = (Sha256::new(), vec![0u8; 1 << 16]);
    loop {
        match file.read(&mut buf)? {
            0 => break,
            n => sum.update(&buf[..n]),
        }
    }
    Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Start the downloaded installer. It closes Sweep, replaces it and starts the new version.
pub fn install(file: &Path) -> io::Result<()> {
    let command = sys::command_line(&[
        &file.to_string_lossy(),
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/CLOSEAPPLICATIONS",
        "/RELAUNCH=1",
    ]);
    sys::start(&command).map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::Env;

    const FAST: Patience = Patience { tries: 3, pause: Duration::ZERO };

    /// Status, body, and where the connection breaks.
    type Reply = io::Result<(u32, Vec<u8>, usize)>;

    /// A web server made of a function; remembers what it was asked.
    struct Fake<F: Fn(&str, u64, usize) -> Reply> {
        answer: F,
        asked: RefCell<Vec<(String, u64)>>,
    }

    impl<F: Fn(&str, u64, usize) -> Reply> Fake<F> {
        fn new(answer: F) -> Self {
            Self { answer, asked: RefCell::default() }
        }

        fn asked(&self) -> Vec<(String, u64)> {
            std::mem::take(&mut self.asked.borrow_mut())
        }
    }

    impl<F: Fn(&str, u64, usize) -> Reply> Web for Fake<F> {
        fn get(&self, address: &str, from: u64, sink: Sink) -> io::Result<Head> {
            let n = self.asked.borrow().len();
            self.asked.borrow_mut().push((address.into(), from));
            let (status, body, cut) = (self.answer)(address, from, n)?;
            let goes_to = address.replace("releases/latest", "releases/tag/v2.1.0");
            let address = if address.contains("api.") { address.to_string() } else { goes_to };
            let head = Head { status, address, length: Some(body.len() as u64) };
            for piece in body[..cut.min(body.len())].chunks(1000) {
                sink(&head, piece)?;
            }
            if cut < body.len() { Err(io::ErrorKind::ConnectionReset.into()) } else { Ok(head) }
        }
    }

    fn setup() -> (tempfile::TempDir, Ctx) {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        (t, c)
    }

    fn whole(status: u32, body: &str) -> Reply {
        Ok((status, body.as_bytes().to_vec(), usize::MAX))
    }

    const ALL: usize = usize::MAX;

    #[test]
    fn old_installers_do_not_stay() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let folder = c.dirs.root.join("Update");
        fs::create_dir(&folder).unwrap();
        let now = format!("Sweep-Setup-{}.exe", crate::VERSION);
        for name in ["Sweep-Setup-2.0.1.exe", &now, "Sweep-Setup-2.0.0.part", "Sweep-Setup-99.0.0.exe", "notes.txt"] {
            fs::write(folder.join(name), "x").unwrap();
        }
        tidy(&c);
        let mut left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name()).collect();
        left.sort();
        assert_eq!(left, ["Sweep-Setup-99.0.0.exe", "notes.txt"]);
    }

    #[test]
    fn versions_in_order() {
        let order = ["1.0.31", "1.9", "2.0.0-alpha.1", "2.0.0-alpha.2", "2.0.0-alpha.10", "2.0.0", "2.0.1", "2.10"];
        for pair in order.windows(2) {
            assert!(is_newer(pair[1], pair[0]) && !is_newer(pair[0], pair[1]), "{pair:?}");
        }
        assert!(
            !is_newer("2.0", "2.0.0")
                && !is_newer("2.0.0", "2.0")
                && is_newer("v2.0.1", "2.0.0")
                && !is_newer("", "1.0")
        );
    }

    #[test]
    fn the_release_from_the_api_or_from_the_page() {
        let (_t, c) = setup();
        let sum = "ab".repeat(32);
        let url = format!("https://site/{REPOSITORY}/releases/download/v2.1.0/Sweep-Setup-2.1.0.exe");
        let json = |url: &str, digest: &str, body: &str| {
            serde_json::json!({ "tag_name": "v2.1.0", "body": body, "assets": [
                { "name": "SHA256SUMS.txt", "browser_download_url": "x" },
                { "name": "Sweep-Setup-2.1.0.exe", "browser_download_url": url, "digest": digest } ] })
            .to_string()
        };
        let expected = |notes: &str| Release {
            version: "2.1.0".into(),
            address: url.clone(),
            sha256: sum.clone(),
            notes: notes.into(),
        };
        let ask = |web: &dyn Fn(&str, u64, usize) -> Reply| {
            latest_from(&c, &Fake::new(web), "https://api.site", "https://site", &FAST)
        };
        // the API, with the digest GitHub keeps or with the one in the notes
        let good = json(&url, &format!("sha256:{}", sum.to_uppercase()), "news");
        assert_eq!(ask(&|_, _, _| whole(200, &good)).unwrap(), expected("news"));
        let notes = format!("| Sweep-Setup-2.1.0.exe | {sum} |\n| other | {} |", "cd".repeat(32));
        assert_eq!(ask(&|_, _, _| whole(200, &json(&url, "", &notes))).unwrap().sha256, sum);
        // the API is limited, broken, or names a file from somewhere else: the page answers
        let sums = format!("{}  other.exe\n{sum}  Sweep-Setup-2.1.0.exe\n", "cd".repeat(32));
        for api in [
            (403, String::new()),
            (500, String::new()),
            (200, "<html>".to_string()),
            (200, json("https://evil/Sweep-Setup-2.1.0.exe", "", "")),
        ] {
            let got = ask(&|address, _, _| match address {
                a if a.contains("api.") => whole(api.0, &api.1),
                a if a.ends_with("SHA256SUMS.txt") => whole(200, &sums),
                _ => whole(200, "<html>"),
            });
            assert_eq!(got.unwrap(), expected(""), "{api:?}");
        }
        // nothing answers
        assert!(matches!(ask(&|_, _, _| Err(io::ErrorKind::ConnectionReset.into())), Err(Trouble::Network(_))));
        let limited =
            ask(&|a, _, _| if a.contains("api.") { whole(429, "") } else { Err(io::ErrorKind::TimedOut.into()) });
        assert!(matches!(limited, Err(Trouble::Limit)));
    }

    fn blob() -> (Vec<u8>, String) {
        let body: Vec<u8> = (0..300_000u32).map(|n| (n * 7 % 251) as u8).collect();
        let sum = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        (body, sum)
    }

    fn release(sha256: &str) -> Release {
        Release {
            version: "2.1.0".into(),
            address: "https://x/setup".into(),
            sha256: sha256.into(),
            notes: String::new(),
        }
    }

    fn serve(body: &[u8], from: u64, cut: usize) -> Reply {
        let from = from as usize;
        if from >= body.len() {
            return whole(416, "");
        }
        Ok((if from > 0 { 206 } else { 200 }, body[from..].to_vec(), cut))
    }

    #[test]
    fn a_broken_download_goes_on() {
        let (_t, c) = setup();
        let (body, sum) = blob();
        let web = Fake::new(|_, from, n| serve(&body, from, if n < 2 { 100_000 } else { ALL }));
        let file = download_with(&c, &web, &release(&sum), &Job::silent(), &FAST).unwrap();
        assert_eq!(fs::read(&file).unwrap(), body);
        assert_eq!(web.asked().iter().map(|a| a.1).collect::<Vec<_>>(), [0, 100_000, 200_000]);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nothing else is left there");
    }

    #[test]
    fn a_wrong_file_is_never_kept() {
        let (_t, c) = setup();
        let (body, sum) = blob();
        let run = |web: &dyn Fn(&str, u64, usize) -> Reply, sum: &str| {
            let web = Fake::new(web);
            let got = download_with(&c, &web, &release(sum), &Job::silent(), &FAST);
            (got, web.asked().iter().map(|a| a.1).collect::<Vec<_>>())
        };
        let folder = c.dirs.root.join("Update");
        let left = || fs::read_dir(&folder).unwrap().count();
        let (got, asked) = run(&|_, from, _| serve(&body, from, ALL), &"0".repeat(64));
        assert!(matches!(got, Err(Trouble::Checksum)) && asked.len() == 1 && left() == 0);
        let (got, asked) = run(&|_, from, _| serve(&body, from, ALL), "");
        assert!(matches!(got, Err(Trouble::Checksum)) && asked.is_empty(), "without a checksum nothing is downloaded");
        // a beginning left over from something else
        let part = folder.join("Sweep-Setup-2.1.0.part");
        fs::write(&part, vec![1u8; 1000]).unwrap();
        let (got, asked) = run(&|_, from, _| serve(&body, from, ALL), &sum);
        assert!(got.is_ok() && asked == [1000, 0]);
        // the part was already whole
        fs::write(&part, &body).unwrap();
        let (got, asked) = run(&|_, from, _| serve(&body, from, ALL), &sum);
        assert!(got.is_ok() && asked == [300_000]);
        // a server that cannot go on starts from the beginning
        fs::write(&part, &body[..500]).unwrap();
        assert!(run(&|_, _, _| Ok((200, body.clone(), ALL)), &sum).0.is_ok());
    }

    #[test]
    fn when_to_give_up() {
        let (_t, c) = setup();
        let (body, sum) = blob();
        let web = Fake::new(|_, _, _| whole(404, "no such file"));
        let got = download_with(&c, &web, &release(&sum), &Job::silent(), &FAST);
        assert!(matches!(got, Err(Trouble::Download(_))) && web.asked().len() == 1, "404 will not change");
        let web = Fake::new(|_, _, _| Err(io::ErrorKind::ConnectionReset.into()));
        assert!(download_with(&c, &web, &release(&sum), &Job::silent(), &FAST).is_err());
        assert_eq!(web.asked().len(), 3);
        let job = Job::silent();
        job.cancel();
        let web = Fake::new(|_, from, _| serve(&body, from, ALL));
        assert!(download_with(&c, &web, &release(&sum), &job, &FAST).is_err() && web.asked().is_empty());
    }
}
