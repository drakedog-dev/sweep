//! winget's console output turned into phases: preparing, downloading (bytes so far and total), installing.
//!
//! winget redraws its progress bar in place, so the text is cut into frames at line breaks and cursor moves.

use std::sync::LazyLock;

use regex_lite::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Prepare,
    Download,
    Install,
}

/// `got` and `total` are bytes, or percent with a `total` of 100 when winget shows no sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub phase: Phase,
    pub got: f64,
    pub total: f64,
}

pub struct Progress<'a> {
    pub state: State,
    /// winget printed "x MB / y MB" at least once
    sized: bool,
    buffer: String,
    sink: Box<dyn FnMut(State) + Send + 'a>,
}

static SIZES: LazyLock<Regex> = LazyLock::new(|| {
    let unit = r"([KMGTkmgt]?i?[Bb]|[КМГТкмгт]?[Бб])";
    let pattern = format!(r"(\d+(?:[.,]\d+)?)\s*{unit}\s*/\s*(\d+(?:[.,]\d+)?)\s*{unit}");
    Regex::new(&pattern).unwrap_or_else(|e| unreachable!("{e}"))
});
static PERCENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{1,3})\s*%").unwrap_or_else(|e| unreachable!("{e}")));

fn bytes(number: &str, unit: &str) -> f64 {
    let power = match unit.to_lowercase().chars().next() {
        Some('k' | 'к') => 1,
        Some('m' | 'м') => 2,
        Some('g' | 'г') => 3,
        Some('t' | 'т') => 4,
        _ => 0,
    };
    number.replace(',', ".").parse::<f64>().unwrap_or(0.0) * 1024f64.powi(power)
}

fn has_bar(text: &str) -> bool {
    text.contains(['█', '▒', '▓'])
}

impl<'a> Progress<'a> {
    pub fn new(sink: impl FnMut(State) + Send + 'a) -> Self {
        let state = State { phase: Phase::Prepare, got: 0.0, total: 0.0 };
        Self { state, sized: false, buffer: String::new(), sink: Box::new(sink) }
    }

    fn change(&mut self, phase: Phase, got: f64, total: f64) {
        self.state = State { phase, got, total };
        (self.sink)(self.state);
    }

    /// Start over, for the second attempt of the same program.
    pub fn restart(&mut self, phase: Phase) {
        (self.sized, self.buffer) = (false, String::new());
        self.change(phase, 0.0, 0.0);
    }

    /// Raw output as it arrives, in pieces of any size: complete frames are read in order, the rest waits for more.
    pub fn feed(&mut self, text: &str) {
        self.buffer.push_str(text);
        let mut buffer = std::mem::take(&mut self.buffer);
        let hold = unfinished_escape(&buffer).unwrap_or(buffer.len());
        let rest = buffer.split_off(hold);
        let mut frame = String::new();
        let mut work = buffer.as_str();
        while let Some(at) = work.find(['\r', '\n', '\x1b']) {
            frame.push_str(&work[..at]);
            work = &work[at..];
            if !work.starts_with('\x1b') {
                self.frame(&std::mem::take(&mut frame));
                work = &work[1..];
                continue;
            }
            let len = escape_len(work).unwrap_or(work.len());
            let (escape, tail) = work.split_at(len);
            work = tail;
            if let Some(message) = escape.strip_prefix("\x1b]") {
                // a taskbar message closes the frame drawn before it
                self.frame(&std::mem::take(&mut frame));
                if let Some(values) = message.strip_prefix("9;4;") {
                    let mut values = values.trim_end_matches(['\x07', '\x1b', '\\']).split(';');
                    let mut next = || values.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                    let (state, percent) = (next(), next());
                    self.taskbar(state, percent);
                }
            } else if escape.starts_with("\x1b[") && escape.ends_with(['G', 'K', 'J', 'H', 'f']) {
                self.frame(&std::mem::take(&mut frame)); // the cursor jumps back to draw again
            }
        }
        frame.push_str(work);
        self.buffer = frame + &rest; // the frame being drawn right now is finished by the next piece
    }

    /// `ESC ] 9 ; 4 ; state ; percent`: the progress shown on the taskbar button.
    fn taskbar(&mut self, state: u32, percent: u32) {
        if self.state.phase == Phase::Prepare && state == 1 && (1..=100).contains(&percent) && !self.sized {
            self.state.phase = Phase::Download; // an MSIX package has no "Downloading https://" line, only this
        }
        if self.state.phase != Phase::Download {
            return;
        }
        let percent = f64::from(percent);
        if matches!(state, 1 | 4) && !self.sized && percent <= 100.0 {
            if percent != self.state.got || self.state.total != 100.0 {
                self.change(Phase::Download, percent, 100.0);
            }
        } else if state == 0 && (self.state.got > 0.0 || self.sized) {
            self.change(Phase::Install, self.state.got, self.state.total);
        }
    }

    fn frame(&mut self, text: &str) {
        let text = text.trim();
        let State { phase, got, total } = self.state;
        if text.is_empty() || phase == Phase::Install {
            return;
        }
        if phase == Phase::Prepare {
            if text.contains("https://") || text.contains("http://") {
                self.change(Phase::Download, got, total);
            }
            return;
        }
        if let Some(m) = SIZES.captures_iter(text).last() {
            let (new_got, new_total) = (bytes(&m[1], &m[2]), bytes(&m[3], &m[4]));
            self.sized = true;
            if (new_got, new_total) != (got, total) {
                let done = new_total > 0.0 && new_got >= new_total;
                self.change(if done { Phase::Install } else { Phase::Download }, new_got, new_total);
            }
        } else if has_bar(text) {
            if let Some(m) = PERCENT.captures(text)
                && !self.sized
            {
                let percent = m[1].parse().unwrap_or(0.0);
                self.change(if percent >= 100.0 { Phase::Install } else { Phase::Download }, percent, 100.0);
            }
        } else if (self.sized || got > 0.0) && !matches!(text, "-" | "\\" | "|" | "/") {
            self.change(Phase::Install, got, total); // "Successfully verified installer hash", "Starting package install"
        }
    }
}

/// Length of the escape sequence at the start of `text`, `None` when it is cut off.
fn escape_len(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().skip(1);
    match chars.next()?.1 {
        ']' => {
            let bell = text.find('\x07').map(|i| i + 1);
            let slash = text[1..].find("\x1b\\").map(|i| i + 3);
            match (bell, slash) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }
        '[' => chars.find(|(_, c)| ('@'..='~').contains(c)).map(|(i, c)| i + c.len_utf8()),
        c => Some(1 + c.len_utf8()),
    }
}

/// Where an escape sequence cut in half by the border of a piece begins.
fn unfinished_escape(text: &str) -> Option<usize> {
    let message = text.rfind("\x1b]").filter(|&at| escape_len(&text[at..]).is_none());
    message.or_else(|| text.rfind('\x1b').filter(|&at| escape_len(&text[at..]).is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const MB: f64 = 1048576.0;

    fn play(pieces: &[&str]) -> Vec<State> {
        let events = Mutex::new(Vec::new());
        let mut p = Progress::new(|s| events.lock().unwrap().push(s));
        pieces.iter().for_each(|t| p.feed(t));
        drop(p);
        events.into_inner().unwrap()
    }

    fn cut(text: &str, size: usize) -> Vec<String> {
        text.chars().collect::<Vec<_>>().chunks(size).map(|c| c.iter().collect()).collect()
    }

    fn play_cut(text: &str, size: usize) -> Vec<State> {
        let pieces = cut(text, size);
        play(&pieces.iter().map(String::as_str).chain(["\n"]).collect::<Vec<_>>())
    }

    #[test]
    fn a_real_update_through_a_pipe() {
        let path = format!("{}/tests/fixtures/winget-upgrade-one-en.txt", env!("CARGO_MANIFEST_DIR"));
        let e = play(&[&std::fs::read_to_string(path).unwrap()]);
        assert_eq!(e[0].phase, Phase::Download);
        let last = e.last().unwrap();
        assert!(last.phase == Phase::Install && (last.total - 1.58 * MB).abs() < 1024.0);
    }

    #[test]
    fn russian_units() {
        let e = play(&["Загрузка https://x/y.exe\r\n  ██▒  1,2 МБ / 4,5 МБ\r  ███  4,5 МБ / 4,5 МБ\r\n"]);
        let phases: Vec<Phase> = e.iter().map(|s| s.phase).collect();
        assert_eq!(phases, [Phase::Download, Phase::Download, Phase::Install]);
        assert_eq!(e[1].got, 1.2 * MB);
    }

    #[test]
    fn a_pseudo_console_with_the_taskbar() {
        let bar = "█▒▒";
        let text = format!(
            "\x1b[?25l\x1b]9;4;3;0\x1b\\Found \x1b[96mLLVM\x1b[0m [LLVM.LLVM] Version 23.1.4\r\n\
             Downloading https://github.com/llvm/x.exe\r\n\x1b]9;4;1;5\x1b\\\x1b[2K\r  {bar}  32.0 MB /  639 MB\x1b[1G\
             \x1b]9;4;1;50\x1b\\\x1b[2K  {bar}  320 MB /  639 MB\x1b[1G\x1b]9;4;1;100\x1b\\  {bar}  639 MB /  639 MB\r\n\
             \x1b]9;4;0;0\x1b\\Successfully verified installer hash\r\n"
        );
        let e = play_cut(&text, 7);
        assert_eq!((e[0].phase, e.last().unwrap().phase), (Phase::Download, Phase::Install));
        for got in [32.0, 320.0] {
            assert!(e.iter().any(|s| s.got == got * MB && s.total == 639.0 * MB), "{e:?}");
        }
        // no megabytes printed: the taskbar percentage is used
        let text =
            "Downloading https://x/y.msi\r\n\x1b]9;4;1;10\x1b\\\x1b]9;4;1;60\x1b\\\x1b]9;4;0;0\x1b\\Installing\r\n";
        let e: Vec<_> = play_cut(text, 5).iter().map(|s| (s.phase, s.got)).collect();
        let d = Phase::Download;
        assert_eq!(e, [(d, 0.0), (d, 10.0), (d, 60.0), (Phase::Install, 60.0)]);
    }

    #[test]
    fn pieces_of_any_size_give_the_same() {
        let frames: String = (1..10)
            .map(|k| format!("\x1b]9;4;1;{}\x1b\\\x1b[2K  █▒  {:.1} MB / 15.0 MB\x1b[1G", k * 10, f64::from(k) * 1.5))
            .collect();
        let text = format!(
            "Found x\r\nDownloading https://github.com/cli/x.msi\x1b]9;4;3;0\x1b\\\r\n{frames}\
             \x1b]9;4;0;0\x1b\\Successfully verified installer hash\r\nStarting package install...\r\n"
        );
        for size in 1..40 {
            let e = play_cut(&text, size);
            let sizes: Vec<f64> =
                e.iter().filter(|s| s.phase == Phase::Download && s.total > 1000.0).map(|s| s.got).collect();
            assert!(sizes.len() == 9 && sizes.is_sorted(), "{size}: {e:?}");
            assert_eq!(e.iter().filter(|s| s.phase == Phase::Install).count(), 1, "{size}");
            assert_eq!(e.last().unwrap().phase, Phase::Install);
        }
    }

    #[test]
    fn a_store_package_shows_its_percentage() {
        // ChatGPT, Windows Terminal: no "Downloading https://" line and no sizes, only the taskbar percentage
        let mut p = Progress::new(|_| {});
        p.feed("Хэш установщика успешно проверен\r\nЗапуск установки пакета...\x1b]9;4;3;0\x1b\\\r\n");
        assert_eq!(p.state.phase, Phase::Prepare);
        p.feed("\x1b]9;4;1;40\x1b\\████▌  40%\r");
        assert_eq!(p.state, State { phase: Phase::Download, got: 40.0, total: 100.0 });
        p.feed("\x1b]9;4;0;0\x1b\\\r\nУспешно установлено.\r\n");
        assert_eq!(p.state.phase, Phase::Install);
    }
}
