//! Zip archives: reading entries (stored or deflated) and writing deflated ones. No Zip64,
//! encryption or multi-part archives.

/// An archive read into memory: its entries by name.
pub struct ZipReader<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry>,
    /// Where each name's (first) entry is.
    by_name: std::collections::HashMap<String, usize>,
}

#[derive(Clone)]
struct Entry {
    name: String,
    method: u16,
    flags: u16,
    compressed: usize,
    size: usize,
    crc: u32,
    local: usize,
    attributes: u32,
}

/// What the directory claims of an entry, for a reader that can't take an archive at its word.
pub struct EntryFacts<'a> {
    pub name: &'a str,
    pub size: usize,
    pub compressed: usize,
    pub encrypted: bool,
    /// A plain file, by its attributes: not a link, a folder or a device.
    pub plain: bool,
}

/// The largest entry read: anything claiming more is refused.
const MAX_ENTRY: usize = 1 << 30;

impl<'a> ZipReader<'a> {
    /// The archive in `bytes`, if it is one.
    pub fn new(bytes: &'a [u8]) -> Option<ZipReader<'a>> {
        let from = bytes.len().saturating_sub(TAIL);
        let end = end_record(bytes.get(from..)?)? + from;
        let count = usize::from(u16le(bytes, end + 10)?);
        let at = usize::try_from(u32le(bytes, end + 16)?).ok()?;
        let entries = central_entries(bytes, at, count)?;
        let mut by_name = std::collections::HashMap::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_name.entry(e.name.clone()).or_insert(i);
        }
        Some(ZipReader { bytes, entries, by_name })
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(name).and_then(|&i| self.entries.get(i))
    }

    /// Every entry's name, folders included.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// What the directory claims of each entry, in order, those of a repeated name too.
    pub fn facts(&self) -> impl Iterator<Item = EntryFacts<'_>> {
        self.entries.iter().map(|e| {
            // the kind of file in a Unix mode, and a DOS folder's bit
            let kind = (e.attributes >> 16) & 0o170_000;
            let plain = (kind == 0 || kind == 0o100_000) && e.attributes & 0x10 == 0 && !e.name.ends_with('/');
            EntryFacts { name: &e.name, size: e.size, compressed: e.compressed, encrypted: e.flags & 1 != 0, plain }
        })
    }

    /// Whether each entry's own header names what the directory says it does: two readers of an
    /// archive that doesn't would see different files.
    pub fn names_agree(&self) -> bool {
        self.entries.iter().all(|e| {
            let named = || {
                let len = usize::from(u16le(self.bytes, e.local.checked_add(26)?)?);
                (u32le(self.bytes, e.local)? == 0x0403_4B50).then_some(())?;
                let start = e.local.checked_add(30)?;
                self.bytes.get(start..start.checked_add(len)?)
            };
            named().is_some_and(|n| String::from_utf8_lossy(n) == e.name)
        })
    }

    /// The size entry `name` says it has once read (`read` gives no more).
    pub fn size(&self, name: &str) -> Option<usize> {
        self.entry(name).map(|e| e.size)
    }

    /// The contents of entry `name`; `None` if it is missing, damaged or of a kind not read.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entry(name)?;
        if e.size > MAX_ENTRY || e.compressed > MAX_ENTRY || u32le(self.bytes, e.local)? != 0x0403_4B50 {
            return None;
        }
        let name_len = usize::from(u16le(self.bytes, e.local.checked_add(26)?)?);
        let extra = usize::from(u16le(self.bytes, e.local.checked_add(28)?)?);
        let start = e.local.checked_add(30)?.checked_add(name_len)?.checked_add(extra)?;
        let raw = self.bytes.get(start..start.checked_add(e.compressed)?)?;
        let data = match e.method {
            0 => {
                if raw.len() != e.size {
                    return None;
                }
                raw.to_vec()
            }
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, e.size).ok()?,
            _ => return None,
        };
        (data.len() == e.size && crc32(&data) == e.crc).then_some(data)
    }
}

/// The end record is in the last 64 KiB of an archive (its comment can be that long).
const TAIL: usize = 22 + 0xFFFF;
/// Maximum central-directory size allocated when peeking archive filenames.
const MAX_CENTRAL_DIR: usize = 64 << 20;

/// Where the end record is in `tail`, the archive's last [`TAIL`] bytes (or all of it).
fn end_record(tail: &[u8]) -> Option<usize> {
    (0..tail.len().checked_sub(21)?).rev().find(|&i| tail.get(i..i + 4) == Some(&[0x50, 0x4B, 0x05, 0x06]))
}

/// The `count` entries the central directory at `at` in `bytes` lists.
fn central_entries(bytes: &[u8], mut at: usize, count: usize) -> Option<Vec<Entry>> {
    let mut entries = Vec::with_capacity(count.min(65_536));
    for _ in 0..count {
        if u32le(bytes, at)? != 0x0201_4B50 {
            return None;
        }
        let flags = u16le(bytes, at.checked_add(8)?)?;
        let method = u16le(bytes, at.checked_add(10)?)?;
        let crc = u32le(bytes, at.checked_add(16)?)?;
        let compressed = usize::try_from(u32le(bytes, at.checked_add(20)?)?).ok()?;
        let size = usize::try_from(u32le(bytes, at.checked_add(24)?)?).ok()?;
        let name_len = usize::from(u16le(bytes, at.checked_add(28)?)?);
        let extra = usize::from(u16le(bytes, at.checked_add(30)?)?);
        let comment = usize::from(u16le(bytes, at.checked_add(32)?)?);
        let attributes = u32le(bytes, at.checked_add(38)?)?;
        let local = usize::try_from(u32le(bytes, at.checked_add(42)?)?).ok()?;
        let name_start = at.checked_add(46)?;
        let name_end = name_start.checked_add(name_len)?;
        let name = String::from_utf8_lossy(bytes.get(name_start..name_end)?).into_owned();
        entries.push(Entry { name, method, flags, compressed, size, crc, local, attributes });
        at = name_end.checked_add(extra)?.checked_add(comment)?;
    }
    Some(entries)
}

/// The names in the archive at `path`, read from its end (the central directory) alone: a big
/// archive is told by what it holds without reading all of it.
pub fn names_in_file(path: &std::path::Path) -> Option<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let tail_len = len.min(TAIL as u64);
    file.seek(SeekFrom::Start(len - tail_len)).ok()?;
    let mut tail = vec![0; usize::try_from(tail_len).ok()?];
    file.read_exact(&mut tail).ok()?;
    let end = end_record(&tail)?;
    let count = usize::from(u16le(&tail, end + 10)?);
    let size = usize::try_from(u32le(&tail, end + 12)?).ok()?;
    let at = u64::from(u32le(&tail, end + 16)?);
    let cd_end = at.checked_add(u64::try_from(size).ok()?)?;
    if size > MAX_CENTRAL_DIR || cd_end > len {
        return None;
    }
    let mut directory = vec![0; size];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut directory).ok()?;
    Some(central_entries(&directory, 0, count)?.into_iter().map(|e| e.name).collect())
}

fn u16le(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Why an archive couldn't be written: one a zip without Zip64 can't hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// More than 65535 entries.
    TooManyEntries,
    /// An entry's data, size or offset, or the central directory's, past what a 32-bit field
    /// holds (4 GiB), or a name past 64 KiB.
    TooLarge,
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::TooManyEntries => f.write_str("the archive has more entries than a zip holds (65535)"),
            ZipError::TooLarge => {
                f.write_str("a name, size or offset is past what a zip without Zip64 holds (64 KiB, 4 GiB)")
            }
        }
    }
}

/// Writes an archive entry by entry.
#[derive(Default)]
pub struct ZipWriter {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
    /// What stopped the archive from being written, once something did: it isn't written at all.
    failed: Option<ZipError>,
}

/// An entry made ready to add with [`ZipWriter::add_ready`] (on any thread, for adding in order):
/// its data's checksum and size, and how it is written.
pub struct Ready {
    crc: u32,
    size: usize,
    method: u16,
    body: Vec<u8>,
}

impl Ready {
    /// `data` deflated if that makes it smaller, and `deflate` is asked (it isn't, for data
    /// already compressed that won't shrink); else stored.
    pub fn of(data: &[u8], deflate: bool) -> Ready {
        let (crc, size) = (crc32(data), data.len());
        if deflate {
            let deflated = miniz_oxide::deflate::compress_to_vec(data, 6);
            if deflated.len() < size {
                return Ready { crc, size, method: 8, body: deflated };
            }
        }
        Ready { crc, size, method: 0, body: data.to_vec() }
    }
}

impl ZipWriter {
    pub fn new() -> ZipWriter {
        ZipWriter::default()
    }

    /// Adds `data` as entry `name`, deflated (or stored, if deflating doesn't make it smaller).
    pub fn add(&mut self, name: &str, data: &[u8]) {
        self.add_ready(name, Ready::of(data, true));
    }

    /// Adds an entry made ready (perhaps on another thread) as entry `name`.
    pub fn add_ready(&mut self, name: &str, ready: Ready) {
        self.entry(name, ready.crc, ready.size, ready.method, &ready.body, 0);
    }

    /// Adds `data` as entry `name` stored as it is, starting at a multiple of `align` bytes into
    /// the archive (as USDZ packages ask: the local header padded with an extra field).
    pub fn add_aligned(&mut self, name: &str, data: &[u8], align: usize) {
        let align = align.max(1);
        let at = self.out.len() + 30 + name.len();
        let mut pad = (align - at % align) % align;
        // an extra field needs four bytes for its id and size
        if pad > 0 && pad < 4 {
            pad += align;
        }
        self.entry(name, crc32(data), data.len(), 0, data, pad);
    }

    /// An entry whose data (`size` bytes, checksum `crc`) is written as `body` by `method`.
    fn entry(&mut self, name: &str, crc: u32, size: usize, method: u16, body: &[u8], pad: usize) {
        if self.failed.is_some() {
            return;
        }
        let Some(count) = self.count.checked_add(1) else {
            self.failed = Some(ZipError::TooManyEntries);
            return;
        };
        // the fields a zip writes without Zip64: sizes and offsets 32 bits, lengths 16. One past
        // them can't be written, so the archive isn't written at all
        let (Some(local), Some(body_len), Some(size), Some(name_len), Some(pad_len)) = (
            u32::try_from(self.out.len()).ok(),
            u32::try_from(body.len()).ok(),
            u32::try_from(size).ok(),
            u16::try_from(name.len()).ok(),
            u16::try_from(pad).ok(),
        ) else {
            self.failed = Some(ZipError::TooLarge);
            return;
        };
        let name = name.as_bytes();
        let header = |sig: u32, central: bool| {
            let mut h = Vec::with_capacity(46 + name.len());
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // needed
            h.extend_from_slice(&0x0800u16.to_le_bytes()); // names are UTF-8
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // time
            h.extend_from_slice(&0x0021u16.to_le_bytes()); // date: 1980-01-01
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&body_len.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&name_len.to_le_bytes());
            let extra = if central { 0 } else { pad_len };
            h.extend_from_slice(&extra.to_le_bytes());
            if central {
                h.extend_from_slice(&0u16.to_le_bytes()); // comment
                h.extend_from_slice(&0u16.to_le_bytes()); // disk
                h.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
                h.extend_from_slice(&0u32.to_le_bytes()); // external attributes
                h.extend_from_slice(&local.to_le_bytes());
            }
            h.extend_from_slice(name);
            if !central && pad_len >= 4 {
                // padding: an extra field of our own id, its size what is left
                h.extend_from_slice(&0x1986u16.to_le_bytes());
                h.extend_from_slice(&(pad_len - 4).to_le_bytes());
                h.resize(h.len() + usize::from(pad_len) - 4, 0);
            }
            h
        };
        self.out.extend_from_slice(&header(0x0403_4B50, false));
        self.out.extend_from_slice(body);
        self.central.extend_from_slice(&header(0x0201_4B50, true));
        self.count = count;
    }

    /// The finished archive; empty when it can't be written (a zip without Zip64 doesn't hold it,
    /// see [`ZipWriter::finish_checked`]). Every reader refuses an empty one, so a caller still
    /// taking this gives a package that reads as none, never a corrupt one.
    pub fn finish(self) -> Vec<u8> {
        self.finish_checked().unwrap_or_default()
    }

    /// The finished archive, or why one without Zip64 can't hold it (see [`ZipError`]).
    pub fn finish_checked(mut self) -> Result<Vec<u8>, ZipError> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        let start = u32::try_from(self.out.len()).ok();
        let size = u32::try_from(self.central.len()).ok();
        let (Some(start), Some(size)) = (start, size) else {
            return Err(ZipError::TooLarge);
        };
        self.out.append(&mut self.central);
        self.out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        Ok(self.out)
    }
}

/// The CRC-32 zip uses.
pub fn crc32(data: &[u8]) -> u32 {
    const fn table() -> [u32; 256] {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            #[allow(clippy::indexing_slicing)] // const evaluation: i is below 256
            {
                t[i] = c;
            }
            i += 1;
        }
        t
    }
    const TABLE: [u32; 256] = table();
    !data.iter().fold(!0u32, |c, &b| TABLE.get(usize::from((c as u8) ^ b)).copied().unwrap_or(0) ^ (c >> 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_round_trip() {
        let mut w = ZipWriter::new();
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 7) as u8).collect();
        w.add("Document.archive", b"bplist00 not really");
        w.add("A1/0~0.lz4", &big);
        w.add("QuickLook/Thumbnail.png", &[]);
        let bytes = w.finish();
        let r = ZipReader::new(&bytes).unwrap();
        assert_eq!(r.names().collect::<Vec<_>>(), ["Document.archive", "A1/0~0.lz4", "QuickLook/Thumbnail.png"]);
        assert_eq!(r.read("A1/0~0.lz4").as_deref(), Some(big.as_slice()));
        assert_eq!(r.read("QuickLook/Thumbnail.png").as_deref(), Some(&[][..]));
        assert_eq!(r.read("missing"), None);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn a_writer_refuses_what_a_zip_cannot_hold() {
        // one entry past the directory's 16-bit count
        let mut w = ZipWriter::new();
        for i in 0..=u16::MAX {
            w.add(&format!("e{i}"), b"");
        }
        assert_eq!(w.finish_checked().err(), Some(ZipError::TooManyEntries));
        // the most it holds is a whole archive, every entry read back
        let mut w = ZipWriter::new();
        for i in 0..u16::MAX {
            w.add(&format!("e{i}"), b"");
        }
        let bytes = w.finish_checked().unwrap();
        assert_eq!(ZipReader::new(&bytes).unwrap().names().count(), usize::from(u16::MAX));
        // a name past its 16-bit length is refused the same way; sizes and offsets past 32 bits go
        // through the same conversion, too costly to reach by writing four gigabytes here
        let mut w = ZipWriter::new();
        w.add(&"n".repeat(0x1_0000), b"");
        assert_eq!(w.finish_checked().err(), Some(ZipError::TooLarge));
        // the old finish gives an empty archive for one it can't hold, which reads as none
        let mut w = ZipWriter::new();
        w.add(&"n".repeat(0x1_0000), b"");
        assert!(w.finish().is_empty());
    }

    #[test]
    fn a_files_names_are_read_from_its_end() {
        let dir = std::env::temp_dir().join(format!("sumi-zip-names-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut w = ZipWriter::new();
        // a big entry the names are read past
        let big: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        w.add("Document.archive", b"bplist00");
        w.add("layer/0~0.chunk", &big);
        w.add("QuickLook/Thumbnail.png", &[]);
        let zip = dir.join("a.zip");
        std::fs::write(&zip, w.finish()).unwrap();
        let other = dir.join("b.txt");
        std::fs::write(&other, b"PK but no archive").unwrap();
        let names = names_in_file(&zip);
        let none = (names_in_file(&other), names_in_file(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(names.unwrap(), ["Document.archive", "layer/0~0.chunk", "QuickLook/Thumbnail.png"]);
        assert_eq!(none, (None, None));
    }

    #[test]
    fn an_entry_says_what_kind_of_thing_it_is() {
        let mut w = ZipWriter::new();
        w.add("plain.txt", b"words");
        w.add("folder/", b"");
        let mut bytes = w.finish();
        let plain = |bytes: &[u8]| {
            let r = ZipReader::new(bytes).unwrap();
            r.facts().map(|f| f.plain).collect::<Vec<_>>()
        };
        assert_eq!(plain(&bytes), [true, false]);
        // the first central entry made a link, as Unix's zip writes one
        let central = bytes.windows(4).position(|w| w == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        bytes[central + 38..central + 42].copy_from_slice(&(0o120_777u32 << 16).to_le_bytes());
        assert_eq!(plain(&bytes), [false, false]);
    }

    #[test]
    fn names_agree_only_where_headers_and_directory_do() {
        let mut w = ZipWriter::new();
        w.add("aa.txt", b"words");
        let mut bytes = w.finish();
        assert!(ZipReader::new(&bytes).unwrap().names_agree());
        // the local header's name changed, the directory's not
        bytes[30] = b'z';
        assert!(!ZipReader::new(&bytes).unwrap().names_agree());
    }

    #[test]
    fn damaged_archives_read_as_nothing() {
        assert!(ZipReader::new(b"PK nothing here").is_none());
        let mut w = ZipWriter::new();
        w.add("a", &[1, 2, 3, 4, 5, 6, 7, 8].repeat(100));
        let mut bytes = w.finish();
        // a flipped byte in the data fails the check
        if let Some(b) = bytes.get_mut(40) {
            *b ^= 0xFF;
        }
        let r = ZipReader::new(&bytes).unwrap();
        assert_eq!(r.read("a"), None);
    }

    #[test]
    fn names_in_file_rejects_huge_central_dir_header() {
        let dir = std::env::temp_dir().join(format!("sumi-zip-eocd-bomb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bomb.zip");
        // 22-byte EOCD claiming a 1 GiB central directory at offset 0.
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(&0x0605_4B50u32.to_le_bytes());
        eocd[12..16].copy_from_slice(&(1u32 << 30).to_le_bytes());
        std::fs::write(&path, eocd).unwrap();
        assert_eq!(names_in_file(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
