//! The file table of an NTFS drive. Walking through a million files asks the drive for every folder, which takes minutes,
//! and on a hard disk much longer. The table has all of them in one piece, with their real size on the drive, and a file
//! with several names stands in it once. It is only read, and whenever something in it is not as expected, the folders are
//! walked through instead.

use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::PathBuf;

use crate::Job;
use crate::space::{Node, SMALL, Space, Top, folder_of};

/// The folder everything lies in has this place in every table.
const ROOT: usize = 5;
/// Bytes read at once.
const PIECE: u64 = 4 << 20;
/// Nobody has so many files, and the memory for more would be missed.
const MOST: u64 = 1 << 25;

fn wrong(what: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, format!("file table: {what}"))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// What the first sector of the drive says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    /// Bytes of a cluster and of a record in the table.
    cluster: u64,
    record: usize,
    /// Where the table begins, in bytes.
    table: u64,
    /// Bytes of the whole drive.
    total: u64,
}

fn shape(boot: &[u8]) -> Option<Shape> {
    if boot.get(3..11)? != b"NTFS    " {
        return None;
    }
    let sector = u64::from(u16_at(boot, 11)?);
    // Small numbers are meant as they are, large ones as a power of two
    let sectors = match boot[13] {
        n @ 0..=128 => u64::from(n),
        n => 1u64.checked_shl(256 - u32::from(n))?,
    };
    let cluster = sector.checked_mul(sectors)?;
    let record = match boot[64] as i8 {
        n @ 1.. => cluster.checked_mul(n as u64)?,
        n => 1u64.checked_shl(u32::from(n.unsigned_abs()))?,
    };
    let fits = cluster.is_power_of_two()
        && (512..=2 << 20).contains(&cluster)
        && record.is_power_of_two()
        && (512..=65536).contains(&record);
    let table = u64_at(boot, 48)?.checked_mul(cluster)?;
    let total = u64_at(boot, 40)?.saturating_mul(sector).min(1 << 50);
    fits.then_some(Shape { cluster, record: record as usize, table, total })
}

/// The last two bytes of every sector stand at the beginning of the record: whoever reads puts them back, and sees at once
/// when a record was written only in part.
fn mend(record: &mut [u8]) -> Option<()> {
    if record.get(..4)? != b"FILE" {
        return None;
    }
    let (at, count) = (usize::from(u16_at(record, 4)?), usize::from(u16_at(record, 6)?));
    let mark = u16_at(record, at)?;
    if count < 2 || (count - 1) * 512 > record.len() {
        return None;
    }
    for n in 1..count {
        let (end, real) = (n * 512 - 2, u16_at(record, at + 2 * n)?);
        if u16_at(record, end)? != mark {
            return None;
        }
        record[end..end + 2].copy_from_slice(&real.to_le_bytes());
    }
    Some(())
}

const FILE_NAME: u32 = 0x30;
const LIST: u32 = 0x20;
const DATA: u32 = 0x80;
const INDEX: u32 = 0xA0;

/// A part of a record: its kind, and all of its bytes.
fn parts(record: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut at = u16_at(record, 0x14).map_or(usize::MAX, usize::from);
    std::iter::from_fn(move || {
        let kind = u32_at(record, at).filter(|k| *k != u32::MAX)?;
        let length = u32_at(record, at + 4)? as usize;
        let part = record.get(at..at.checked_add(length)?).filter(|p| p.len() >= 24)?;
        at += length;
        Some((kind, part))
    })
}

fn content(part: &[u8]) -> Option<&[u8]> {
    if part[8] != 0 {
        return None;
    }
    let (length, from) = (u32_at(part, 0x10)? as usize, usize::from(u16_at(part, 0x14)?));
    part.get(from..from.checked_add(length)?)
}

/// The first cluster, `None` for a hole, and how many of them.
type Run = (Option<u64>, u64);

/// Where the content lies on the drive.
fn runs(part: &[u8]) -> Option<Vec<Run>> {
    if part[8] == 0 {
        return None;
    }
    let mut at = usize::from(u16_at(part, 0x20)?);
    let (mut out, mut place) = (Vec::new(), 0i64);
    loop {
        let head = *part.get(at)?;
        if head == 0 {
            return Some(out);
        }
        let (long, far) = (usize::from(head & 15), usize::from(head >> 4));
        if long == 0 || long > 8 || far > 8 {
            return None;
        }
        let number = |from: usize, count: usize| -> Option<i64> {
            let bytes = part.get(from..from + count)?;
            let first = if bytes.last()? & 0x80 != 0 { -1i64 } else { 0 };
            Some(bytes.iter().rev().fold(first, |n, b| n << 8 | i64::from(*b)))
        };
        let count = u64::try_from(number(at + 1, long)?).ok()?;
        let start = if far == 0 {
            None
        } else {
            place = place.checked_add(number(at + 1 + long, far)?)?;
            Some(u64::try_from(place).ok()?)
        };
        out.push((start, count));
        at += 1 + long + far;
    }
}

/// Bytes that a part really takes on the drive. Holes and what compression saves are not counted.
fn taken(part: &[u8], s: Shape) -> u64 {
    let all = runs(part).unwrap_or_default();
    let real = all.iter().filter(|(place, _)| place.is_some()).map(|(_, count)| count.saturating_mul(s.cluster));
    real.fold(0, u64::saturating_add).min(s.total)
}

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    /// Of a file: what it takes. Of a folder: its own list and the small files in it, `files` of them.
    bytes: u64,
    parent: u32,
    name: u32,
    files: u32,
    length: u16,
    kind: u8,
}

const USED: u8 = 1;
const FOLDER: u8 = 2;

/// One more name of a file.
struct Link {
    entry: u32,
    parent: u32,
    name: u32,
    length: u16,
}

#[derive(Default)]
struct Table {
    /// So many records there are.
    count: usize,
    entries: Vec<Entry>,
    names: Vec<u16>,
    links: Vec<Link>,
    bytes: u64,
    files: u64,
}

impl Table {
    fn add(&mut self, number: usize, record: &[u8], s: Shape) -> Option<()> {
        let flags = u16_at(record, 0x16)?;
        if flags & 1 == 0 {
            return None; // deleted
        }
        // What does not fit into a record goes on in others, and those name the first one
        let other = Some(u64_at(record, 0x20)?).filter(|n| *n != 0).map(|n| (n & 0xFFFF_FFFF_FFFF) as usize);
        let at = other.unwrap_or(number);
        if at >= self.entries.len() && at < self.count {
            self.entries.resize(at + 1, Entry::default());
        }
        let (mut bytes, mut more) = (0u64, other.is_some());
        let folder = flags & 2 != 0;
        for (kind, part) in parts(record) {
            match kind {
                DATA | INDEX => bytes = bytes.saturating_add(taken(part, s)).min(s.total),
                LIST => more = true,
                _ => {}
            }
        }
        self.bytes += bytes;
        // A small file is only counted, so nobody needs its name
        let named = folder || more || bytes >= SMALL;
        for name in parts(record).filter(|(kind, _)| *kind == FILE_NAME).filter_map(|(_, part)| content(part)) {
            let (length, space) = (usize::from(*name.get(0x40)?), *name.get(0x41)?);
            if space == 2 {
                continue; // the short one for DOS
            }
            let parent = u32::try_from(u64_at(name, 0)? & 0xFFFF_FFFF_FFFF).ok()?;
            let letters = name.get(0x42..0x42 + 2 * length).filter(|_| named).unwrap_or_default();
            let (start, length) = (u32::try_from(self.names.len()).ok()?, (letters.len() / 2) as u16);
            self.names.extend(letters.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)));
            let entry = self.entries.get_mut(at)?;
            if entry.parent == 0 {
                (entry.parent, entry.name, entry.length) = (parent, start, length);
            } else {
                self.links.push(Link { entry: at as u32, parent, name: start, length });
            }
        }
        let entry = self.entries.get_mut(at)?;
        entry.bytes += bytes;
        if other.is_none() {
            entry.kind = USED | if folder { FOLDER } else { 0 };
            self.files += u64::from(!folder);
        }
        Some(())
    }

    fn is_folder(&self, n: usize) -> bool {
        self.entries.get(n).is_some_and(|e| e.kind == USED | FOLDER)
    }

    fn name(&self, e: &Entry) -> String {
        let from = e.name as usize;
        String::from_utf16_lossy(self.names.get(from..from + usize::from(e.length)).unwrap_or_default())
    }

    /// The folder with this path, from the root down.
    fn find(&self, path: &[&str]) -> Option<u32> {
        path.iter().try_fold(ROOT as u32, |parent, name| {
            let is =
                |e: &Entry| e.kind == USED | FOLDER && e.parent == parent && self.name(e).eq_ignore_ascii_case(name);
            self.entries.iter().position(is).map(|n| n as u32)
        })
    }

    fn lies_in(&self, mut n: u32, folder: u32) -> bool {
        for _ in 0..256 {
            if n == folder {
                return true;
            }
            match self.entries.get(n as usize) {
                Some(e) if n as usize != ROOT => n = e.parent,
                _ => return false,
            }
        }
        false
    }

    /// Most files of Windows also have a name among its spare parts. They belong where Windows uses them.
    fn choose_names(&mut self) {
        let Some(spare) = self.find(&["Windows", "WinSxS"]) else { return };
        for link in std::mem::take(&mut self.links) {
            let now = self.entries[link.entry as usize].parent;
            if self.lies_in(now, spare) && !self.lies_in(link.parent, spare) {
                let entry = &mut self.entries[link.entry as usize];
                (entry.parent, entry.name, entry.length) = (link.parent, link.name, link.length);
            }
        }
    }

    fn into_space(mut self, root: String) -> Space {
        self.choose_names();
        // Small files go into the sum of their folder, the others stand in a list ordered by folder
        let mut listed: Vec<(u32, u32)> = Vec::new();
        for n in 0..self.entries.len() {
            let e = self.entries[n];
            if e.kind & USED == 0 || n == ROOT || !self.is_folder(e.parent as usize) {
                continue;
            }
            if e.kind & FOLDER != 0 || e.bytes >= SMALL {
                listed.push((e.parent, n as u32));
            } else {
                let folder = &mut self.entries[e.parent as usize];
                folder.bytes += e.bytes;
                folder.files += 1;
            }
        }
        listed.sort_unstable();
        let mut top = Top::default();
        let node = self.folder(ROOT as u32, root.clone(), &listed, &mut top, &root, 0);
        Space { root: node, largest: top.sorted() }
    }

    fn folder(&self, n: u32, name: String, listed: &[(u32, u32)], top: &mut Top, path: &str, depth: usize) -> Node {
        let from = listed.partition_point(|(parent, _)| *parent < n);
        let mine = listed[from..].iter().take_while(|(parent, _)| *parent == n);
        let mut inside = Vec::new();
        for (_, child) in mine {
            let e = &self.entries[*child as usize];
            let name = self.name(e);
            let path = if path.ends_with('\\') { format!("{path}{name}") } else { format!(r"{path}\{name}") };
            if e.kind & FOLDER == 0 {
                top.add(e.bytes, || PathBuf::from(&path));
                inside.push(Node { name, bytes: e.bytes, files: 1, ..Node::default() });
            } else if depth < 2000 {
                inside.push(self.folder(*child, name, listed, top, &path, depth + 1));
            }
        }
        let own = &self.entries[n as usize];
        folder_of(name, inside, (own.bytes, u64::from(own.files)))
    }
}

/// Where the table itself lies. A table in many pieces has them written down in several records.
fn pieces(drive: &mut (impl Read + Seek), s: Shape) -> io::Result<(Vec<(u64, u64)>, u64)> {
    let mut first = vec![0; s.record];
    read_at(drive, s.table, &mut first)?;
    mend(&mut first).ok_or_else(|| wrong("its first record"))?;
    let data = |record: &[u8]| -> Vec<(u64, Vec<Run>)> {
        let unnamed = parts(record).filter(|(kind, part)| *kind == DATA && part[9] == 0);
        unnamed.filter_map(|(_, part)| Some((u64_at(part, 0x10)?, runs(part)?))).collect()
    };
    let size = parts(&first).find(|(kind, part)| *kind == DATA && part[9] == 0 && part[8] != 0);
    let size = size.and_then(|(_, part)| u64_at(part, 0x30)).ok_or_else(|| wrong("its size"))?;
    let mut found = data(&first);
    let flat = |found: &[(u64, Vec<Run>)]| -> Option<Vec<(u64, u64)>> {
        let mut out = Vec::new();
        let mut next = 0;
        for (start, runs) in found {
            if *start != next {
                break;
            }
            for (place, count) in runs {
                out.push((place.as_ref()?.checked_mul(s.cluster)?, count.checked_mul(s.cluster)?));
                next = count.checked_add(next)?;
            }
        }
        Some(out)
    };
    if let Some((_, part)) = parts(&first).find(|(kind, _)| *kind == LIST) {
        let list = match content(part) {
            Some(list) => list.to_vec(),
            None => {
                let (mut list, size) = (Vec::new(), u64_at(part, 0x30).filter(|n| *n < 1 << 20));
                for (place, count) in runs(part).unwrap_or_default() {
                    let place = place.ok_or_else(|| wrong("a hole in its list"))?;
                    let from = list.len();
                    list.resize(from + count.saturating_mul(s.cluster).min(1 << 20) as usize, 0);
                    read_at(drive, place.saturating_mul(s.cluster), &mut list[from..])?;
                }
                list.truncate(size.ok_or_else(|| wrong("the size of its list"))? as usize);
                list
            }
        };
        let (mut at, mut numbers) = (0, Vec::new());
        while let (Some(kind), Some(length)) = (u32_at(&list, at), u16_at(&list, at + 4)) {
            let number = u64_at(&list, at + 16).map(|n| n & 0xFFFF_FFFF_FFFF);
            numbers.extend(number.filter(|n| kind == DATA && *n != 0));
            if length == 0 {
                break;
            }
            at += usize::from(length);
        }
        numbers.dedup();
        for number in numbers {
            // The record lies in a piece that is known by now
            let known = flat(&found).ok_or_else(|| wrong("a hole"))?;
            let mut offset = number.saturating_mul(s.record as u64);
            let piece = known.iter().find_map(|(place, length)| {
                let here = (offset < *length).then(|| place.saturating_add(offset));
                offset = offset.saturating_sub(*length);
                here
            });
            let mut record = vec![0; s.record];
            read_at(drive, piece.ok_or_else(|| wrong("a piece out of order"))?, &mut record)?;
            mend(&mut record).ok_or_else(|| wrong("a broken piece"))?;
            found.extend(data(&record));
            found.sort_by_key(|(start, _)| *start);
        }
    }
    let all = flat(&found).ok_or_else(|| wrong("a hole"))?;
    if all.iter().map(|(_, length)| *length).fold(0, u64::saturating_add) < size {
        return Err(wrong("a part of it is missing"));
    }
    Ok((all, size))
}

fn read_at(drive: &mut (impl Read + Seek), at: u64, into: &mut [u8]) -> io::Result<()> {
    drive.seek(SeekFrom::Start(at))?;
    drive.read_exact(into)
}

/// Read the table of a drive. `root` is its name, `C:\`. `job` hears how much has been seen; cancelled, it is an error.
pub fn read(drive: &mut (impl Read + Seek), root: &str, job: &Job) -> io::Result<Space> {
    let mut boot = [0; 4096];
    read_at(drive, 0, &mut boot)?;
    let s = shape(&boot).ok_or_else(|| wrong("not NTFS"))?;
    let (all, size) = pieces(drive, s)?;
    if size / s.record as u64 > MOST {
        return Err(wrong("too long"));
    }
    let count = (size / s.record as u64) as usize;
    let mut table = Table { count, ..Table::default() };
    let (mut buffer, mut number) = (Vec::with_capacity(PIECE as usize + s.record), 0);
    for (place, length) in all {
        let mut done = 0;
        while done < length && number < count {
            if job.cancelled() {
                return Err(ErrorKind::Interrupted.into());
            }
            let now = PIECE.min(length - done);
            let from = buffer.len();
            buffer.resize(from + now as usize, 0);
            read_at(drive, place.saturating_add(done), &mut buffer[from..])?;
            done += now;
            let whole = buffer.len() / s.record * s.record;
            for record in buffer[..whole].chunks_exact_mut(s.record) {
                if number < count && mend(record).is_some() {
                    table.add(number, record, s);
                }
                number += 1;
            }
            buffer.drain(..whole); // a record may go on in the next piece
            job.step("space", table.bytes, table.files);
        }
    }
    if !table.is_folder(ROOT) {
        return Err(wrong("no root"));
    }
    Ok(table.into_space(root.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const CLUSTER: usize = 4096;
    const MB: u64 = 1 << 20;

    fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
        b[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn inner(kind: u32, content: &[u8]) -> Vec<u8> {
        let mut p = vec![0; (24 + content.len()).next_multiple_of(8)];
        put(&mut p, 0, &kind.to_le_bytes());
        let length = p.len() as u32;
        put(&mut p, 4, &length.to_le_bytes());
        put(&mut p, 0x10, &(content.len() as u32).to_le_bytes());
        put(&mut p, 0x14, &24u16.to_le_bytes());
        put(&mut p, 24, content);
        p
    }

    fn named(parent: u64, space: u8, name: &str) -> Vec<u8> {
        let letters: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut c = vec![0; 0x42];
        put(&mut c, 0, &(parent | 7 << 48).to_le_bytes());
        (c[0x40], c[0x41]) = ((letters.len() / 2) as u8, space);
        c.extend(letters);
        inner(FILE_NAME, &c)
    }

    /// Content outside of the record: cluster counts with the distance from the run before, `None` for a hole.
    fn outer(kind: u32, start: u64, size: u64, runs: &[(u64, Option<i64>)]) -> Vec<u8> {
        let mut p = vec![0; 0x40];
        for (count, place) in runs {
            p.push(if place.is_some() { 0x44 } else { 0x04 });
            p.extend((*count as u32).to_le_bytes());
            p.extend(place.map(|n| (n as i32).to_le_bytes()).into_iter().flatten());
        }
        p.push(0);
        p.resize(p.len().next_multiple_of(8), 0);
        let length = p.len() as u32;
        put(&mut p, 0, &kind.to_le_bytes());
        put(&mut p, 4, &length.to_le_bytes());
        p[8] = 1;
        put(&mut p, 0x10, &start.to_le_bytes());
        put(&mut p, 0x20, &0x40u16.to_le_bytes());
        put(&mut p, 0x30, &size.to_le_bytes());
        p
    }

    fn record(flags: u16, first: u64, parts: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0; 1024];
        put(&mut r, 0, b"FILE");
        put(&mut r, 4, &0x30u16.to_le_bytes());
        put(&mut r, 6, &3u16.to_le_bytes());
        put(&mut r, 0x14, &0x38u16.to_le_bytes());
        put(&mut r, 0x16, &flags.to_le_bytes());
        put(&mut r, 0x20, &first.to_le_bytes());
        let mut at = 0x38;
        for p in parts {
            put(&mut r, at, p);
            at += p.len();
        }
        put(&mut r, at, &u32::MAX.to_le_bytes());
        // The way the drive keeps it: a mark at the end of every sector, the real bytes at the beginning
        put(&mut r, 0x30, &[0xAB, 0xCD]);
        for n in 1..=2 {
            let real = [r[n * 512 - 2], r[n * 512 - 1]];
            put(&mut r, 0x30 + 2 * n, &real);
            put(&mut r, n * 512 - 2, &[0xAB, 0xCD]);
        }
        r
    }

    fn mb(n: u64) -> u64 {
        n * MB / CLUSTER as u64
    }

    /// A drive whose table lies in two pieces, the second of which is only written down in another record.
    fn drive() -> Vec<u8> {
        let file = |parent, name, size| {
            record(1, 0, &[named(parent, 1, name), outer(DATA, 0, size * MB, &[(mb(size), Some(90_000))])])
        };
        let folder = |parent, name| record(3, 0, &[named(parent, 3, name)]);
        let list: Vec<u8> = [(DATA, 0u64, 0u64), (DATA, 4, 15)]
            .iter()
            .flat_map(|(kind, start, number)| {
                let mut e = vec![0; 32];
                put(&mut e, 0, &kind.to_le_bytes());
                put(&mut e, 4, &32u16.to_le_bytes());
                put(&mut e, 8, &start.to_le_bytes());
                put(&mut e, 16, &(number | 3 << 48).to_le_bytes());
                e
            })
            .collect();
        let deleted =
            |parent, name| record(0, 0, &[named(parent, 1, name), outer(DATA, 0, 9 * MB, &[(mb(9), Some(5))])]);
        let mut table: Vec<Vec<u8>> = vec![
            record(1, 0, &[inner(LIST, &list), named(5, 3, "$MFT"), outer(DATA, 0, 32 * 1024, &[(4, Some(10))])]),
            vec![0; 1024],
            vec![0; 1024],
            vec![0; 1024],
            vec![0; 1024],
            record(3, 0, &[named(5, 3, "."), outer(INDEX, 0, 8192, &[(2, Some(70_000))])]),
            folder(5, "Windows"),
            folder(6, "WinSxS"),
            folder(6, "System32"),
            // One file with two names and a short one, first among the spare parts
            record(
                1,
                0,
                &[
                    named(7, 1, "spare.dll"),
                    named(8, 2, "SHELL3~1.DLL"),
                    named(8, 1, "shell32.dll"),
                    outer(DATA, 0, 8 * MB, &[(mb(8), Some(1000))]),
                ],
            ),
            file(8, "config.bin", 3),
            record(1, 0, &[named(8, 1, "tiny.ini"), inner(DATA, b"a=b")]),
            // Most of it is a hole: a disk of a virtual machine, or a file that lives in the cloud
            record(1, 0, &[named(5, 1, "диск.vhdx"), outer(DATA, 0, 500 * MB, &[(mb(2), Some(400)), (mb(498), None)])]),
            // Goes on in the record after the next, where also another stream of it stands
            record(
                1,
                0,
                &[
                    inner(LIST, &[0; 32]),
                    named(5, 1, "film.mkv"),
                    outer(DATA, 0, 30 * MB, &[(mb(10), Some(500)), (mb(5), Some(-90))]),
                ],
            ),
            deleted(5, "gone.bin"),
            record(1, 0, &[outer(DATA, 4, 0, &[(4, Some(20))])]), // the second piece of the table
            record(1, 13 | 1 << 48, &[outer(DATA, mb(15), 0, &[(mb(15), Some(900))])]),
            folder(5, "Games"),
            file(17, "level.pak", 40),
            file(99, "orphan.bin", 7),
            record(1, 0, &[named(17, 1, "save.dat"), outer(DATA, 0, 4096, &[(1, Some(9))])]),
        ];
        // The record that names the second piece belongs to the first one
        table[15] = {
            let mut r = record(1, 0, &[outer(DATA, 4, 0, &[(4, Some(20))])]);
            put(&mut r, 0x20, &(1u64 << 48).to_le_bytes());
            r
        };
        table.push(b"BAAD".iter().copied().chain([0; 1020]).collect());
        table.resize(32, vec![0; 1024]);
        let mut d = vec![0; 30 * CLUSTER];
        put(&mut d, 3, b"NTFS    ");
        put(&mut d, 40, &(2u64 << 30).to_le_bytes());
        put(&mut d, 11, &512u16.to_le_bytes());
        (d[13], d[64]) = (8, 0xF6);
        put(&mut d, 48, &10u64.to_le_bytes());
        let table = table.concat();
        put(&mut d, 10 * CLUSTER, &table[..4 * CLUSTER]);
        put(&mut d, 20 * CLUSTER, &table[4 * CLUSTER..]);
        d
    }

    #[test]
    fn a_whole_drive() {
        let s = read(&mut Cursor::new(drive()), r"C:\", &Job::silent()).unwrap();
        let brief = |n: &Node| n.inside.iter().map(|n| (n.name.clone(), n.bytes / MB)).collect::<Vec<_>>();
        let is = |list: &[(&str, u64)]| list.iter().map(|(n, b)| (n.to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(brief(&s.root), is(&[("Games", 40), ("film.mkv", 30), ("Windows", 11), ("диск.vhdx", 2)]));
        let windows = &s.root.inside[2];
        assert_eq!(brief(windows), is(&[("System32", 11)]), "a file with two names is counted where Windows uses it");
        assert_eq!(windows.rest, (0, 0), "the empty folder of spare parts");
        let system = &windows.inside[0];
        assert_eq!(brief(system), is(&[("shell32.dll", 8), ("config.bin", 3)]));
        assert_eq!((system.files, system.rest), (3, (0, 1)));
        assert_eq!(s.root.inside[0].rest, (4096, 1));
        assert_eq!(s.root.rest, (4 * 4096 + 2 * 4096 + 4 * 4096, 1), "the table and the list of the root");
        assert_eq!(s.largest[0], (r"C:\Games\level.pak".into(), 40 * MB));
        assert_eq!(s.largest[3], (r"C:\Windows\System32\config.bin".into(), 3 * MB));
        assert_eq!(s.path(&[2, 0, 1]).to_string_lossy(), r"C:\Windows\System32\config.bin");
    }

    #[test]
    fn rubbish_is_an_error_and_never_a_panic() {
        let whole = drive();
        let job = Job::silent();
        assert!(read(&mut Cursor::new(vec![0; 8192]), r"C:\", &job).is_err());
        for cut in [0, 100, 4096, 41_000, 60_000] {
            assert!(read(&mut Cursor::new(whole[..cut].to_vec()), r"C:\", &job).is_err(), "{cut}");
        }
        // One byte after the other is spoiled: whatever comes out of it, it ends
        let mut random = 12345u64;
        for _ in 0..4000 {
            let mut d = whole.clone();
            for _ in 0..3 {
                random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                let at = [(random >> 20) as usize % 72, 10 * CLUSTER + (random >> 24) as usize % (4 * CLUSTER)];
                let at = at[usize::from(random >> 60 > 2)];
                d[at] = (random >> 50) as u8;
            }
            let _ = read(&mut Cursor::new(d), r"C:\", &job);
        }
        job.cancel();
        assert_eq!(read(&mut Cursor::new(whole), r"C:\", &job).unwrap_err().kind(), ErrorKind::Interrupted);
    }

    #[test]
    fn what_the_first_sector_says() {
        let d = drive();
        assert_eq!(shape(&d), Some(Shape { cluster: 4096, record: 1024, table: 40_960, total: 1 << 40 }));
        let with = |sectors: u8, record: u8| {
            let mut d = d.clone();
            (d[13], d[64]) = (sectors, record);
            shape(&d).map(|s| (s.cluster, s.record))
        };
        assert_eq!(with(8, 1), Some((4096, 4096)), "a disk with large sectors");
        assert_eq!(with(0xF4, 0xF6), Some((2 << 20, 1024)), "clusters of two megabytes");
        assert_eq!((with(0, 0xF6), with(3, 0xF6), with(8, 0x80)), (None, None, None));
    }
}
