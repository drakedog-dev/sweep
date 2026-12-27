//! What a shortcut (`.lnk`) starts, read from the file itself: [MS-SHLLINK].

use std::path::Path;

use crate::sys;

/// The program and its arguments; `None` for shortcuts that name no file (Store apps, Control Panel pages).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub program: String,
    pub arguments: String,
    /// It opens a folder.
    pub folder: bool,
}

impl Target {
    /// Not a document, a page or a folder of the user.
    pub fn is_program(&self) -> bool {
        let program = self.program.to_lowercase();
        !self.folder && [".exe", ".com", ".scr", ".msc"].iter().any(|end| program.ends_with(end))
    }
}

pub fn read(file: &Path) -> Option<Target> {
    parse(&std::fs::read(file).ok()?)
}

/// `FILE_ATTRIBUTE_DIRECTORY` of the target, as it was when the shortcut was made.
const IS_FOLDER: u32 = 1 << 4;
const HAS_ID_LIST: u32 = 1;
const HAS_LINK_INFO: u32 = 1 << 1;
/// Name, relative path, working folder, arguments and icon follow in this order, each only when its bit is set.
const TEXTS: [u32; 5] = [1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6];
const ARGUMENTS: u32 = 1 << 5;
const IS_UNICODE: u32 = 1 << 7;
/// Windows Installer decides what such a shortcut starts; the path in it is only the icon.
const HAS_DARWIN_ID: u32 = 1 << 12;
const ENVIRONMENT_BLOCK: u32 = 0xA000_0001;

fn u16_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?).into())
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)).ok()
}

/// Text up to its closing zero.
fn ansi(data: &[u8]) -> String {
    sys::ansi_text(data.split(|&b| b == 0).next().unwrap_or_default())
}

fn utf16(data: &[u8]) -> String {
    let units = data.as_chunks().0.iter().copied().map(u16::from_le_bytes).take_while(|&u| u != 0);
    String::from_utf16_lossy(&units.collect::<Vec<u16>>())
}

fn parse(data: &[u8]) -> Option<Target> {
    if u32_at(data, 0)? != 0x4C || data.get(4..8)? != [0x01, 0x14, 0x02, 0x00] {
        return None;
    }
    let flags = u32_at(data, 0x14)? as u32;
    if flags & HAS_DARWIN_ID != 0 {
        return None;
    }
    let folder = u32_at(data, 0x18)? as u32 & IS_FOLDER != 0;
    let mut at = 0x4C;
    let mut items: &[u8] = &[];
    if flags & HAS_ID_LIST != 0 {
        let size = u16_at(data, at)?;
        items = data.get(at + 2..at + 2 + size)?;
        at += 2 + size;
    }
    let mut program = String::new();
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(data, at)?;
        let info = data.get(at..at.checked_add(size)?)?;
        // The plain path knows one encoding only, that of the PC where the shortcut was made. The list of shell items is
        // in Unicode, so it is asked first when the path has other letters than English ones
        let from_items = |path: &String| {
            let foreign = !path.is_ascii() || path.contains('?');
            if foreign && !items.is_empty() { sys::path_of_items(items) } else { None }
        };
        program = match local_path(info) {
            Some((path, true)) => path,
            Some((path, false)) => from_items(&path).unwrap_or(path),
            None => String::new(),
        };
        at += size;
    }
    let mut arguments = String::new();
    for bit in TEXTS.into_iter().filter(|bit| flags & bit != 0) {
        let count = u16_at(data, at)?;
        let (bytes, unicode) = if flags & IS_UNICODE != 0 { (count * 2, true) } else { (count, false) };
        if bit == ARGUMENTS {
            let text = data.get(at + 2..at + 2 + bytes)?;
            arguments = if unicode { utf16(text) } else { ansi(text) };
        }
        at += 2 + bytes;
    }
    // Without a plain path the target may still be there with variables: %windir%\system32\cmd.exe
    while program.is_empty() {
        let Some(size) = u32_at(data, at).filter(|size| *size >= 8) else { break };
        let block = data.get(at..at.checked_add(size)?)?;
        if u32_at(block, 4)? as u32 == ENVIRONMENT_BLOCK {
            let wide = utf16(block.get(8 + 260..).unwrap_or_default());
            let text = if wide.is_empty() { ansi(block.get(8..).unwrap_or_default()) } else { wide };
            program = sys::expand_vars(&text);
        }
        at += size;
    }
    if program.is_empty() && !items.is_empty() {
        program = sys::path_of_items(items).unwrap_or_default();
    }
    let program = program.trim().trim_matches('"').to_string();
    (!program.is_empty()).then(|| Target { program, arguments: arguments.trim().to_string(), folder })
}

/// The path of a file on a disk of this PC or in the network, out of the LinkInfo structure, and whether it is written in
/// Unicode.
fn local_path(info: &[u8]) -> Option<(String, bool)> {
    let (header, flags) = (u32_at(info, 4)?, u32_at(info, 8)?);
    let tail = |at: usize| u32_at(info, at).filter(|&o| o != 0).and_then(|o| info.get(o..));
    let unicode = |at: usize| (header >= 0x24).then(|| tail(at)).flatten().map(utf16);
    let suffix = unicode(0x20).or_else(|| tail(0x18).map(ansi)).unwrap_or_default();
    if flags & 1 != 0 {
        let wide = unicode(0x1C);
        let is_wide = wide.is_some();
        return Some((wide.or_else(|| tail(0x10).map(ansi))? + &suffix, is_wide));
    }
    if flags & 2 != 0 {
        let share = tail(0x14)?;
        let name = share.get(u32_at(share, 8)?..).map(ansi).filter(|n| !n.is_empty())?;
        return Some((format!("{}\\{suffix}", name.trim_end_matches('\\')), false));
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn header(flags: u32) -> Vec<u8> {
        let mut out = vec![0u8; 0x4C];
        out[0] = 0x4C;
        out[4..8].copy_from_slice(&[0x01, 0x14, 0x02, 0x00]);
        out[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        out
    }

    fn text(s: &str) -> Vec<u8> {
        [(s.encode_utf16().count() as u16).to_le_bytes().to_vec(), wide(s)].concat()
    }

    /// LinkInfo with a local path in both encodings.
    fn link_info(ansi: &str, unicode: &str) -> Vec<u8> {
        let ansi = [ansi.as_bytes(), &[0]].concat();
        let unicode = [wide(unicode), vec![0, 0]].concat();
        let base = 0x24;
        let suffix = base + ansi.len();
        let base_w = suffix + 1;
        let suffix_w = base_w + unicode.len();
        let numbers = [suffix_w + 2, 0x24, 1, 0, base, 0, suffix, base_w, suffix_w];
        let mut out: Vec<u8> = numbers.iter().flat_map(|n| (*n as u32).to_le_bytes()).collect();
        out.extend(ansi);
        out.push(0);
        out.extend(unicode);
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_program_with_arguments() {
        let flags = HAS_ID_LIST | HAS_LINK_INFO | IS_UNICODE | TEXTS[1] | ARGUMENTS;
        let file = [
            header(flags),
            vec![3, 0, 9, 9, 9],
            link_info("C:\\???\\app.exe", "C:\\Игра\\app.exe"),
            text(r"..\app.exe"),
            text("-tray  -имя "),
            vec![0; 4],
        ]
        .concat();
        let got = parse(&file).unwrap();
        assert_eq!((got.program.as_str(), got.arguments.as_str()), ("C:\\Игра\\app.exe", "-tray  -имя"));
        // cut anywhere, the file gives nothing or the program, never a crash
        for end in 0..file.len() {
            if let Some(t) = parse(&file[..end]) {
                assert_eq!(t.program, "C:\\Игра\\app.exe");
            }
        }
    }

    /// The bytes of a shortcut to a program, a document or, with `folder`, to a folder.
    pub fn made(path: &str, folder: bool) -> Vec<u8> {
        let mut head = header(HAS_LINK_INFO | IS_UNICODE);
        head[0x18] = if folder { 0x10 } else { 0x20 };
        [head, link_info("C:\\?", path), vec![0; 4]].concat()
    }

    #[test]
    fn a_folder_and_a_document_are_not_programs() {
        let opens = |path: &str, folder: bool| parse(&made(path, folder)).unwrap();
        let folder = opens(r"C:\Users\Ann\Documents\Codex\Проект", true);
        assert!(folder.folder && !folder.is_program());
        assert_eq!(folder.program, r"C:\Users\Ann\Documents\Codex\Проект");
        assert!(!opens(r"C:\Work\site.exe", true).is_program(), "a folder may be called anything");
        assert!(opens(r"C:\Foo\foo.EXE", false).is_program());
        for other in [r"C:\Work\Plan.docx", r"C:\Work\run.bat", r"C:\Work\exe"] {
            assert!(!opens(other, false).is_program(), "{other}");
        }
    }

    #[test]
    fn a_target_with_variables() {
        let mut block = vec![0u8; 788];
        block[..4].copy_from_slice(&788u32.to_le_bytes());
        block[4..8].copy_from_slice(&ENVIRONMENT_BLOCK.to_le_bytes());
        let path = wide(r"C:\Windows\system32\cmd.exe");
        block[268..268 + path.len()].copy_from_slice(&path);
        let other = [12u32.to_le_bytes(), 0xA000_0005u32.to_le_bytes(), [0; 4]].concat();
        let file = [header(IS_UNICODE), other, block, vec![0; 4]].concat();
        assert_eq!(parse(&file).unwrap().program, r"C:\Windows\system32\cmd.exe");
    }

    #[test]
    fn not_a_program() {
        assert_eq!(parse(&[header(HAS_ID_LIST), vec![2, 0, 1, 1], vec![0; 4]].concat()), None, "a Store app");
        assert_eq!(parse(b"[InternetShortcut]\r\nURL=https://example.com"), None);
        assert_eq!(parse(&[]), None);
    }
}
