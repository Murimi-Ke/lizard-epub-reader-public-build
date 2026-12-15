//! Kindle MOBI / AZW3 (KF8) → EPUB conversion, done once at import.
//!
//! Lizard's reader is built around EPUB, so Kindle books are converted into a plain EPUB in the
//! app's own storage and then opened like any other book. Everything here parses untrusted
//! files: every read is bounds-checked (no slicing that can panic), work is capped, and errors
//! are returned instead of panicking (release builds abort on panic).
//!
//! Supported: DRM-free MOBI (PalmDoc or HUFF/CDIC compressed), KF8/AZW3, and "joint" files
//! that carry both (the KF8 part is preferred). DRM-protected books are refused.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};

const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024; // decompressed text cap
const MAX_IMAGES: usize = 2000;
const MAX_CHAPTERS: usize = 5000;

pub type ConvResult<T> = Result<T, String>;

/// Bump when conversion output changes, so books added earlier are converted again.
/// 2: adds an NCX contents list.
pub const CONVERTER_VERSION: u32 = 2;

fn bad(msg: &str) -> String {
    format!("This Kindle book couldn't be read ({msg}).")
}

// ---------- byte helpers (all checked) ----------
fn u16be(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}
fn u32be(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// True if `data` looks like a MOBI/AZW3 (PalmDB "BOOKMOBI").
pub fn is_mobi(data: &[u8]) -> bool {
    data.get(60..68) == Some(b"BOOKMOBI")
}

// ---------- PalmDB ----------
struct PalmDb<'a> {
    data: &'a [u8],
    offsets: Vec<usize>,
}

impl<'a> PalmDb<'a> {
    fn parse(data: &'a [u8]) -> ConvResult<Self> {
        if !is_mobi(data) {
            return Err(bad("not a Kindle file"));
        }
        let n = u16be(data, 76).ok_or_else(|| bad("truncated header"))? as usize;
        let mut offsets = Vec::with_capacity(n);
        for i in 0..n {
            let off = u32be(data, 78 + 8 * i).ok_or_else(|| bad("truncated record list"))? as usize;
            if off > data.len() || offsets.last().is_some_and(|&p| off < p) {
                return Err(bad("corrupt record list"));
            }
            offsets.push(off);
        }
        if offsets.is_empty() {
            return Err(bad("no records"));
        }
        Ok(Self { data, offsets })
    }
    fn len(&self) -> usize {
        self.offsets.len()
    }
    fn record(&self, i: usize) -> Option<&'a [u8]> {
        let start = *self.offsets.get(i)?;
        let end = self.offsets.get(i + 1).copied().unwrap_or(self.data.len());
        self.data.get(start..end)
    }
}

// ---------- headers ----------
#[derive(Debug)]
struct Header {
    compression: u16,
    text_records: usize,
    encryption: u16,
    utf8: bool,
    version: u32,
    first_image: usize,
    huff_first: usize,
    huff_count: usize,
    extra_flags: u16,
    fdst: Option<usize>,
    title: String,
    exth: BTreeMap<u32, Vec<Vec<u8>>>,
}

impl Header {
    /// `base` = record index of this header (0, or the KF8 header in a joint file).
    fn parse(rec0: &[u8], base: usize) -> ConvResult<Self> {
        let compression = u16be(rec0, 0).ok_or_else(|| bad("truncated header"))?;
        let text_records = u16be(rec0, 8).ok_or_else(|| bad("truncated header"))? as usize;
        let encryption = u16be(rec0, 12).ok_or_else(|| bad("truncated header"))?;
        if rec0.get(16..20) != Some(b"MOBI") {
            return Err(bad("missing MOBI header"));
        }
        let mobi_len = u32be(rec0, 20).unwrap_or(0) as usize;
        let field = |off: usize| u32be(rec0, off).filter(|_| off + 4 <= 16 + mobi_len);
        let utf8 = field(0x1C) == Some(65001);
        let version = field(0x24).unwrap_or(0);
        let rel = |v: Option<u32>| match v {
            Some(x) if x != 0xFFFF_FFFF => Some(base + x as usize),
            _ => None,
        };
        let first_image = rel(field(0x6C)).unwrap_or(usize::MAX);
        let huff_first = rel(field(0x70)).unwrap_or(0);
        let huff_count = field(0x74).unwrap_or(0) as usize;
        let extra_flags = if mobi_len >= 0xE4 { u16be(rec0, 0xF2).unwrap_or(0) } else { 0 };
        let fdst = if version >= 8 { rel(field(0xC0)) } else { None };

        let name_off = field(0x54).unwrap_or(0) as usize;
        let name_len = field(0x58).unwrap_or(0) as usize;
        let title_bytes = rec0.get(name_off..name_off.saturating_add(name_len)).unwrap_or(&[]);
        let title = decode(title_bytes, utf8).trim().to_string();

        let mut exth = BTreeMap::new();
        let exth_flags = field(0x80).unwrap_or(0);
        let exth_at = 16 + mobi_len;
        if exth_flags & 0x40 != 0 && rec0.get(exth_at..exth_at + 4) == Some(b"EXTH") {
            let count = u32be(rec0, exth_at + 8).unwrap_or(0) as usize;
            let mut p = exth_at + 12;
            for _ in 0..count.min(1024) {
                let (Some(t), Some(l)) = (u32be(rec0, p), u32be(rec0, p + 4)) else { break };
                let l = l as usize;
                if l < 8 {
                    break;
                }
                if let Some(v) = rec0.get(p + 8..p + l) {
                    exth.entry(t).or_insert_with(Vec::new).push(v.to_vec());
                }
                p += l;
            }
        }
        Ok(Self { compression, text_records, encryption, utf8, version, first_image, huff_first, huff_count, extra_flags, fdst, title, exth })
    }

    fn exth_str(&self, t: u32) -> Option<String> {
        let v = self.exth.get(&t)?.first()?;
        let s = decode(v, self.utf8).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
    fn exth_u32(&self, t: u32) -> Option<u32> {
        let v = self.exth.get(&t)?.first()?;
        u32be(v, 0)
    }
}

fn decode(bytes: &[u8], utf8: bool) -> String {
    if utf8 {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        // Windows-1252; the 0x80–0x9F block differs from Latin-1
        const CP1252: [char; 32] = [
            '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
            '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
        ];
        bytes
            .iter()
            .map(|&b| if (0x80..0xA0).contains(&b) { CP1252[(b - 0x80) as usize] } else { b as char })
            .collect()
    }
}

// ---------- text decompression ----------
/// Size of the trailing entries the reader must ignore at the end of a text record.
fn trailing_size(rec: &[u8], flags: u16) -> usize {
    let mut num = 0usize;
    let mut f = flags >> 1;
    while f != 0 {
        if f & 1 != 0 {
            let end = rec.len().saturating_sub(num);
            let start = end.saturating_sub(4);
            let mut v = 0usize;
            for &b in rec.get(start..end).unwrap_or(&[]) {
                if b & 0x80 != 0 {
                    v = 0;
                }
                v = (v << 7) | (b & 0x7F) as usize;
            }
            num = num.saturating_add(v);
        }
        f >>= 1;
    }
    if flags & 1 != 0 {
        if let Some(&b) = rec.len().checked_sub(num + 1).and_then(|i| rec.get(i)) {
            num = num.saturating_add((b & 3) as usize + 1);
        }
    }
    num.min(rec.len())
}

pub fn palmdoc_decompress(src: &[u8], out: &mut Vec<u8>, cap: usize) -> ConvResult<()> {
    let start = out.len();
    let mut i = 0;
    while i < src.len() {
        if out.len() - start > 8192 || out.len() > cap {
            return Err(bad("text record too large"));
        }
        let c = src[i];
        i += 1;
        match c {
            0x00 | 0x09..=0x7F => out.push(c),
            0x01..=0x08 => {
                let n = c as usize;
                let lit = src.get(i..i + n).ok_or_else(|| bad("corrupt compressed text"))?;
                out.extend_from_slice(lit);
                i += n;
            }
            0x80..=0xBF => {
                let c2 = *src.get(i).ok_or_else(|| bad("corrupt compressed text"))?;
                i += 1;
                let pair = (((c as usize) << 8) | c2 as usize) & 0x3FFF;
                let dist = pair >> 3;
                let len = (pair & 7) + 3;
                if dist == 0 || dist > out.len() - start {
                    return Err(bad("corrupt compressed text"));
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
    }
    Ok(())
}

/// HUFF/CDIC decompression (used by many commercial DRM-free books).
struct Huff {
    dict1: Vec<(u8, bool, u32)>, // (code length, terminal, max code)
    mincode: Vec<u32>,
    maxcode: Vec<u32>,
    dict: Vec<(Vec<u8>, bool)>, // (entry, is literal)
}

impl Huff {
    fn load(db: &PalmDb, h: &Header) -> ConvResult<Self> {
        let huff = db.record(h.huff_first).ok_or_else(|| bad("missing HUFF record"))?;
        if huff.get(0..8) != Some(b"HUFF\x00\x00\x00\x18") {
            return Err(bad("bad HUFF record"));
        }
        let off1 = u32be(huff, 8).ok_or_else(|| bad("bad HUFF record"))? as usize;
        let off2 = u32be(huff, 12).ok_or_else(|| bad("bad HUFF record"))? as usize;
        let mut dict1 = Vec::with_capacity(256);
        for i in 0..256 {
            let v = u32be(huff, off1 + 4 * i).ok_or_else(|| bad("bad HUFF record"))?;
            let codelen = (v & 0x1F) as u8;
            let term = v & 0x80 != 0;
            let maxcode = v >> 8;
            if codelen == 0 || (codelen <= 8 && !term) {
                return Err(bad("bad HUFF table"));
            }
            let maxcode = ((maxcode.wrapping_add(1)) << (32 - codelen as u32)).wrapping_sub(1);
            dict1.push((codelen, term, maxcode));
        }
        let (mut mincode, mut maxcode) = (vec![0u32; 33], vec![0u32; 33]);
        for i in 1..=32usize {
            let lo = u32be(huff, off2 + 8 * (i - 1)).ok_or_else(|| bad("bad HUFF record"))?;
            let hi = u32be(huff, off2 + 8 * (i - 1) + 4).ok_or_else(|| bad("bad HUFF record"))?;
            mincode[i] = if i == 32 { lo } else { lo << (32 - i) };
            maxcode[i] = if i == 32 { hi } else { ((hi.wrapping_add(1)) << (32 - i)).wrapping_sub(1) };
        }
        let mut dict = Vec::new();
        for r in 1..h.huff_count {
            let cdic = db.record(h.huff_first + r).ok_or_else(|| bad("missing CDIC record"))?;
            if cdic.get(0..8) != Some(b"CDIC\x00\x00\x00\x10") {
                return Err(bad("bad CDIC record"));
            }
            let total = u32be(cdic, 8).ok_or_else(|| bad("bad CDIC record"))? as usize;
            let bits = u32be(cdic, 12).ok_or_else(|| bad("bad CDIC record"))?.min(31);
            let n = (1usize << bits).min(total.saturating_sub(dict.len()));
            for j in 0..n {
                let off = u16be(cdic, 16 + 2 * j).ok_or_else(|| bad("bad CDIC record"))? as usize;
                let blen = u16be(cdic, 16 + off).ok_or_else(|| bad("bad CDIC record"))?;
                let len = (blen & 0x7FFF) as usize;
                let data = cdic.get(18 + off..18 + off + len).ok_or_else(|| bad("bad CDIC record"))?;
                dict.push((data.to_vec(), blen & 0x8000 != 0));
            }
        }
        Ok(Self { dict1, mincode, maxcode, dict })
    }

    fn unpack(&self, data: &[u8], depth: u32, out: &mut Vec<u8>, cap: usize) -> ConvResult<()> {
        if depth > 32 || out.len() > cap {
            return Err(bad("text too large"));
        }
        let mut bitsleft = data.len() as i64 * 8;
        let mut padded = data.to_vec();
        padded.extend_from_slice(&[0u8; 8]);
        let mut pos = 0usize;
        let mut x = u64::from_be_bytes(padded[0..8].try_into().unwrap_or([0; 8]));
        let mut n: i64 = 32;
        loop {
            if n <= 0 {
                pos += 4;
                let b = padded.get(pos..pos + 8).ok_or_else(|| bad("corrupt text"))?;
                x = u64::from_be_bytes(b.try_into().unwrap_or([0; 8]));
                n += 32;
            }
            let code = ((x >> n) & 0xFFFF_FFFF) as u32;
            let (mut codelen, term, mut maxcode) = self.dict1[(code >> 24) as usize];
            if !term {
                while (codelen as usize) < 33 && code < self.mincode[codelen as usize] {
                    codelen += 1;
                }
                if codelen as usize > 32 {
                    return Err(bad("corrupt text"));
                }
                maxcode = self.maxcode[codelen as usize];
            }
            n -= codelen as i64;
            bitsleft -= codelen as i64;
            if bitsleft < 0 {
                break;
            }
            let r = (maxcode.wrapping_sub(code) >> (32 - codelen as u32)) as usize;
            let (entry, literal) = self.dict.get(r).ok_or_else(|| bad("corrupt text"))?;
            if *literal {
                out.extend_from_slice(entry);
            } else {
                let mut sub = Vec::new();
                self.unpack(entry, depth + 1, &mut sub, cap)?;
                out.extend_from_slice(&sub);
            }
            if out.len() > cap {
                return Err(bad("text too large"));
            }
        }
        Ok(())
    }
}

/// Decompressed text of records [first, first+count).
fn text_bytes(db: &PalmDb, h: &Header, first: usize) -> ConvResult<Vec<u8>> {
    let huff = if h.compression == 17480 { Some(Huff::load(db, h)?) } else { None };
    let mut out = Vec::new();
    for i in first..first + h.text_records {
        let rec = db.record(i).ok_or_else(|| bad("missing text record"))?;
        let body = &rec[..rec.len() - trailing_size(rec, h.extra_flags)];
        match h.compression {
            1 => out.extend_from_slice(body),
            2 => palmdoc_decompress(body, &mut out, MAX_TEXT_BYTES)?,
            17480 => huff.as_ref().unwrap_or_else(|| unreachable!()).unpack(body, 0, &mut out, MAX_TEXT_BYTES)?,
            _ => return Err(bad("unknown compression")),
        }
        if out.len() > MAX_TEXT_BYTES {
            return Err(bad("book too large"));
        }
    }
    Ok(out)
}

// ---------- images ----------
fn image_kind(d: &[u8]) -> Option<(&'static str, &'static str)> {
    if d.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if d.starts_with(b"\x89PNG") {
        Some(("png", "image/png"))
    } else if d.starts_with(b"GIF8") {
        Some(("gif", "image/gif"))
    } else {
        None
    }
}

/// Images by their 1-based resource number (relative to `first_image`).
fn collect_images(db: &PalmDb, first_image: usize) -> BTreeMap<usize, (Vec<u8>, &'static str, &'static str)> {
    let mut images = BTreeMap::new();
    if first_image >= db.len() {
        return images;
    }
    for (n, i) in (first_image..db.len()).enumerate() {
        if images.len() >= MAX_IMAGES {
            break;
        }
        if let Some(rec) = db.record(i) {
            if let Some((ext, mime)) = image_kind(rec) {
                images.insert(n + 1, (rec.to_vec(), ext, mime));
            }
        }
    }
    images
}

// ---------- the converted book ----------
pub struct Book {
    pub title: String,
    pub author: String,
    pub language: String,
    chapters: Vec<String>, // HTML body fragments
    labels: Vec<Option<String>>, // contents names, where the book provides them
    styles: Vec<String>,
    images: BTreeMap<usize, (Vec<u8>, &'static str, &'static str)>,
    cover: Option<usize>,
}

/// Parses a MOBI/AZW3 file. DRM books are refused.
pub fn read_kindle(data: &[u8]) -> ConvResult<Book> {
    let db = PalmDb::parse(data)?;
    let rec0 = db.record(0).ok_or_else(|| bad("missing header"))?;
    let h6 = Header::parse(rec0, 0)?;
    if h6.encryption != 0 {
        return Err("This book is copy-protected (DRM) and can't be opened.".into());
    }
    // Joint MOBI+KF8 file: EXTH 121 points at the KF8 header record
    let kf8_base = if h6.version >= 8 {
        Some(0)
    } else {
        h6.exth_u32(121).map(|b| b as usize).filter(|&b| b > 0 && b < db.len())
    };
    if let Some(base) = kf8_base {
        let rec = db.record(base).ok_or_else(|| bad("missing KF8 header"))?;
        if let Ok(h8) = Header::parse(rec, base) {
            if h8.encryption != 0 {
                return Err("This book is copy-protected (DRM) and can't be opened.".into());
            }
            if let Ok(book) = read_kf8(&db, &h8, base, &h6) {
                return Ok(book);
            }
        }
    }
    read_mobi6(&db, &h6)
}

fn meta(h: &Header) -> (String, String, String) {
    let title = h.exth_str(503).or_else(|| (!h.title.is_empty()).then(|| h.title.clone())).unwrap_or_else(|| "Unknown Title".into());
    let author = h.exth_str(100).unwrap_or_else(|| "Unknown Author".into());
    let language = h.exth_str(524).unwrap_or_else(|| "en".into());
    (title, author, language)
}

static FILEPOS_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)filepos\s*=\s*["']?0*(\d+)["']?"#).unwrap());
static RECINDEX_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)<img([^>]*?)\brecindex\s*=\s*["']?0*(\d+)["']?([^>]*)>"#).unwrap());
static PAGEBREAK_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)<mbp:pagebreak\s*/?>").unwrap());
static MBP_TAG_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)</?mbp:[^>]*>").unwrap());
static BODY_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?is)<body[^>]*>(.*?)(</body>|$)").unwrap());

/// MOBI 6: one HTML stream; chapters split at page breaks; filepos links become anchors.
fn read_mobi6(db: &PalmDb, h: &Header) -> ConvResult<Book> {
    let mut raw = text_bytes(db, h, 1)?;
    // Anchor every filepos target (byte offsets into the raw text), back to front
    let text_lossy = String::from_utf8_lossy(&raw).into_owned();
    let targets: BTreeSet<usize> = FILEPOS_RE
        .captures_iter(&text_lossy)
        .filter_map(|c| c[1].parse().ok())
        .filter(|&p: &usize| p < raw.len())
        .collect();
    for &pos in targets.iter().rev() {
        // don't land inside a tag
        let mut p = pos;
        while p > 0 && raw[..p].iter().rposition(|&b| b == b'<') > raw[..p].iter().rposition(|&b| b == b'>') {
            p -= 1;
        }
        let anchor = format!("<a id=\"fp{pos}\"></a>");
        raw.splice(p..p, anchor.into_bytes());
    }
    let html = decode(&raw, h.utf8);
    let body = BODY_RE.captures(&html).map(|c| c[1].to_string()).unwrap_or(html);

    let mut chapters: Vec<String> = PAGEBREAK_RE
        .split(&body)
        .map(|c| MBP_TAG_RE.replace_all(c, "").into_owned())
        .filter(|c| !strip_tags(c).trim().is_empty() || c.contains("<img"))
        .take(MAX_CHAPTERS)
        .collect();
    if chapters.is_empty() {
        return Err(bad("no readable text"));
    }
    // Which chapter holds each anchor, so links can point across chapters
    let mut home = BTreeMap::new();
    for (i, c) in chapters.iter().enumerate() {
        for cap in regex::Regex::new(r#"id="fp(\d+)""#).unwrap().captures_iter(c) {
            home.insert(cap[1].to_string(), i);
        }
    }
    // Chapter names from the book's own contents links: <a filepos=N>Name</a>
    let mut labels: Vec<Option<String>> = vec![None; chapters.len()];
    let toc_re = regex::Regex::new(r#"(?is)<a\b[^>]*filepos\s*=\s*["']?0*(\d+)["']?[^>]*>(.*?)</a>"#).unwrap();
    for c in &chapters {
        for cap in toc_re.captures_iter(c) {
            let name = strip_tags(&cap[2]).split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(&i) = home.get(&cap[1]) {
                if labels[i].is_none() && !name.is_empty() && name.chars().count() <= 120 {
                    labels[i] = Some(name);
                }
            }
        }
    }
    for c in chapters.iter_mut() {
        let linked = FILEPOS_RE.replace_all(c, |cap: &regex::Captures| match home.get(&cap[1]) {
            Some(i) => format!("href=\"ch{:04}.xhtml#fp{}\"", i + 1, &cap[1]),
            None => String::new(),
        });
        *c = RECINDEX_RE
            .replace_all(&linked, |cap: &regex::Captures| format!("<img{} data-res=\"{}\"{}>", &cap[1], &cap[2], &cap[3]))
            .into_owned();
    }
    let images = collect_images(db, h.first_image);
    let cover = h.exth_u32(201).map(|o| o as usize + 1).filter(|n| images.contains_key(n));
    let (title, author, language) = meta(h);
    Ok(Book { title, author, language, chapters, labels, styles: vec![], images, cover })
}

/// KF8 / AZW3: raw markup is per-file skeletons followed by their fragments; flows hold CSS.
fn read_kf8(db: &PalmDb, h: &Header, base: usize, h6: &Header) -> ConvResult<Book> {
    let raw = text_bytes(db, h, base + 1)?;
    // FDST: flow boundaries (flow 0 = HTML, others = CSS/SVG)
    let mut flows: Vec<(usize, usize)> = vec![(0, raw.len())];
    if let Some(rec) = h.fdst.and_then(|i| db.record(i)) {
        if rec.get(0..4) == Some(b"FDST") {
            let count = u32be(rec, 8).unwrap_or(0) as usize;
            let mut f = Vec::new();
            for i in 0..count.min(4096) {
                if let (Some(s), Some(e)) = (u32be(rec, 12 + 8 * i), u32be(rec, 16 + 8 * i)) {
                    let (s, e) = (s as usize, e as usize);
                    if s <= e && e <= raw.len() {
                        f.push((s, e));
                    }
                }
            }
            if !f.is_empty() {
                flows = f;
            }
        }
    }
    let flow_text = |i: usize| flows.get(i).map(|&(s, e)| decode(&raw[s..e], h.utf8)).unwrap_or_default();
    let markup = flow_text(0);

    // CSS flows referenced as kindle:flow:XXXX?mime=text/css
    let flow_re = regex::Regex::new(r#"kindle:flow:([0-9A-Va-v]{4})\?mime=([a-z/+]+)"#).unwrap();
    let mut styles = Vec::new();
    for cap in flow_re.captures_iter(&markup) {
        if &cap[2] == "text/css" {
            if let Some(n) = base32(&cap[1]) {
                styles.push(flow_text(n));
            }
        }
    }
    styles.sort();
    styles.dedup();

    // Split into files at each document start; each = skeleton + trailing fragments
    let starts: Vec<usize> = regex::Regex::new(r"(?i)<\?xml|<html")
        .unwrap()
        .find_iter(&markup)
        .map(|m| m.start())
        .collect();
    let mut files: Vec<&str> = Vec::new();
    let mut prev = 0usize;
    for &s in starts.iter().skip_while(|&&s| s == 0) {
        files.push(&markup[prev..s]);
        prev = s;
    }
    files.push(&markup[prev..]);

    let embed_re = regex::Regex::new(r#"kindle:embed:([0-9A-Va-v]{4})(\?mime=[a-z/+]+)?"#).unwrap();
    let kpos_re = regex::Regex::new(r#"(?i)href\s*=\s*["']kindle:pos:[^"']*["']"#).unwrap();
    let link_re = regex::Regex::new(r"(?is)<link[^>]*>").unwrap();
    let head_re = regex::Regex::new(r"(?is)<head[^>]*>.*?</head>").unwrap();
    let doc_re = regex::Regex::new(r"(?is)<\?xml[^>]*>|<!doctype[^>]*>|</?html[^>]*>|</?body[^>]*>").unwrap();

    let mut chapters = Vec::new();
    for f in files.into_iter().take(MAX_CHAPTERS) {
        let mut c = head_re.replace_all(f, "").into_owned();
        c = doc_re.replace_all(&c, "").into_owned();
        c = link_re.replace_all(&c, "").into_owned();
        c = kpos_re.replace_all(&c, "").into_owned();
        c = embed_re
            .replace_all(&c, |cap: &regex::Captures| match base32(&cap[1]) {
                Some(n) => format!("res:{n}"),
                None => String::new(),
            })
            .into_owned();
        if !strip_tags(&c).trim().is_empty() || c.contains("<img") || c.contains("<svg") {
            chapters.push(c);
        }
    }
    if chapters.is_empty() {
        return Err(bad("no readable text"));
    }
    let images = collect_images(db, h.first_image);
    let cover = h.exth_u32(201).or_else(|| h6.exth_u32(201)).map(|o| o as usize + 1).filter(|n| images.contains_key(n));
    let (title, author, language) = meta(h);
    let labels = vec![None; chapters.len()];
    Ok(Book { title, author, language, chapters, labels, styles, images, cover })
}

fn base32(s: &str) -> Option<usize> {
    usize::from_str_radix(&s.to_ascii_uppercase(), 32).ok()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len() / 2);
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn first_heading(html: &str) -> Option<String> {
    let re = regex::Regex::new(r"(?is)<h[1-3][^>]*>(.*?)</h[1-3]>").unwrap();
    let t = strip_tags(&re.captures(html)?[1]);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty() && t.chars().count() <= 120).then_some(t)
}

impl Book {
    /// Writes the book as a minimal EPUB 3.
    pub fn to_epub(&self) -> ConvResult<Vec<u8>> {
        let io = |e: std::io::Error| format!("Could not write the converted book: {e}");
        let zerr = |e: zip::result::ZipError| format!("Could not write the converted book: {e}");
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let deflated = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("mimetype", stored).map_err(zerr)?;
        zip.write_all(b"application/epub+zip").map_err(io)?;
        zip.start_file("META-INF/container.xml", deflated).map_err(zerr)?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).map_err(io)?;

        let mut manifest = String::new();
        let mut spine = String::new();
        let mut nav = String::new();
        let mut ncx_points = String::new();
        let css_link = if self.styles.is_empty() { "" } else { r#"<link rel="stylesheet" type="text/css" href="style.css"/>"# };
        if !self.styles.is_empty() {
            zip.start_file("OEBPS/style.css", deflated).map_err(zerr)?;
            zip.write_all(self.styles.join("\n").as_bytes()).map_err(io)?;
            manifest.push_str(r#"<item id="css" href="style.css" media-type="text/css"/>"#);
        }
        for (n, (data, ext, mime)) in &self.images {
            let name = format!("img{n:05}.{ext}");
            zip.start_file(format!("OEBPS/images/{name}"), stored).map_err(zerr)?;
            zip.write_all(data).map_err(io)?;
            let props = if self.cover == Some(*n) { r#" properties="cover-image""# } else { "" };
            manifest.push_str(&format!(r#"<item id="img{n}" href="images/{name}" media-type="{mime}"{props}/>"#));
        }
        let res_re = regex::Regex::new(r#"data-res="(\d+)"|res:(\d+)"#).unwrap();
        for (i, chapter) in self.chapters.iter().enumerate() {
            let file = format!("ch{:04}.xhtml", i + 1);
            let body = res_re.replace_all(chapter, |cap: &regex::Captures| {
                let n: usize = cap.get(1).or(cap.get(2)).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
                let src = self.images.get(&n).map(|(_, ext, _)| format!("images/img{n:05}.{ext}")).unwrap_or_default();
                if cap.get(1).is_some() { format!(r#"src="{src}""#) } else { src }
            });
            let label = self.labels.get(i).cloned().flatten()
                .or_else(|| first_heading(chapter))
                .unwrap_or_else(|| format!("Section {}", i + 1));
            let xhtml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta charset=\"utf-8\"/><title>{}</title>{}</head><body>{}</body></html>",
                xml_escape(&label), css_link, body
            );
            zip.start_file(format!("OEBPS/{file}"), deflated).map_err(zerr)?;
            zip.write_all(xhtml.as_bytes()).map_err(io)?;
            manifest.push_str(&format!(r#"<item id="ch{}" href="{file}" media-type="application/xhtml+xml"/>"#, i + 1));
            spine.push_str(&format!(r#"<itemref idref="ch{}"/>"#, i + 1));
            nav.push_str(&format!(r#"<li><a href="{file}">{}</a></li>"#, xml_escape(&label)));
            ncx_points.push_str(&format!(
                r#"<navPoint id="np{n}" playOrder="{n}"><navLabel><text>{}</text></navLabel><content src="{file}"/></navPoint>"#,
                xml_escape(&label), n = i + 1
            ));
        }
        zip.start_file("OEBPS/nav.xhtml", deflated).map_err(zerr)?;
        zip.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>{nav}</ol></nav></body></html>"#).as_bytes()).map_err(io)?;
        manifest.push_str(r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#);
        // EPUB 2 contents (NCX): what the epub crate reads for the Contents list
        zip.start_file("OEBPS/toc.ncx", deflated).map_err(zerr)?;
        zip.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head><meta name="dtb:uid" content="lizard-converted"/></head><docTitle><text>{}</text></docTitle><navMap>{ncx_points}</navMap></ncx>"#, xml_escape(&self.title)).as_bytes()).map_err(io)?;
        manifest.push_str(r#"<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>"#);
        let cover_meta = self.cover.map(|n| format!(r#"<meta name="cover" content="img{n}"/>"#)).unwrap_or_default();
        let opf = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">lizard-converted</dc:identifier><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:language>{}</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>{cover_meta}</metadata><manifest>{manifest}</manifest><spine toc="ncx">{spine}</spine></package>"#,
            xml_escape(&self.title), xml_escape(&self.author), xml_escape(&self.language)
        );
        zip.start_file("OEBPS/content.opf", deflated).map_err(zerr)?;
        zip.write_all(opf.as_bytes()).map_err(io)?;
        Ok(zip.finish().map_err(zerr)?.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palmdoc_roundtrip_basics() {
        // literal bytes, a 2-byte literal run, a back-reference and a space+char pair
        let src = [b'a', b'b', b'c', 0x02, b'x', b'y', 0x80, 0x2A, 0xE1];
        let mut out = Vec::new();
        palmdoc_decompress(&src, &mut out, 1000).unwrap();
        assert_eq!(&out, b"abcxyabcxy a");
    }

    #[test]
    fn palmdoc_rejects_bad_backref() {
        let mut out = Vec::new();
        assert!(palmdoc_decompress(&[0x80, 0x08], &mut out, 1000).is_err());
        assert!(palmdoc_decompress(&[0x05, b'a'], &mut out, 1000).is_err());
    }

    #[test]
    fn junk_is_not_mobi_and_never_panics() {
        assert!(!is_mobi(b"not a book"));
        assert!(read_kindle(b"").is_err());
        let mut fake = vec![0u8; 200];
        fake[60..68].copy_from_slice(b"BOOKMOBI");
        fake[76..78].copy_from_slice(&[0xFF, 0xFF]); // claims 65535 records
        assert!(read_kindle(&fake).is_err());
        for len in 0..fake.len() {
            let _ = read_kindle(&fake[..len]);
        }
    }

    /// Real books (public domain, Project Gutenberg) if present locally; skipped otherwise.
    #[test]
    #[ignore]
    fn converts_sample_books() {
        let dir = std::path::Path::new(env!("HOME")).join("lizard-apks/fmt");
        for name in ["alice.mobi", "alice-img.mobi", "timemachine.mobi", "sample.azw3"] {
            let Ok(data) = std::fs::read(dir.join(name)) else { continue };
            let book = read_kindle(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
            let epub = book.to_epub().unwrap();
            let out = std::env::temp_dir().join(format!("{name}.epub"));
            std::fs::write(&out, &epub).unwrap();
            let doc = epub::doc::EpubDoc::new(&out).unwrap();
            println!("{name}: {:?} by {:?}, {} chapters, {} images, cover {:?}", book.title, book.author, doc.spine.len(), book.images.len(), book.cover);
            assert!(doc.spine.len() > 1);
            assert_eq!(doc.toc.len(), doc.spine.len(), "{name}: contents list matches chapters");
        }
    }
}

