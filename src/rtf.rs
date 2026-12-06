//! Compressed RTF ([MS-OXRTFCP]) and Outlook's encapsulated-HTML body.
//!
//! Decompressed output is capped at [`MAX_RTF_BYTES`], the same 100 MB ceiling as
//! an `.eml`. A compressed stream whose CRC does not match, whose claimed size
//! exceeds that cap, or whose compression type is unknown is dropped. Pictures,
//! OLE objects, and `\bin` blobs inside the RTF are skipped rather than decoded.
//! Encapsulated HTML (`\fromhtml`) is recovered; any other RTF is reduced to text.
//! A code page the Encoding Standard does not cover, or that it maps to the
//! replacement encoding, is read as windows-1252.

use std::sync::LazyLock;

use encoding_rs::Encoding;
use regex::Regex;

use crate::convert::MAX_EML_BYTES;

/// Uncompressed RTF is refused above this. Kept equal to [`MAX_EML_BYTES`].
pub(crate) const MAX_RTF_BYTES: usize = MAX_EML_BYTES as usize;

const LZFU: u32 = 0x7546_5A4C;
const MELA: u32 = 0x414C_454D;
const DICT_LEN: usize = 4096;

/// The dictionary preamble from MS-OXRTFCP. `<SP>` is a space and `<CR><LF>` is `\r\n`.
const DICT_INIT: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

const CRC_TABLE: [u32; 256] = crc_table();

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if c & 1 != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

/// CRC-32 from MS-OXRTFCP: reflected polynomial, initial value 0, no final xor.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc = CRC_TABLE[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
}

#[derive(Debug)]
pub(crate) enum RtfBody {
    Html(String),
    Text(String),
}

/// Decompress `compressed` and recover a body. `codepage` is the message code
/// page, used when the RTF does not name one with `\ansicpg`.
pub(crate) fn rtf_body(compressed: &[u8], codepage: u16) -> Option<RtfBody> {
    let raw = decompress_rtf(compressed)?;
    let cp = ansicpg(&raw).unwrap_or(codepage);
    let enc = encoding_for(cp);
    if fromhtml(&raw) {
        let html = scan(&raw, true, enc);
        if html.contains('<') {
            return Some(RtfBody::Html(html));
        }
    }
    let text = scan(&raw, false, enc);
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        Some(RtfBody::Text(text.to_string()))
    }
}

/// Decode an HTML body (PidTagHtml) with `codepage`, honoring a BOM or a
/// `<meta charset>` when one is present in the first 8 KB.
pub(crate) fn decode_html(bytes: &[u8], codepage: u16) -> String {
    let bytes = trim_trailing_nuls(bytes);
    if let Some(text) = decode_bom(bytes) {
        return text;
    }
    let enc = encoding_for(codepage);
    if let Some(meta) = meta_charset(bytes)
        && meta.name() != enc.name()
    {
        return meta.decode(bytes).0.into_owned();
    }
    enc.decode(bytes).0.into_owned()
}

pub(crate) fn encoding_for(cp: u16) -> &'static Encoding {
    if cp == 0 {
        return encoding_rs::WINDOWS_1252;
    }
    codepage::to_encoding_no_replacement(cp).unwrap_or(encoding_rs::WINDOWS_1252)
}

fn decompress_rtf(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 16 {
        return None;
    }
    let comp_size = u32::from_le_bytes(data[0..4].try_into().ok()?);
    let raw_size = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    let comp_type = u32::from_le_bytes(data[8..12].try_into().ok()?);
    let crc = u32::from_le_bytes(data[12..16].try_into().ok()?);
    if raw_size == 0 || raw_size > MAX_RTF_BYTES {
        return None;
    }
    match comp_type {
        MELA => {
            let end = 16usize.saturating_add(raw_size).min(data.len());
            let out = data.get(16..end)?;
            if out.is_empty() {
                None
            } else {
                Some(out.to_vec())
            }
        }
        LZFU => decompress_lzfu(data, comp_size, crc, raw_size),
        _ => None,
    }
}

fn decompress_lzfu(data: &[u8], comp_size: u32, crc: u32, limit: usize) -> Option<Vec<u8>> {
    let payload = compressed_payload(data, comp_size, crc)?;
    let mut dict = [0u8; DICT_LEN];
    let init = DICT_INIT.len().min(DICT_LEN);
    dict[..init].copy_from_slice(&DICT_INIT[..init]);
    let mut write_pos = init % DICT_LEN;
    let mut out = Vec::new();
    let mut i = 0;
    while i < payload.len() && out.len() < limit {
        let control = payload[i];
        i += 1;
        for bit in 0..8 {
            if i >= payload.len() || out.len() >= limit {
                break;
            }
            if control & (1 << bit) == 0 {
                let b = payload[i];
                i += 1;
                out.push(b);
                dict[write_pos] = b;
                write_pos = (write_pos + 1) % DICT_LEN;
            } else {
                if i + 1 >= payload.len() {
                    break;
                }
                let rel = u16::from_be_bytes([payload[i], payload[i + 1]]);
                i += 2;
                let offset = (rel >> 4) as usize;
                let length = (rel & 0x0F) as usize + 2;
                if offset == write_pos {
                    return if out.is_empty() { None } else { Some(out) };
                }
                let mut read = offset % DICT_LEN;
                for _ in 0..length {
                    if out.len() >= limit {
                        return Some(out);
                    }
                    let b = dict[read];
                    read = (read + 1) % DICT_LEN;
                    out.push(b);
                    dict[write_pos] = b;
                    write_pos = (write_pos + 1) % DICT_LEN;
                }
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// CRC covers the compressed bytes. Accept the slice named by COMPSIZE, or the
/// bytes after the header when a writer counted COMPSIZE differently, but only
/// when the CRC matches that slice.
fn compressed_payload(data: &[u8], comp_size: u32, crc: u32) -> Option<&[u8]> {
    let rest = data.get(16..)?;
    if comp_size >= 12 {
        let end = (comp_size as usize - 12).min(rest.len());
        let declared = rest.get(..end)?;
        if !declared.is_empty() && crc32(declared) == crc {
            return Some(declared);
        }
    }
    if !rest.is_empty() && crc32(rest) == crc {
        Some(rest)
    } else {
        None
    }
}

fn fromhtml(data: &[u8]) -> bool {
    const NEEDLE: &[u8] = b"\\fromhtml";
    data.windows(NEEDLE.len())
        .any(|w| w.eq_ignore_ascii_case(NEEDLE))
}

fn ansicpg(data: &[u8]) -> Option<u16> {
    const NEEDLE: &[u8] = b"\\ansicpg";
    let mut start = 0;
    while let Some(rel) = data[start..]
        .windows(NEEDLE.len())
        .position(|w| w.eq_ignore_ascii_case(NEEDLE))
    {
        let mut j = start + rel + NEEDLE.len();
        if j < data.len() && data[j].is_ascii_digit() {
            let mut n: u32 = 0;
            while j < data.len() && data[j].is_ascii_digit() {
                n = n
                    .saturating_mul(10)
                    .saturating_add(u32::from(data[j] - b'0'));
                j += 1;
            }
            if (1..=u32::from(u16::MAX)).contains(&n) {
                return Some(n as u16);
            }
        }
        start = (start + rel + NEEDLE.len()).min(data.len());
        if start >= data.len() {
            break;
        }
    }
    None
}

fn trim_trailing_nuls(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    &bytes[..end]
}

fn decode_bom(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(encoding_rs::UTF_8.decode(rest).0.into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(encoding_rs::UTF_16LE.decode(rest).0.into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(encoding_rs::UTF_16BE.decode(rest).0.into_owned());
    }
    None
}

static CHARSET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)charset\s*=\s*["']?\s*([a-z0-9._:-]+)"#).unwrap());

fn meta_charset(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = &bytes[..bytes.len().min(8192)];
    let head = String::from_utf8_lossy(head);
    let label = CHARSET_RE.captures(&head)?.get(1)?.as_str();
    Encoding::for_label(label.as_bytes())
}

struct Word<'a> {
    word: &'a [u8],
    param: Option<i32>,
    next: usize,
}

fn read_word(data: &[u8], i: usize) -> Word<'_> {
    let start = i;
    let mut j = i;
    while j < data.len() && data[j].is_ascii_alphabetic() {
        j += 1;
    }
    let word = &data[start..j];
    let neg = j < data.len() && data[j] == b'-';
    if neg {
        j += 1;
    }
    let num_start = j;
    while j < data.len() && data[j].is_ascii_digit() {
        j += 1;
    }
    let param = if j > num_start {
        let mut n: i32 = 0;
        for &d in &data[num_start..j] {
            n = n.saturating_mul(10).saturating_add(i32::from(d - b'0'));
        }
        Some(if neg { n.saturating_neg() } else { n })
    } else {
        None
    };
    if j < data.len() && data[j] == b' ' {
        j += 1;
    }
    Word {
        word,
        param,
        next: j,
    }
}

fn word_is(word: &[u8], lit: &str) -> bool {
    word.eq_ignore_ascii_case(lit.as_bytes())
}

fn skip_ws(data: &[u8], mut j: usize) -> usize {
    while j < data.len() && matches!(data[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    j
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupKind {
    Normal,
    Skip,
    HtmlTag,
}

fn is_destination(word: &[u8]) -> bool {
    const NAMES: &[&str] = &[
        "fonttbl",
        "colortbl",
        "stylesheet",
        "info",
        "pict",
        "object",
        "footer",
        "footerf",
        "footerl",
        "footerr",
        "header",
        "headerf",
        "headerl",
        "headerr",
        "footnote",
        "fldinst",
        "datafield",
        "field",
        "listtable",
        "listoverridetable",
        "revtbl",
        "rsidtbl",
        "generator",
        "xmlnstbl",
        "filetbl",
        "latentstyles",
        "datastore",
        "themedata",
        "colorschememapping",
        "mmathpr",
        "nonshppict",
        "shp",
        "shpinst",
        "pn",
        "pntext",
        "listtext",
        "bkmkstart",
        "bkmkend",
        "annotation",
        "atnid",
        "factoidname",
        "style",
        "xmlopen",
        "xmlclose",
        "background",
    ];
    NAMES.iter().any(|n| word_is(word, n))
}

fn group_kind(data: &[u8], i: usize) -> GroupKind {
    let mut j = skip_ws(data, i + 1);
    if j >= data.len() || data[j] != b'\\' {
        return GroupKind::Normal;
    }
    j += 1;
    if j >= data.len() {
        return GroupKind::Normal;
    }
    if data[j] == b'*' {
        j = skip_ws(data, j + 1);
        if j < data.len() && data[j] == b'\\' {
            j += 1;
        }
        if j >= data.len() || !data[j].is_ascii_alphabetic() {
            return GroupKind::Skip;
        }
        let w = read_word(data, j);
        return if word_is(w.word, "htmltag") {
            GroupKind::HtmlTag
        } else {
            GroupKind::Skip
        };
    }
    if !data[j].is_ascii_alphabetic() {
        return GroupKind::Normal;
    }
    let w = read_word(data, j);
    if is_destination(w.word) {
        GroupKind::Skip
    } else {
        GroupKind::Normal
    }
}

fn brace_starts_group(data: &[u8], i: usize) -> bool {
    let j = skip_ws(data, i + 1);
    j < data.len() && data[j] == b'\\'
}

struct Out {
    html: bool,
    enc: &'static Encoding,
    raw: Vec<u8>,
    text: String,
    pending: Vec<u8>,
    had_unicode: bool,
    htmlrtf_skip: bool,
    /// `true` when this group and its children must not be emitted.
    suppress: Vec<bool>,
    /// Stack length at which the current `{\*\htmltag}` group was opened.
    htmltag_at: Option<usize>,
    /// How many fallback characters follow a `\u` (RTF `\uc`).
    uc: usize,
    /// `{` `}` inside an htmltag that are HTML text, not RTF groups.
    literal_braces: u32,
}

impl Out {
    /// A group inherits its parent's state when it is pushed, so the innermost
    /// entry answers for the whole stack. Scanning the stack here made every
    /// character cost as much as the nesting depth.
    fn suppressed(&self) -> bool {
        self.suppress.last().copied().unwrap_or(false)
    }

    fn in_htmltag(&self) -> bool {
        self.htmltag_at.is_some_and(|n| self.suppress.len() > n)
    }

    fn should_emit(&self) -> bool {
        if self.suppressed() {
            return false;
        }
        if self.in_htmltag() {
            return true;
        }
        !self.htmlrtf_skip
    }

    fn emit_byte(&mut self, b: u8) {
        if !self.should_emit() {
            return;
        }
        self.pending.push(b);
        if self.html && !self.had_unicode {
            self.raw.push(b);
        }
    }

    fn flush_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let (s, _, _) = self.enc.decode(&self.pending);
        self.text.push_str(&s);
        self.pending.clear();
    }

    fn emit_char(&mut self, c: char) {
        if !self.should_emit() {
            return;
        }
        self.flush_pending();
        self.had_unicode = true;
        self.text.push(c);
    }

    fn emit_ascii(&mut self, c: char) {
        if !self.should_emit() {
            return;
        }
        self.flush_pending();
        self.text.push(c);
        if self.html
            && !self.had_unicode
            && let Ok(b) = u8::try_from(u32::from(c))
        {
            self.raw.push(b);
        }
    }

    fn finish(mut self) -> String {
        self.flush_pending();
        if self.html
            && !self.had_unicode
            && let Some(meta) = meta_charset(&self.raw)
            && meta.name() != self.enc.name()
        {
            return meta.decode(&self.raw).0.into_owned();
        }
        self.text
    }
}

fn scan(data: &[u8], html: bool, enc: &'static Encoding) -> String {
    let mut out = Out {
        html,
        enc,
        raw: Vec::new(),
        text: String::new(),
        pending: Vec::new(),
        had_unicode: false,
        htmlrtf_skip: false,
        suppress: Vec::new(),
        htmltag_at: None,
        uc: 1,
        literal_braces: 0,
    };
    let mut i = 0;
    while i < data.len() {
        if out.text.len().saturating_add(out.pending.len()) > MAX_RTF_BYTES {
            break;
        }
        match data[i] {
            b'{' => {
                if out.in_htmltag() && !brace_starts_group(data, i) {
                    out.literal_braces = out.literal_braces.saturating_add(1);
                    out.emit_byte(b'{');
                    i += 1;
                    continue;
                }
                if out.suppress.len() >= 4096 {
                    break;
                }
                let parent = out.suppressed();
                let kind = if parent {
                    GroupKind::Skip
                } else {
                    group_kind(data, i)
                };
                if kind == GroupKind::HtmlTag && html && !parent {
                    out.htmltag_at = Some(out.suppress.len());
                    out.suppress.push(false);
                } else {
                    out.suppress.push(parent || kind != GroupKind::Normal);
                }
                i += 1;
            }
            b'}' => {
                if out.in_htmltag() && out.literal_braces > 0 {
                    out.literal_braces -= 1;
                    out.emit_byte(b'}');
                    i += 1;
                    continue;
                }
                out.suppress.pop();
                if out.htmltag_at.is_some_and(|n| out.suppress.len() == n) {
                    out.htmltag_at = None;
                    out.literal_braces = 0;
                }
                i += 1;
            }
            b'\\' => i = control(data, i, &mut out),
            b'\r' | b'\n' => i += 1,
            b => {
                out.emit_byte(b);
                i += 1;
            }
        }
    }
    out.finish()
}

fn control(data: &[u8], i: usize, out: &mut Out) -> usize {
    if i + 1 >= data.len() {
        return data.len();
    }
    let sym = data[i + 1];
    if sym.is_ascii_alphabetic() {
        return control_word(data, i + 1, out);
    }
    match sym {
        b'\\' => {
            out.emit_byte(b'\\');
            i + 2
        }
        b'{' => {
            out.emit_byte(b'{');
            i + 2
        }
        b'}' => {
            out.emit_byte(b'}');
            i + 2
        }
        b'~' => {
            out.emit_char('\u{00A0}');
            i + 2
        }
        b'_' | b'-' => {
            out.emit_byte(b'-');
            i + 2
        }
        b'\'' => {
            if i + 3 < data.len()
                && let (Some(h), Some(l)) = (hex_val(data[i + 2]), hex_val(data[i + 3]))
            {
                out.emit_byte((h << 4) | l);
                return i + 4;
            }
            i + 2
        }
        _ => i + 2,
    }
}

fn control_word(data: &[u8], letter: usize, out: &mut Out) -> usize {
    let w = read_word(data, letter);
    if word_is(w.word, "uc") {
        out.uc = w.param.unwrap_or(1).max(0) as usize;
        return w.next;
    }
    if word_is(w.word, "u") {
        if let Some(n) = w.param {
            let cp = if n < 0 { n.saturating_add(65536) } else { n };
            if let Ok(cp) = u32::try_from(cp)
                && let Some(c) = char::from_u32(cp)
            {
                out.emit_char(c);
            }
        }
        return skip_fallback(data, w.next, out.uc);
    }
    if word_is(w.word, "bin") {
        let n = w.param.unwrap_or(0).max(0) as usize;
        return w.next.saturating_add(n).min(data.len());
    }
    if out.html && word_is(w.word, "htmlrtf") && !out.suppressed() {
        out.htmlrtf_skip = w.param.map(|n| n != 0).unwrap_or(true);
        return w.next;
    }
    if !out.html && (word_is(w.word, "par") || word_is(w.word, "line")) {
        out.emit_ascii('\n');
        return w.next;
    }
    if !out.html && word_is(w.word, "tab") {
        out.emit_ascii('\t');
        return w.next;
    }
    w.next
}

fn skip_fallback(data: &[u8], mut i: usize, n: usize) -> usize {
    let mut left = n;
    while left > 0 && i < data.len() {
        match data[i] {
            b'\r' | b'\n' => i += 1,
            b'{' | b'}' => break,
            b'\\' => {
                i += 1;
                if i >= data.len() {
                    break;
                }
                if data[i].is_ascii_alphabetic() {
                    i = read_word(data, i).next;
                } else if data[i] == b'\'' {
                    i += 1;
                    if i < data.len() && hex_val(data[i]).is_some() {
                        i += 1;
                    }
                    if i < data.len() && hex_val(data[i]).is_some() {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
                left -= 1;
            }
            _ => {
                i += 1;
                left -= 1;
            }
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MS-OXRTFCP example 1.
    const COMPRESSED_SIMPLE: &[u8] = &[
        0x2d, 0x00, 0x00, 0x00, 0x2b, 0x00, 0x00, 0x00, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7,
        0xa7, 0x03, 0x00, 0x0a, 0x00, 0x72, 0x63, 0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a,
        0xf3, 0x20, 0x68, 0x65, 0x6c, 0x09, 0x00, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64, 0x7d,
        0x0a, 0x80, 0x0f, 0xa0,
    ];

    /// MS-OXRTFCP example 2 (a match that crosses the dictionary write position).
    const COMPRESSED_WRAP: &[u8] = &[
        0x1a, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x00, 0x4c, 0x5a, 0x46, 0x75, 0xe2, 0xd4, 0x4b,
        0x51, 0x41, 0x00, 0x04, 0x20, 0x57, 0x58, 0x59, 0x5a, 0x0d, 0x6e, 0x7d, 0x01, 0x0e, 0xb0,
    ];

    #[test]
    fn dictionary_preamble_is_207_bytes() {
        assert_eq!(DICT_INIT.len(), 207);
        assert_eq!(MAX_RTF_BYTES as u64, MAX_EML_BYTES);
    }

    #[test]
    fn decompresses_spec_examples() {
        let simple = decompress_rtf(COMPRESSED_SIMPLE).unwrap();
        assert_eq!(
            String::from_utf8(simple).unwrap(),
            "{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n"
        );
        let wrapped = decompress_rtf(COMPRESSED_WRAP).unwrap();
        assert_eq!(
            String::from_utf8(wrapped).unwrap(),
            "{\\rtf1 WXYZWXYZWXYZWXYZWXYZ}"
        );
    }

    #[test]
    fn bad_crc_and_huge_claim_are_dropped() {
        let mut flipped = COMPRESSED_SIMPLE.to_vec();
        flipped[20] ^= 0xff;
        assert!(decompress_rtf(&flipped).is_none());

        let mut huge = vec![0u8; 32];
        huge[0..4].copy_from_slice(&28u32.to_le_bytes());
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        huge[8..12].copy_from_slice(&LZFU.to_le_bytes());
        assert!(decompress_rtf(&huge).is_none());
        assert!(decompress_rtf(&[]).is_none());
        assert!(decompress_rtf(&[0u8; 8]).is_none());
    }

    fn uncompressed(rtf: &str) -> Vec<u8> {
        let raw = rtf.as_bytes();
        let raw_size = raw.len() as u32;
        let mut v = Vec::new();
        v.extend_from_slice(&(raw_size + 12).to_le_bytes());
        v.extend_from_slice(&raw_size.to_le_bytes());
        v.extend_from_slice(&MELA.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(raw);
        v
    }

    #[test]
    fn encapsulated_html_skips_rtf_only_runs() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252\\fromhtml1{\\fonttbl{\\f0\\fswiss Arial;}}\
                   {\\*\\htmltag64 <p>}\\htmlrtf BOLD\\htmlrtf0 Hello\
                   {\\*\\htmltag72 </p>}}";
        match rtf_body(&uncompressed(rtf), 1252) {
            Some(RtfBody::Html(html)) => {
                assert!(html.contains("<p>"), "{html}");
                assert!(html.contains("Hello"), "{html}");
                assert!(html.contains("</p>"), "{html}");
                assert!(!html.contains("Arial"), "{html}");
                assert!(!html.contains("BOLD"), "{html}");
                assert!(!html.contains("fonttbl"), "{html}");
            }
            other => panic!("expected html, got {other:?}"),
        }
    }

    #[test]
    fn encapsulated_html_keeps_literal_braces_and_meta_charset() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252\\fromhtml1{\\*\\htmltag0 \
                   <meta charset=\"utf-8\"><style>p{color:red}</style>caf\\'c3\\'a9}}";
        match rtf_body(&uncompressed(rtf), 1252) {
            Some(RtfBody::Html(html)) => {
                assert!(html.contains("p{color:red}"), "{html}");
                assert!(html.contains("café"), "{html}");
            }
            other => panic!("expected html, got {other:?}"),
        }
    }

    #[test]
    fn plain_rtf_becomes_text() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252{\\fonttbl{\\f0 Arial;}}\\pard Hello \\b world\\b0.\\par Second}";
        match rtf_body(&uncompressed(rtf), 1252) {
            Some(RtfBody::Text(text)) => {
                assert!(text.contains("Hello world."), "{text}");
                assert!(text.contains("Second"), "{text}");
                assert!(!text.contains("Arial"), "{text}");
                assert!(!text.contains("fonttbl"), "{text}");
            }
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn codepage_and_unicode_escapes() {
        let rtf = "{\\rtf1\\ansi\\ansicpg1252\\pard caf\\'e9 \\u8364?}";
        match rtf_body(&uncompressed(rtf), 1252) {
            Some(RtfBody::Text(text)) => assert!(text.contains("café €"), "{text}"),
            other => panic!("expected text, got {other:?}"),
        }
    }

    /// 4,000 nested groups around 2 MB of text took 20 seconds when every
    /// character walked the group stack. This finishes at once.
    #[test]
    fn deep_nesting_is_not_slow_and_skipped_groups_stay_skipped() {
        let mut data = b"{\\rtf1 ".to_vec();
        for _ in 0..4000 {
            data.extend_from_slice(b"{\\b ");
        }
        data.extend(std::iter::repeat_n(b'a', 2_000_000));
        let text = scan(&data, false, encoding_rs::WINDOWS_1252);
        assert_eq!(text.len(), 2_000_000);

        // A skipped destination hides its children, and text after it shows again.
        let rtf = b"{\\rtf1 shown {\\fonttbl{\\f0 Arial;}{\\b hidden}} again}";
        let text = scan(rtf, false, encoding_rs::WINDOWS_1252);
        assert!(text.contains("shown"), "{text}");
        assert!(text.contains("again"), "{text}");
        assert!(
            !text.contains("hidden") && !text.contains("Arial"),
            "{text}"
        );
    }
}
