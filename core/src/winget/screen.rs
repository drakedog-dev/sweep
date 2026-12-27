//! What a console window shows after a program has drawn on it.
//!
//! A pseudo console moves the cursor and erases with escape sequences instead of printing spaces, so a table can
//! only be read from the drawn screen, not from the raw text.

use std::collections::BTreeMap;

/// Wide enough that winget never shortens a name or an id with "…".
pub const COLS: usize = 512;
pub const ROWS: usize = 600;

struct Screen {
    lines: BTreeMap<usize, Vec<char>>,
    row: usize,
    col: usize,
    /// The row at the top of the window: what scrolled away above it stays readable.
    top: usize,
    cols: usize,
    rows: usize,
}

impl Screen {
    fn line(&mut self) -> &mut Vec<char> {
        self.lines.entry(self.row).or_default()
    }

    fn new_line(&mut self) {
        self.row += 1;
        if self.row - self.top >= self.rows {
            self.top = self.row - self.rows + 1;
        }
    }

    fn put(&mut self, c: char) {
        if self.col >= self.cols {
            self.col = 0;
            self.new_line();
        }
        let col = self.col;
        let line = self.line();
        if line.len() <= col {
            line.resize(col + 1, ' ');
        }
        line[col] = c;
        self.col += 1;
    }

    fn control(&mut self, params: &str, last: char) {
        if params.starts_with('?') {
            return;
        }
        let numbers: Vec<usize> = params.split(';').map(|n| n.parse().unwrap_or(0)).collect();
        let first = numbers.first().copied().unwrap_or(0);
        let n = first.max(1);
        let col = self.col;
        match last {
            'H' | 'f' => {
                self.row = self.top + n - 1;
                self.col = numbers.get(1).copied().unwrap_or(1).max(1) - 1;
            }
            'G' | '`' => self.col = n - 1,
            'd' => self.row = self.top + n - 1,
            'C' => self.col += n,
            'D' => self.col = col.saturating_sub(n),
            'A' => self.row = self.row.saturating_sub(n).max(self.top),
            'B' => self.row += n,
            'E' => (self.row, self.col) = (self.row + n, 0),
            'F' => (self.row, self.col) = (self.row.saturating_sub(n).max(self.top), 0),
            'K' => match first {
                0 => self.line().truncate(col),
                1 => self.line().iter_mut().take(col + 1).for_each(|c| *c = ' '),
                _ => self.line().clear(),
            },
            'X' => self.line().iter_mut().skip(col).take(n).for_each(|c| *c = ' '),
            'P' => {
                let line = self.line();
                let from = col.min(line.len());
                line.drain(from..(from + n).min(line.len()));
            }
            '@' => {
                let line = self.line();
                if col < line.len() {
                    line.splice(col..col, std::iter::repeat_n(' ', n));
                }
            }
            'J' => match first {
                0 => {
                    self.line().truncate(col);
                    let row = self.row;
                    self.lines.retain(|r, _| *r <= row);
                }
                2 | 3 => {
                    let top = self.top;
                    self.lines.retain(|r, _| *r < top);
                }
                _ => {}
            },
            'S' => (self.top, self.row) = (self.top + n, self.row + n),
            _ => {}
        }
    }
}

/// An escape sequence at the start of `text`: its length in bytes, and for `ESC [` its parameters and last letter.
fn escape(text: &str) -> (usize, Option<(&str, char)>) {
    let body = &text[1..];
    match body.chars().next() {
        Some('[') => {
            let rest = &body[1..];
            let params = rest.find(|c: char| !matches!(c, '0'..='9' | ';' | '?')).unwrap_or(rest.len());
            let after = &rest[params..];
            let middle = after.find(|c: char| !(' '..='/').contains(&c)).unwrap_or(after.len());
            match after[middle..].chars().next() {
                Some(last @ '@'..='~') => (2 + params + middle + 1, Some((&rest[..params], last))),
                _ => (2, None),
            }
        }
        Some(']') => {
            let rest = &body[1..];
            let end = rest.find(['\x07', '\x1b']).unwrap_or(rest.len());
            let close = if rest[end..].starts_with('\x07') {
                1
            } else if rest[end..].starts_with("\x1b\\") {
                2
            } else {
                0
            };
            (2 + end + close, None)
        }
        Some(c) => (1 + c.len_utf8(), None),
        None => (1, None),
    }
}

/// Draw `text` and return the lines, without spaces at their ends.
pub fn draw(text: &str, cols: usize, rows: usize) -> Vec<String> {
    let mut s = Screen { lines: BTreeMap::new(), row: 0, col: 0, top: 0, cols, rows };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let (len, control) = escape(rest);
            if let Some((params, last)) = control {
                s.control(params, last);
            }
            rest = &rest[len..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '\r' => s.col = 0,
            '\n' => s.new_line(),
            '\x08' => s.col = s.col.saturating_sub(1),
            '\t' => s.col = (s.col / 8 + 1) * 8,
            c if c >= ' ' && c != '\x7f' && c != '\u{feff}' => s.put(c),
            _ => {}
        }
    }
    let (Some(first), Some(last)) = (s.lines.keys().next().copied(), s.lines.keys().last().copied()) else {
        return Vec::new();
    };
    (first..=last)
        .map(|n| s.lines.get(&n).map(|l| l.iter().collect::<String>().trim_end().to_string()).unwrap_or_default())
        .collect()
}

/// Output of a plain pipe as clean lines: no colours, and only the final state of lines that a spinner or a
/// progress bar wrote over with carriage returns.
pub fn lines(text: &str) -> Vec<String> {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        plain.push_str(&rest[..at]);
        rest = &rest[at + escape(&rest[at..]).0..];
    }
    plain.push_str(rest);
    plain
        .replace('\u{feff}', "")
        .split('\n')
        .map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().trim_end().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_moves_and_erasing() {
        let text = concat!(
            "\x1b[?25l\x1b[2J\x1b[m\x1b[H\x1b]0;winget\x07   -\r   \\\r\x1b[K",
            "Name\x1b[6CId\x1b[11CVersion\x1b[3CAvailable\r\n",
            "7-Zip\x1b[5C7zip.7zip\x1b[4C23.01\x1b[5C26.05\x1b[30X\r\n",
            "\x1b[2;11HZZZ\x1b[2;11H7zi\x1b[?25h"
        );
        let s = draw(text, 120, 40);
        assert_eq!(s[0], "Name      Id           Version   Available");
        assert_eq!(s[1], "7-Zip     7zip.7zip    23.01     26.05");
    }

    #[test]
    fn scrolling_keeps_what_went_up() {
        let text: String = (0..30).map(|i| format!("line {i}\r\n")).collect::<String>() + "\x1b[1;1Htop";
        let s = draw(&text, 40, 10);
        assert_eq!((s[0].as_str(), s.last().unwrap().as_str()), ("line 0", "line 29"));
        assert!(s.contains(&"tope 21".to_string()));
    }

    #[test]
    fn editing_inside_a_line() {
        assert_eq!(draw("abcdef\x1b[3G\x1b[2P", 80, 5), ["abef"]);
        assert_eq!(draw("abcdef\x1b[3G\x1b[2@", 80, 5), ["ab  cdef"]);
        assert_eq!(draw("abcdef\x1b[3G\x1b[1K", 80, 5), ["   def"]);
        assert_eq!(draw("ab\tc\x08d", 80, 5), ["ab      d"]);
        assert_eq!(draw("one\r\ntwo\x1b[1;2H\x1b[J", 80, 5), ["o"]);
    }

    #[test]
    fn broken_sequences_do_no_harm() {
        for text in ["\x1b", "\x1b[", "\x1b[12", "\x1b]9;4;1", "\x1b[Ж", "\x1bЖx", "\x1b[999999999999999999999C"] {
            draw(text, 80, 5);
            lines(text);
        }
        assert!(draw("", 80, 5).is_empty());
    }

    #[test]
    fn a_pipe_keeps_the_last_state_of_a_line() {
        assert_eq!(lines("\x1b[96m  -\r  \\\r\x1b[0mDone\r\nnext  \r\n"), ["Done", "next", ""]);
    }
}
