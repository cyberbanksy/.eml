//! Build small Outlook `.msg` files for tests. These are generated Compound File
//! binaries, not copies of anyone's mail.

use std::io::{Cursor, Write};

use cfb::CompoundFile;

#[derive(Clone, Debug)]
pub struct Person {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, Default)]
pub struct Att {
    pub filename: String,
    pub mime: String,
    pub data: Vec<u8>,
    pub content_id: Option<String>,
    /// Store an embedded-message storage instead of `data`.
    pub embedded: bool,
    /// Subject written inside the embedded message, used when `filename` is empty.
    pub embedded_subject: String,
}

#[derive(Clone, Debug)]
pub struct MsgSpec {
    pub subject: String,
    /// When set, the subject is this String8 blob instead of UTF-16 `subject`.
    pub subject_string8: Option<Vec<u8>>,
    /// Prefix the Unicode subject the way Outlook marks "RE:"/"FW:".
    pub subject_prefix: Option<String>,
    pub codepage: u16,
    pub from_name: String,
    pub from_email: String,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    /// PidTagDisplayTo, used only when `to` is empty in the assertions.
    pub display_to: String,
    /// FILETIME, 100 ns since 1601-01-01 UTC.
    pub date: Option<u64>,
    pub message_id: String,
    pub html: Option<Vec<u8>>,
    pub plain: Option<String>,
    pub rtf_compressed: Option<Vec<u8>>,
    pub transport_headers: Option<String>,
    pub attachments: Vec<Att>,
    pub lowercase_names: bool,
}

impl Default for MsgSpec {
    fn default() -> Self {
        Self {
            subject: String::new(),
            subject_string8: None,
            subject_prefix: None,
            codepage: 1252,
            from_name: String::new(),
            from_email: String::new(),
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            display_to: String::new(),
            date: None,
            message_id: String::new(),
            html: None,
            plain: None,
            rtf_compressed: None,
            transport_headers: None,
            attachments: Vec::new(),
            lowercase_names: false,
        }
    }
}

pub fn utf16(s: &str) -> Vec<u8> {
    let mut v = Vec::new();
    for unit in s.encode_utf16() {
        v.extend_from_slice(&unit.to_le_bytes());
    }
    v.extend_from_slice(&[0, 0]);
    v
}

fn substg(id: u16, typ: u16, lower: bool) -> String {
    let name = format!("__substg1.0_{id:04X}{typ:04X}");
    if lower {
        name.to_ascii_lowercase()
    } else {
        name
    }
}

fn prop_stream(header: usize, entries: &[[u8; 16]]) -> Vec<u8> {
    let mut out = vec![0u8; header];
    for entry in entries {
        out.extend_from_slice(entry);
    }
    out
}

fn long_entry(id: u16, value: i32) -> [u8; 16] {
    let mut e = [0u8; 16];
    e[0..2].copy_from_slice(&id.to_le_bytes());
    e[2..4].copy_from_slice(&0x0003u16.to_le_bytes());
    e[8..12].copy_from_slice(&value.to_le_bytes());
    e
}

fn time_entry(id: u16, value: u64) -> [u8; 16] {
    let mut e = [0u8; 16];
    e[0..2].copy_from_slice(&id.to_le_bytes());
    e[2..4].copy_from_slice(&0x0040u16.to_le_bytes());
    e[8..16].copy_from_slice(&value.to_le_bytes());
    e
}

fn put(comp: &mut CompoundFile<Cursor<Vec<u8>>>, path: &str, bytes: &[u8]) {
    comp.create_stream(path)
        .unwrap_or_else(|e| panic!("create {path}: {e}"))
        .write_all(bytes)
        .unwrap();
}

/// 2024-01-01 12:00:00 UTC as a FILETIME.
pub fn filetime_2024() -> u64 {
    (1_704_110_400u64 + 11_644_473_600) * 10_000_000
}

pub fn build_msg(spec: &MsgSpec) -> Vec<u8> {
    let lower = spec.lowercase_names;
    let mut comp = CompoundFile::create(Cursor::new(Vec::new())).unwrap();

    if let Some(bytes) = &spec.subject_string8 {
        put(
            &mut comp,
            &format!("/{}", substg(0x0037, 0x001E, lower)),
            bytes,
        );
    } else {
        let text = if let Some(prefix) = &spec.subject_prefix {
            let n = u16::try_from(prefix.chars().count()).unwrap_or(0);
            format!(
                "\u{0001}{}{prefix}{}",
                char::from_u32(u32::from(n)).unwrap_or('\0'),
                spec.subject
            )
        } else {
            spec.subject.clone()
        };
        put(
            &mut comp,
            &format!("/{}", substg(0x0037, 0x001F, lower)),
            &utf16(&text),
        );
    }
    if !spec.from_name.is_empty() {
        put(
            &mut comp,
            &format!("/{}", substg(0x0042, 0x001F, lower)),
            &utf16(&spec.from_name),
        );
    }
    if !spec.from_email.is_empty() {
        put(
            &mut comp,
            &format!("/{}", substg(0x5D02, 0x001F, lower)),
            &utf16(&spec.from_email),
        );
        put(
            &mut comp,
            &format!("/{}", substg(0x0064, 0x001F, lower)),
            &utf16("SMTP"),
        );
    }
    if !spec.message_id.is_empty() {
        put(
            &mut comp,
            &format!("/{}", substg(0x1035, 0x001F, lower)),
            &utf16(&spec.message_id),
        );
    }
    if !spec.display_to.is_empty() {
        put(
            &mut comp,
            &format!("/{}", substg(0x0E04, 0x001F, lower)),
            &utf16(&spec.display_to),
        );
    }
    if let Some(html) = &spec.html {
        put(
            &mut comp,
            &format!("/{}", substg(0x1013, 0x0102, lower)),
            html,
        );
    }
    if let Some(plain) = &spec.plain {
        put(
            &mut comp,
            &format!("/{}", substg(0x1000, 0x001F, lower)),
            &utf16(plain),
        );
    }
    if let Some(rtf) = &spec.rtf_compressed {
        put(
            &mut comp,
            &format!("/{}", substg(0x1009, 0x0102, lower)),
            rtf,
        );
    }
    if let Some(headers) = &spec.transport_headers {
        put(
            &mut comp,
            &format!("/{}", substg(0x007D, 0x001F, lower)),
            &utf16(headers),
        );
    }

    let mut fixed = vec![
        long_entry(0x3FFD, i32::from(spec.codepage)),
        long_entry(0x3FDE, i32::from(spec.codepage)),
    ];
    if let Some(ft) = spec.date {
        fixed.push(time_entry(0x0039, ft));
    }
    put(
        &mut comp,
        "/__properties_version1.0",
        &prop_stream(32, &fixed),
    );

    let mut index = 0u32;
    for (kind, people) in [(1i32, &spec.to), (2, &spec.cc), (3, &spec.bcc)] {
        for person in people {
            let dir = format!("/__recip_version1.0_#{index:08X}");
            comp.create_storage(&dir).unwrap();
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x3001, 0x001F, lower)),
                &utf16(&person.name),
            );
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x39FE, 0x001F, lower)),
                &utf16(&person.email),
            );
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x3002, 0x001F, lower)),
                &utf16("SMTP"),
            );
            put(
                &mut comp,
                &format!("{dir}/__properties_version1.0"),
                &prop_stream(8, &[long_entry(0x0C15, kind)]),
            );
            index += 1;
        }
    }

    for (i, att) in spec.attachments.iter().enumerate() {
        let dir = format!("/__attach_version1.0_#{i:08X}");
        comp.create_storage(&dir).unwrap();
        if !att.filename.is_empty() {
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x3707, 0x001F, lower)),
                &utf16(&att.filename),
            );
        }
        if !att.mime.is_empty() {
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x370E, 0x001F, lower)),
                &utf16(&att.mime),
            );
        }
        if let Some(cid) = &att.content_id {
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x3712, 0x001F, lower)),
                &utf16(cid),
            );
        }
        let method = if att.embedded { 5 } else { 1 };
        put(
            &mut comp,
            &format!("{dir}/__properties_version1.0"),
            &prop_stream(8, &[long_entry(0x3705, method)]),
        );
        if att.embedded {
            let store = format!("{dir}/{}", substg(0x3701, 0x000D, lower));
            comp.create_storage(&store).unwrap();
            if !att.embedded_subject.is_empty() {
                put(
                    &mut comp,
                    &format!("{store}/{}", substg(0x0037, 0x001F, lower)),
                    &utf16(&att.embedded_subject),
                );
            }
            put(
                &mut comp,
                &format!("{store}/__substg1.0_1000001F"),
                &utf16("nested"),
            );
        } else if !att.data.is_empty() {
            put(
                &mut comp,
                &format!("{dir}/{}", substg(0x3701, 0x0102, lower)),
                &att.data,
            );
        }
    }

    comp.flush().unwrap();
    comp.into_inner().into_inner()
}

/// MS-OXRTFCP uncompressed wrapper (`MELA`).
pub fn uncompressed_rtf(rtf: &str) -> Vec<u8> {
    let raw = rtf.as_bytes();
    let raw_size = raw.len() as u32;
    let mut v = Vec::new();
    v.extend_from_slice(&(raw_size + 12).to_le_bytes());
    v.extend_from_slice(&raw_size.to_le_bytes());
    v.extend_from_slice(&0x414C_454Du32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(raw);
    v
}
