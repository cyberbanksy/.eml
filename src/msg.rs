//! Outlook `.msg` ([MS-OXMSG] in a [MS-CFB] compound file).
//!
//! Properties are mapped onto [`ParsedEmail`] rather than rewritten as MIME.
//! A message saved from Outlook often has no RFC 5322 headers; the renderer
//! only needs the parsed fields. Transport headers, when present, fill anything
//! the MAPI properties left blank and supply the Date (they keep the original
//! zone; MAPI times are UTC).
//!
//! Malformed files do not panic: `cfb` rejects a cyclic directory, streams
//! larger than the 100 MB input cap are skipped, and a file that is not a
//! compound file becomes a short note instead of a failed parse. Embedded
//! messages are listed, not opened. RTF limits are in [`crate::rtf`].

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use cfb::CompoundFile;

use crate::error::Result;
use crate::parser::{ParsedEmail, format_addr, parse_eml_bytes};
use crate::rtf::{self, MAX_RTF_BYTES, RtfBody};

const OLE_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const MAX_NODES: usize = 10_000;
const MAX_READS: usize = 10_000;
const MAX_PROPS: usize = 10_000;
const MAX_PROP_STREAM: usize = 32 + MAX_PROPS * 16;
const MAX_RECIPIENTS: usize = 10_000;
const MAX_ATTACHMENTS: usize = 10_000;

const PT_I2: u16 = 0x0002;
const PT_LONG: u16 = 0x0003;
const PT_BOOLEAN: u16 = 0x000B;
const PT_STRING8: u16 = 0x001E;
const PT_UNICODE: u16 = 0x001F;
const PT_SYSTIME: u16 = 0x0040;
const PT_BINARY: u16 = 0x0102;

const PID_SUBJECT: u16 = 0x0037;
const PID_NORMALIZED_SUBJECT: u16 = 0x0E1D;
const PID_SUBMIT_TIME: u16 = 0x0039;
const PID_SENT_NAME: u16 = 0x0042;
const PID_REPLY_NAMES: u16 = 0x004F;
const PID_SENT_ADDR_TYPE: u16 = 0x0064;
const PID_SENT_EMAIL: u16 = 0x0065;
const PID_TRANSPORT_HEADERS: u16 = 0x007D;
const PID_SENDER_NAME: u16 = 0x0C1A;
const PID_SENDER_ADDR_TYPE: u16 = 0x0C1E;
const PID_SENDER_EMAIL: u16 = 0x0C1F;
const PID_BODY: u16 = 0x1000;
const PID_RTF: u16 = 0x1009;
const PID_HTML: u16 = 0x1013;
const PID_MESSAGE_ID: u16 = 0x1035;
const PID_DISPLAY_BCC: u16 = 0x0E02;
const PID_DISPLAY_CC: u16 = 0x0E03;
const PID_DISPLAY_TO: u16 = 0x0E04;
const PID_DELIVERY_TIME: u16 = 0x0E06;
const PID_DISPLAY_NAME: u16 = 0x3001;
const PID_ADDR_TYPE: u16 = 0x3002;
const PID_EMAIL: u16 = 0x3003;
const PID_RECIPIENT_TYPE: u16 = 0x0C15;
const PID_ATTACH_METHOD: u16 = 0x3705;
const PID_ATTACH_LONG_NAME: u16 = 0x3707;
const PID_ATTACH_FILENAME: u16 = 0x3704;
const PID_ATTACH_MIME: u16 = 0x370E;
const PID_ATTACH_DATA: u16 = 0x3701;
const PID_ATTACH_CID: u16 = 0x3712;
const PID_SMTP: u16 = 0x39FE;
const PID_RECIPIENT_NAME: u16 = 0x5FF6;
const PID_SENDER_SMTP: u16 = 0x5D01;
const PID_SENT_SMTP: u16 = 0x5D02;
const PID_MESSAGE_CODEPAGE: u16 = 0x3FFD;
const PID_INTERNET_CODEPAGE: u16 = 0x3FDE;

const ATTACH_EMBEDDED: i32 = 5;

struct Budget {
    left: usize,
    reads: usize,
}

struct Node {
    name: String,
    path: PathBuf,
    stream: bool,
    len: u64,
}

struct Prop {
    typ: u16,
    data: Vec<u8>,
}

/// Read a `.msg` file. The input cap is applied by [`crate::convert`]; this
/// reads the whole file, like [`parse_eml`](crate::parser::parse_eml).
pub fn parse_msg(path: &Path) -> Result<ParsedEmail> {
    Ok(parse_msg_bytes(&std::fs::read(path)?))
}

/// Parse a `.msg` file from memory. Never panics. A file that is not a
/// compound file, or is larger than the 100 MB cap, yields a message whose
/// plain body says so.
#[allow(clippy::field_reassign_with_default)] // filled as each MAPI property is found
pub fn parse_msg_bytes(raw: &[u8]) -> ParsedEmail {
    if raw.len() > MAX_RTF_BYTES {
        return ParsedEmail {
            text_body: "This .msg file is larger than the 100 MB limit.".into(),
            ..Default::default()
        };
    }
    let cursor = std::io::Cursor::new(raw);
    let Ok(mut cf) = CompoundFile::open(cursor) else {
        return ParsedEmail {
            text_body: "This file could not be read as an Outlook .msg message.".into(),
            ..Default::default()
        };
    };
    let mut budget = Budget {
        left: MAX_RTF_BYTES,
        reads: 0,
    };
    let root = Path::new("/");
    let nodes = child_nodes(&cf, root);
    let props = load_props(&mut cf, &nodes, true, &mut budget);
    let cp_text = pick_cp(
        long_prop(&props, PID_MESSAGE_CODEPAGE),
        long_prop(&props, PID_INTERNET_CODEPAGE),
    );
    let cp_html = pick_cp(
        long_prop(&props, PID_INTERNET_CODEPAGE),
        long_prop(&props, PID_MESSAGE_CODEPAGE),
    );

    let mut email = ParsedEmail::default();
    email.subject = normalize_subject(&string_prop(&props, PID_SUBJECT, cp_text));
    if email.subject.is_empty() {
        email.subject = normalize_subject(&string_prop(&props, PID_NORMALIZED_SUBJECT, cp_text));
    }
    email.from = party(
        &props,
        PID_SENT_NAME,
        PID_SENT_SMTP,
        PID_SENT_EMAIL,
        PID_SENT_ADDR_TYPE,
        cp_text,
    );
    if email.from.is_empty() {
        email.from = party(
            &props,
            PID_SENDER_NAME,
            PID_SENDER_SMTP,
            PID_SENDER_EMAIL,
            PID_SENDER_ADDR_TYPE,
            cp_text,
        );
    }
    email.message_id = angle_id(&string_prop(&props, PID_MESSAGE_ID, cp_text));
    email.reply_to = string_prop(&props, PID_REPLY_NAMES, cp_text);
    if let Some(ft) =
        time_prop(&props, PID_SUBMIT_TIME).or_else(|| time_prop(&props, PID_DELIVERY_TIME))
        && let Some((parts, text)) = format_date(ft)
    {
        email.date_parts = Some(parts);
        email.date = text;
    }

    fill_recipients(&mut cf, &nodes, cp_text, &mut budget, &mut email);
    fill_body(&props, cp_text, cp_html, &mut email);
    fill_attachments(&mut cf, &nodes, cp_text, raw.len(), &mut budget, &mut email);

    let headers = string_prop(&props, PID_TRANSPORT_HEADERS, cp_text);
    apply_transport(&headers, &mut email);
    // Display strings are the last resort: recipients and transport headers
    // carry addresses, these are the preformatted names Outlook shows.
    apply_display_fallback(&mut email, &props, cp_text);
    email
}

fn apply_display_fallback(email: &mut ParsedEmail, props: &HashMap<u16, Prop>, cp: u16) {
    if email.to.is_empty() {
        email.to = string_prop(props, PID_DISPLAY_TO, cp);
    }
    if email.cc.is_empty() {
        email.cc = string_prop(props, PID_DISPLAY_CC, cp);
    }
    if email.bcc.is_empty() {
        email.bcc = string_prop(props, PID_DISPLAY_BCC, cp);
    }
}

fn fill_recipients<F: Read + Seek>(
    cf: &mut CompoundFile<F>,
    nodes: &[Node],
    cp: u16,
    budget: &mut Budget,
    email: &mut ParsedEmail,
) {
    let mut recips = storages_named(nodes, "__recip_version1.0_#");
    recips.truncate(MAX_RECIPIENTS);
    for node in recips {
        let children = child_nodes(cf, &node.path);
        let props = load_props(cf, &children, false, budget);
        let kind = long_prop(&props, PID_RECIPIENT_TYPE).unwrap_or(1);
        if kind == 0 {
            continue;
        }
        let name = first_nonempty(&[
            string_prop(&props, PID_DISPLAY_NAME, cp),
            string_prop(&props, PID_RECIPIENT_NAME, cp),
        ]);
        let email_addr = best_email(
            &string_prop(&props, PID_SMTP, cp),
            &string_prop(&props, PID_ADDR_TYPE, cp),
            &string_prop(&props, PID_EMAIL, cp),
        );
        let formatted = format_addr(
            (!name.is_empty()).then_some(name.as_str()),
            (!email_addr.is_empty()).then_some(email_addr.as_str()),
        );
        if formatted.is_empty() {
            continue;
        }
        let slot = match kind {
            2 => &mut email.cc,
            3 => &mut email.bcc,
            _ => &mut email.to,
        };
        push_list(slot, &formatted);
    }
}

fn fill_body(props: &HashMap<u16, Prop>, cp_text: u16, cp_html: u16, email: &mut ParsedEmail) {
    if let Some(prop) = props.get(&PID_HTML) {
        let html = match prop.typ {
            PT_UNICODE => decode_utf16(&prop.data),
            PT_STRING8 => decode_codepage(&prop.data, cp_html),
            _ => rtf::decode_html(&prop.data, cp_html),
        };
        if !html.trim().is_empty() {
            email.html_body = html;
        }
    }
    if let Some(prop) = props.get(&PID_BODY) {
        let text = match prop.typ {
            PT_STRING8 => decode_codepage(&prop.data, cp_text),
            _ => decode_utf16(&prop.data),
        };
        if !text.is_empty() {
            email.text_body = text;
        }
    }
    if email.html_body.is_empty()
        && let Some(prop) = props.get(&PID_RTF)
    {
        match rtf::rtf_body(&prop.data, cp_html) {
            Some(RtfBody::Html(html)) => email.html_body = html,
            Some(RtfBody::Text(text)) if email.text_body.is_empty() => email.text_body = text,
            _ => {}
        }
    }
}

fn fill_attachments<F: Read + Seek>(
    cf: &mut CompoundFile<F>,
    nodes: &[Node],
    cp: u16,
    raw_len: usize,
    budget: &mut Budget,
    email: &mut ParsedEmail,
) {
    let mut atts = storages_named(nodes, "__attach_version1.0_#");
    atts.truncate(MAX_ATTACHMENTS);
    for node in atts {
        if email.attachments.len() >= MAX_ATTACHMENTS {
            break;
        }
        let children = child_nodes(cf, &node.path);
        let mut props = load_props(cf, &children, false, budget);
        let method = long_prop(&props, PID_ATTACH_METHOD).unwrap_or(1);
        let mut filename = first_nonempty(&[
            string_prop(&props, PID_ATTACH_LONG_NAME, cp),
            string_prop(&props, PID_ATTACH_FILENAME, cp),
            string_prop(&props, PID_DISPLAY_NAME, cp),
        ]);
        let mut mime = string_prop(&props, PID_ATTACH_MIME, cp);
        let cid = clean_cid(&string_prop(&props, PID_ATTACH_CID, cp));
        let data = props
            .remove(&PID_ATTACH_DATA)
            .map(|p| p.data)
            .unwrap_or_default();
        let embedded = children
            .iter()
            .find(|c| !c.stream && c.name.to_ascii_lowercase().contains("3701000d"));
        let name_is_msg = filename.to_ascii_lowercase().ends_with(".msg");
        let embedded_msg = method == ATTACH_EMBEDDED
            || embedded.is_some()
            || data.starts_with(OLE_MAGIC)
            || name_is_msg;
        let mut display_size = None;
        if embedded_msg && data.is_empty() {
            if filename.is_empty()
                && let Some(store) = embedded.as_ref()
            {
                let nested = child_nodes(cf, &store.path);
                let nested_props = load_props(cf, &nested, false, budget);
                let subject = normalize_subject(&string_prop(&nested_props, PID_SUBJECT, cp));
                if !subject.is_empty() {
                    filename = format!("{subject}.msg");
                }
            }
            let path = embedded
                .map(|n| n.path.as_path())
                .unwrap_or(node.path.as_path());
            let sum = storage_len(cf, path);
            display_size = Some(usize::try_from(sum.min(raw_len as u64)).unwrap_or(raw_len));
        }
        if embedded_msg && !filename.to_ascii_lowercase().ends_with(".msg") {
            filename = if filename.is_empty() {
                "embedded.msg".into()
            } else {
                format!("{filename}.msg")
            };
        }
        if filename.is_empty() {
            filename = "attachment".into();
        }
        if embedded_msg {
            mime = "application/vnd.ms-outlook".into();
        } else if mime.is_empty() {
            mime = guess_mime(&filename)
                .unwrap_or("application/octet-stream")
                .to_string();
        }
        email.attachments.push(crate::parser::Attachment {
            filename: safe_filename(&filename, "attachment"),
            content_type: mime,
            data,
            content_id: cid,
            display_size,
        });
    }
}

fn apply_transport(headers: &str, email: &mut ParsedEmail) {
    if headers.trim().is_empty() {
        return;
    }
    let wrapped = if headers.ends_with("\n\n") || headers.ends_with("\r\n\r\n") {
        headers.to_string()
    } else if headers.ends_with('\n') {
        format!("{headers}\r\n")
    } else {
        format!("{headers}\r\n\r\n")
    };
    let parsed = parse_eml_bytes(wrapped.as_bytes());
    if !parsed.date.is_empty() {
        email.date = parsed.date;
        email.date_parts = parsed.date_parts;
    }
    fill_empty(&mut email.from, parsed.from);
    fill_empty(&mut email.to, parsed.to);
    fill_empty(&mut email.cc, parsed.cc);
    fill_empty(&mut email.bcc, parsed.bcc);
    fill_empty(&mut email.reply_to, parsed.reply_to);
    fill_empty(&mut email.subject, parsed.subject);
    fill_empty(&mut email.message_id, parsed.message_id);
}

fn fill_empty(slot: &mut String, value: String) {
    if slot.is_empty() {
        *slot = value;
    }
}

fn child_nodes<F: Read + Seek>(cf: &CompoundFile<F>, dir: &Path) -> Vec<Node> {
    let entries = if dir == Path::new("/") {
        Ok(cf.read_root_storage())
    } else {
        cf.read_storage(dir)
    };
    let Ok(entries) = entries else {
        return Vec::new();
    };
    entries
        .take(MAX_NODES)
        .map(|e| Node {
            name: e.name().to_string(),
            path: e.path().to_path_buf(),
            stream: e.is_stream(),
            len: e.len(),
        })
        .collect()
}

fn storages_named<'a>(nodes: &'a [Node], prefix: &str) -> Vec<&'a Node> {
    let mut found: Vec<_> = nodes
        .iter()
        .filter(|n| {
            !n.stream
                && n.name.len() >= prefix.len()
                && n.name[..prefix.len()].eq_ignore_ascii_case(prefix)
        })
        .collect();
    found.sort_by_key(|n| suffix_index(&n.name));
    found
}

fn suffix_index(name: &str) -> u64 {
    name.rsplit('#')
        .next()
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .unwrap_or(0)
}

fn load_props<F: Read + Seek>(
    cf: &mut CompoundFile<F>,
    nodes: &[Node],
    top_level: bool,
    budget: &mut Budget,
) -> HashMap<u16, Prop> {
    let mut props = HashMap::new();
    for node in nodes {
        if !node.stream {
            continue;
        }
        let Some((id, typ)) = parse_substg(&node.name) else {
            continue;
        };
        let Some(data) = read_exact(cf, &node.path, node.len, budget) else {
            continue;
        };
        insert_prop(&mut props, id, Prop { typ, data });
    }
    if let Some(node) = nodes
        .iter()
        .find(|n| n.stream && n.name.eq_ignore_ascii_case("__properties_version1.0"))
        && let Some(data) = read_prefix(cf, &node.path, node.len, MAX_PROP_STREAM, budget)
    {
        parse_prop_stream(&data, top_level, &mut props);
    }
    props
}

fn insert_prop(props: &mut HashMap<u16, Prop>, id: u16, prop: Prop) {
    if let Some(old) = props.get(&id)
        && rank(old.typ) >= rank(prop.typ)
    {
        return;
    }
    props.insert(id, prop);
}

fn rank(typ: u16) -> u8 {
    match typ {
        PT_UNICODE => 3,
        PT_STRING8 | PT_BINARY => 2,
        _ => 1,
    }
}

fn parse_substg(name: &str) -> Option<(u16, u16)> {
    let (prefix, rest) = name.split_at_checked(12)?;
    if !prefix.eq_ignore_ascii_case("__substg1.0_") || rest.len() != 8 {
        return None;
    }
    let id = u16::from_str_radix(&rest[..4], 16).ok()?;
    let typ = u16::from_str_radix(&rest[4..], 16).ok()?;
    Some((id, typ))
}

fn parse_prop_stream(data: &[u8], top_level: bool, props: &mut HashMap<u16, Prop>) {
    let mut i = header_len(data, top_level);
    let mut n = 0;
    while i + 16 <= data.len() && n < MAX_PROPS {
        n += 1;
        let id = u16::from_le_bytes([data[i], data[i + 1]]);
        let typ = u16::from_le_bytes([data[i + 2], data[i + 3]]);
        let value = &data[i + 8..i + 16];
        i += 16;
        if id == 0 || props.contains_key(&id) || !is_fixed(typ) {
            continue;
        }
        let bytes = if typ == PT_SYSTIME {
            value.to_vec()
        } else if typ == PT_BOOLEAN || typ == PT_I2 {
            value[..2].to_vec()
        } else {
            value[..4].to_vec()
        };
        props.insert(id, Prop { typ, data: bytes });
    }
}

fn header_len(data: &[u8], top_level: bool) -> usize {
    let len = data.len();
    let prefer = if top_level { 32 } else { 8 };
    if len >= prefer && (len - prefer).is_multiple_of(16) {
        return prefer;
    }
    let other = if top_level { 8 } else { 32 };
    if len >= other && (len - other).is_multiple_of(16) {
        return other;
    }
    prefer.min(len)
}

fn is_fixed(typ: u16) -> bool {
    matches!(
        typ,
        PT_I2 | PT_LONG | 0x0004 | 0x0005 | PT_BOOLEAN | 0x0014 | PT_SYSTIME | 0x0048
    )
}

fn read_exact<F: Read + Seek>(
    cf: &mut CompoundFile<F>,
    path: &Path,
    claimed: u64,
    budget: &mut Budget,
) -> Option<Vec<u8>> {
    let claimed = usize::try_from(claimed).ok()?;
    if claimed > budget.left {
        return None;
    }
    read_prefix(cf, path, claimed as u64, claimed, budget)
}

fn read_prefix<F: Read + Seek>(
    cf: &mut CompoundFile<F>,
    path: &Path,
    claimed: u64,
    max_take: usize,
    budget: &mut Budget,
) -> Option<Vec<u8>> {
    if budget.reads >= MAX_READS {
        return None;
    }
    budget.reads += 1;
    let claimed = usize::try_from(claimed).unwrap_or(max_take);
    let want = claimed.min(max_take);
    if want > budget.left {
        return None;
    }
    if want == 0 {
        return Some(Vec::new());
    }
    let stream = cf.open_stream(path).ok()?;
    let mut buf = Vec::new();
    stream.take(want as u64).read_to_end(&mut buf).ok()?;
    budget.left = budget.left.saturating_sub(buf.len());
    Some(buf)
}

fn storage_len<F: Read + Seek>(cf: &CompoundFile<F>, path: &Path) -> u64 {
    cf.walk_storage(path)
        .map(|entries| {
            entries
                .take(MAX_NODES)
                .filter(|e| e.is_stream())
                .fold(0u64, |sum, e| sum.saturating_add(e.len()))
        })
        .unwrap_or(0)
}

fn long_prop(props: &HashMap<u16, Prop>, id: u16) -> Option<i32> {
    let prop = props.get(&id)?;
    if prop.data.len() < 4 {
        return None;
    }
    Some(i32::from_le_bytes(prop.data[..4].try_into().ok()?))
}

fn time_prop(props: &HashMap<u16, Prop>, id: u16) -> Option<u64> {
    let prop = props.get(&id)?;
    if prop.data.len() < 8 {
        return None;
    }
    Some(u64::from_le_bytes(prop.data[..8].try_into().ok()?))
}

fn string_prop(props: &HashMap<u16, Prop>, id: u16, cp: u16) -> String {
    let Some(prop) = props.get(&id) else {
        return String::new();
    };
    match prop.typ {
        PT_UNICODE => decode_utf16(&prop.data),
        PT_STRING8 => decode_codepage(&prop.data, cp),
        _ => String::new(),
    }
}

fn pick_cp(first: Option<i32>, second: Option<i32>) -> u16 {
    codepage_value(first)
        .or_else(|| codepage_value(second))
        .unwrap_or(1252)
}

fn codepage_value(value: Option<i32>) -> Option<u16> {
    let value = value?;
    if (1..=i32::from(u16::MAX)).contains(&value) {
        Some(value as u16)
    } else {
        None
    }
}

fn decode_utf16(bytes: &[u8]) -> String {
    let mut bytes = bytes;
    if bytes.len() % 2 == 1 {
        bytes = &bytes[..bytes.len() - 1];
    }
    while bytes.len() >= 2 && bytes[bytes.len() - 2] == 0 && bytes[bytes.len() - 1] == 0 {
        bytes = &bytes[..bytes.len() - 2];
    }
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c));
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn decode_codepage(bytes: &[u8], cp: u16) -> String {
    let enc = rtf::encoding_for(cp);
    let bytes = if enc.name() == encoding_rs::UTF_16LE.name()
        || enc.name() == encoding_rs::UTF_16BE.name()
    {
        bytes
    } else {
        match bytes.iter().position(|&b| b == 0) {
            Some(i) => &bytes[..i],
            None => bytes,
        }
    };
    enc.decode(bytes).0.trim_end_matches('\0').to_string()
}

fn normalize_subject(subject: &str) -> String {
    let subject = subject.trim_matches('\0');
    let mut chars = subject.chars();
    if chars.next() != Some('\u{0001}') {
        return subject.to_string();
    }
    let Some(len_char) = chars.next() else {
        return String::new();
    };
    let n = len_char as usize;
    let rest: String = chars.collect();
    if n < rest.chars().count() {
        rest.chars().skip(n).collect()
    } else {
        rest
    }
}

fn format_date(ft: u64) -> Option<(mail_parser::DateTime, String)> {
    const TICKS: u64 = 10_000_000;
    const EPOCH_SECS: u64 = 11_644_473_600;
    let ticks = ft.checked_sub(EPOCH_SECS.saturating_mul(TICKS))?;
    let unix = ticks / TICKS;
    // 9999-12-31T23:59:59Z. Past that, DateTime's year no longer round-trips.
    if unix > 253_402_300_799 {
        return None;
    }
    let unix = i64::try_from(unix).ok()?;
    let dt = mail_parser::DateTime::from_timestamp(unix);
    if !dt.is_valid() {
        return None;
    }
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = usize::try_from((unix.div_euclid(86_400) + 4).rem_euclid(7)).ok()?;
    let month = MONTHS.get(usize::from(dt.month.checked_sub(1)?))?;
    let text = format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
        DAYS[wd], dt.day, month, dt.year, dt.hour, dt.minute, dt.second
    );
    Some((dt, text))
}

fn party(
    props: &HashMap<u16, Prop>,
    name_id: u16,
    smtp_id: u16,
    email_id: u16,
    type_id: u16,
    cp: u16,
) -> String {
    let name = string_prop(props, name_id, cp);
    let email = best_email(
        &string_prop(props, smtp_id, cp),
        &string_prop(props, type_id, cp),
        &string_prop(props, email_id, cp),
    );
    format_addr(
        (!name.is_empty()).then_some(name.as_str()),
        (!email.is_empty()).then_some(email.as_str()),
    )
}

fn best_email(smtp: &str, addr_type: &str, email: &str) -> String {
    if !smtp.is_empty() {
        return smtp.to_string();
    }
    if addr_type.eq_ignore_ascii_case("SMTP") || email.contains('@') {
        return email.to_string();
    }
    email.to_string()
}

fn first_nonempty(parts: &[String]) -> String {
    parts
        .iter()
        .find(|s| !s.is_empty())
        .cloned()
        .unwrap_or_default()
}

fn push_list(slot: &mut String, item: &str) {
    if item.is_empty() {
        return;
    }
    if !slot.is_empty() {
        slot.push_str(", ");
    }
    slot.push_str(item);
}

fn angle_id(id: &str) -> String {
    let id = id.trim().trim_matches('\0');
    if id.is_empty() {
        String::new()
    } else if id.starts_with('<') && id.ends_with('>') {
        id.to_string()
    } else {
        format!("<{id}>")
    }
}

fn clean_cid(cid: &str) -> Option<String> {
    let mut cid = cid.trim().trim_matches(|c| c == '<' || c == '>');
    if let Some(rest) = cid
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("cid:"))
        .map(|_| &cid[4..])
    {
        cid = rest.trim();
    }
    if cid.is_empty() {
        None
    } else {
        Some(cid.to_string())
    }
}

fn safe_filename(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || c == '/' || c == '\\' {
                '_'
            } else {
                c
            }
        })
        .take(200)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.to_string()
    }
}

fn guess_mime(name: &str) -> Option<&'static str> {
    let ext = name.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "htm" | "html" => "text/html",
        "eml" => "message/rfc822",
        "msg" => "application/vnd.ms-outlook",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_prefix_is_stripped() {
        assert_eq!(normalize_subject("Hello"), "Hello");
        assert_eq!(normalize_subject("\u{0001}\u{0004}RE: Hello"), "Hello");
        assert_eq!(normalize_subject("\u{0001}"), "");
    }

    #[test]
    fn filetime_formats_as_utc() {
        // 2024-01-01 12:00:00 UTC.
        let ft = (1_704_110_400u64 + 11_644_473_600) * 10_000_000;
        let (dt, text) = format_date(ft).unwrap();
        assert_eq!(text, "Mon, 01 Jan 2024 12:00:00 +0000");
        assert_eq!((dt.year, dt.month, dt.day, dt.hour), (2024, 1, 1, 12));
        assert!(format_date(0).is_none());
    }

    #[test]
    fn garbage_does_not_panic() {
        assert!(parse_msg_bytes(b"").text_body.contains("could not be read"));
        assert!(
            parse_msg_bytes(OLE_MAGIC)
                .text_body
                .contains("could not be read")
        );
        assert!(
            parse_msg_bytes(&[0u8; 512])
                .text_body
                .contains("could not be read")
        );
        let mut state = 0x1234_5678_u64;
        for _ in 0..80 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let n = (state % 400) as usize;
            let mut data = vec![0u8; n];
            for b in &mut data {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                *b = state as u8;
            }
            if state & 1 == 0 {
                data.splice(0..0, OLE_MAGIC.iter().copied());
            }
            let _ = parse_msg_bytes(&data);
        }
    }

    #[test]
    fn empty_compound_file_is_an_empty_message() {
        let mut comp = CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
        comp.flush().unwrap();
        let bytes = comp.into_inner().into_inner();
        assert!(bytes.starts_with(OLE_MAGIC));
        let msg = parse_msg_bytes(&bytes);
        assert!(msg.subject.is_empty());
        assert!(msg.text_body.is_empty(), "{}", msg.text_body);
        assert!(msg.html_body.is_empty());
    }
}
