//! winget as the signed-in user, without administrator rights.
//!
//! Some installers (Spotify, for one) refuse to run as administrator, and Sweep always runs as one. For them Sweep
//! starts itself once more through a one-off scheduled task with limited rights in the user's session: that copy runs
//! winget, writes down what it said and leaves.

use std::fs;
use std::io;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::{End, MINUTE, Output, Winget};
use crate::{Ctx, fsx, sys};

/// The command-line word that makes a Sweep program act as the helper: `sweep.exe --winget-for-user FOLDER`.
pub const HELPER: &str = "--winget-for-user";

fn task_xml(user: &str, program: &str, arguments: &str) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals><Principal id="User"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT1H</ExecutionTimeLimit></Settings>
  <Actions Context="User"><Exec><Command>{}</Command><Arguments>{}</Arguments></Exec></Actions>
</Task>"#,
        safe(user),
        safe(program),
        safe(arguments)
    )
}

fn utf16_file(path: &Path, text: &str) -> io::Result<()> {
    let bytes: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(path, bytes)
}

/// Run winget as the signed-in user. `helper` is a Sweep program that understands [`HELPER`].
pub fn run(ctx: &Ctx, helper: &Path, args: &[&str], timeout: Duration) -> io::Result<Output> {
    let user = sys::signed_in_user().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nobody is signed in"))?;
    let name = format!("winget-{}-{}", std::process::id(), chrono::Local::now().format("%H%M%S%3f"));
    let folder = ctx.dirs.root.join("for-user").join(&name);
    fs::create_dir_all(&folder)?;
    let task = format!(r"\Sweep\{name}");
    let result = (|| {
        fs::write(folder.join("args.json"), serde_json::to_string(args)?)?;
        // The user has to be able to leave the answer here; the folder lives only as long as the task
        sys::run_hidden("icacls.exe", &[&folder.to_string_lossy(), "/grant", &format!("{user}:(OI)(CI)M")])?;
        let xml = folder.join("task.xml");
        let arguments = sys::command_line(&[HELPER, &folder.to_string_lossy()]);
        utf16_file(&xml, &task_xml(&user, &helper.to_string_lossy(), &arguments))?;
        sys::run_hidden("schtasks.exe", &["/Create", "/TN", &task, "/XML", &xml.to_string_lossy(), "/F"])?;
        sys::run_hidden("schtasks.exe", &["/Run", "/TN", &task])?;
        ctx.log(&format!("winget: {user} runs {:?}", args.iter().take(3).collect::<Vec<_>>()));
        wait(&folder, timeout)
    })();
    let _ = sys::run_hidden("schtasks.exe", &["/Delete", "/TN", &task, "/F"]);
    if let Err(e) = fsx::remove(&folder) {
        ctx.log(&format!("winget: {}: {e}", folder.display()));
    }
    result
}

fn wait(folder: &Path, timeout: Duration) -> io::Result<Output> {
    let start = Instant::now();
    while !folder.join("started").exists() {
        if start.elapsed() > Duration::from_secs(45) {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the task did not start"));
        }
        sleep(Duration::from_millis(200));
    }
    let text = |name: &str| fs::read(folder.join(name)).map(|b| String::from_utf8_lossy(&b).into_owned());
    loop {
        if let Ok(code) = text("code") {
            let end = code.trim().parse().map_or(End::NotStarted, End::Exit);
            return Ok(Output { end, text: text("output").unwrap_or_default(), drawn: false });
        }
        if start.elapsed() > timeout {
            return Ok(Output { end: End::TimedOut, text: String::new(), drawn: false });
        }
        sleep(Duration::from_millis(500));
    }
}

/// The other side: what the copy started by the task does. Returns its exit code.
pub fn helper(folder: &Path) -> io::Result<()> {
    fs::write(folder.join("started"), "")?;
    let args: Vec<String> = serde_json::from_slice(&fs::read(folder.join("args.json"))?)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut said = String::new();
    let mut command = sys::hidden("winget.exe");
    command.args(&args);
    let code = sys::capture(command, 60 * MINUTE, &mut |t| said.push_str(t));
    fs::write(folder.join("output"), &said)?;
    let code = match code {
        Ok(Some(code)) => (code as u32).to_string(),
        Ok(None) => "timeout".to_string(),
        Err(e) => e.to_string(),
    };
    // written last and whole: once it is there, the answer is complete
    fsx::write_whole(&folder.join("code"), &code)
}

impl Winget {
    /// Like [`Winget::run`], for an installer that refuses administrator rights.
    pub(super) fn run_as_user(&self, helper: &Path, args: &[&str], timeout: Duration) -> io::Result<Output> {
        run(&self.ctx, helper, &self.args(args), timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_special_characters() {
        let xml = task_xml(r"PC\Tom & Co", r"C:\a <b>\sweep.exe", "x");
        assert!(xml.contains(r"PC\Tom &amp; Co") && xml.contains(r"C:\a &lt;b&gt;\sweep.exe"));
    }

    #[test]
    fn the_answer_is_read_when_it_is_complete() {
        let t = tempfile::tempdir().unwrap();
        let say = |name: &str, text: &str| fs::write(t.path().join(name), text).unwrap();
        say("started", "");
        assert_eq!(wait(t.path(), Duration::from_millis(1)).unwrap().end, End::TimedOut);
        say("output", "v1.9\r\n");
        say("code", "2316632107\n");
        let out = wait(t.path(), MINUTE).unwrap();
        assert_eq!((out.end, out.lines()[0].as_str()), (End::Exit(0x8A15_002B), "v1.9"));
        say("code", "not found");
        assert_eq!(wait(t.path(), MINUTE).unwrap().end, End::NotStarted);
    }
}
