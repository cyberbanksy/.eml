use std::collections::BTreeMap;
use std::path::Path;

use mail_parser::{
    Address, HeaderName, Message, MessageParser, MessagePart, MimeHeaders, PartType,
};

use crate::error::Result;
use crate::html::escape;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Attachment {
    pub filename: String,
    pub content_type: String,
    pub data: Vec<u8>,
    pub content_id: Option<String>,
    /// Byte size to show when the attachment is listed but its bytes are not
    /// stored, as with an embedded message left inside a `.msg` file.
    pub display_size: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedEmail {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub date: String,
    pub message_id: String,
    pub html_body: String,
    pub text_body: String,
    pub attachments: Vec<Attachment>,
    /// Parsed Date header, kept for PDF metadata.
    pub date_parts: Option<mail_parser::DateTime>,
}

impl Attachment {
    /// Size printed in the header block.
    pub fn display_len(&self) -> usize {
        self.display_size.unwrap_or(self.data.len())
    }
}

impl ParsedEmail {
    pub fn body_html(&self) -> String {
        // Whitespace-only HTML is empty for body selection, so a text/plain
        // alternative is used instead of a blank page.
        if !self.html_body.trim().is_empty() {
            return self.html_body.clone();
        }
        if !self.text_body.is_empty() {
            return text_as_html(&self.text_body);
        }
        "<p><em>No content</em></p>".to_string()
    }

    pub fn inline_images(&self) -> BTreeMap<String, &Attachment> {
        self.attachments
            .iter()
            .filter(|a| a.content_type.starts_with("image/"))
            .filter_map(|a| a.content_id.clone().map(|cid| (cid, a)))
            .collect()
    }

    /// Attachments a reader should be told about: everything except an image
    /// the body shows through a `cid:` URL.
    ///
    /// A Content-ID alone does not make an image inline. Gmail and Apple Mail
    /// put one on ordinary attachments, and an image the body never points at
    /// is not drawn anywhere, so it has to be listed (and extracted).
    pub fn listed_attachments(&self) -> Vec<&Attachment> {
        let shown = crate::html::referenced_cids(&self.body_html());
        let inline = self.inline_images();
        self.attachments
            .iter()
            .filter(|a| {
                !inline.iter().any(|(cid, image)| {
                    std::ptr::eq(*image, *a)
                        && image.data.len() <= crate::html::MAX_INLINE_IMAGE_BYTES
                        && shown.contains(&cid.to_lowercase())
                })
            })
            .collect()
    }
}

/// Plain text as it is drawn on the page.
fn text_as_html(text: &str) -> String {
    format!(
        "<pre style='white-space:pre-wrap;font-family:monospace'>{}</pre>",
        escape(text)
    )
}

/// One piece of the message body, in message order. The parts of a
/// `multipart/alternative` are one piece with two renderings; any other body
/// part is a piece of its own.
#[derive(Default)]
struct BodyPiece {
    /// The enclosing `multipart/alternative`, if any.
    alternative: Option<usize>,
    plain: Option<String>,
    html: Option<String>,
}

/// Join the pieces into the two bodies. A piece with no HTML rendering is shown
/// as its plain text when any other piece has HTML, so nothing is dropped.
fn join_body(pieces: Vec<BodyPiece>, parsed: &mut ParsedEmail) {
    let any_html = pieces.iter().any(|p| p.html.is_some());
    let mut html = Vec::new();
    let mut plain = Vec::new();
    for piece in pieces {
        if any_html {
            match (&piece.html, &piece.plain) {
                (Some(h), _) => html.push(h.clone()),
                (None, Some(t)) => html.push(text_as_html(t)),
                (None, None) => {}
            }
        }
        if let Some(t) = piece.plain {
            plain.push(t);
        }
    }
    parsed.html_body = html.join("\n");
    parsed.text_body = plain.join("\n");
}

pub fn parse_eml(path: &Path) -> Result<ParsedEmail> {
    Ok(parse_eml_bytes(&std::fs::read(path)?))
}

pub fn parse_eml_bytes(raw: &[u8]) -> ParsedEmail {
    let Some(msg) = MessageParser::default().parse(raw) else {
        return ParsedEmail {
            text_body: String::from_utf8_lossy(raw).into_owned(),
            ..Default::default()
        };
    };

    let mut parsed = ParsedEmail {
        subject: msg.subject().unwrap_or_default().to_string(),
        from: address_header(&msg, HeaderName::From),
        to: address_header(&msg, HeaderName::To),
        cc: address_header(&msg, HeaderName::Cc),
        bcc: address_header(&msg, HeaderName::Bcc),
        reply_to: address_header(&msg, HeaderName::ReplyTo),
        date: raw_header(&msg, HeaderName::Date),
        message_id: msg
            .message_id()
            .map(|id| format!("<{id}>"))
            .unwrap_or_default(),
        date_parts: msg.date().cloned(),
        ..Default::default()
    };

    let mut leaves = Vec::new();
    walk(&msg, 0, None, 0, &mut leaves);
    let mut pieces = Vec::new();
    for (id, alternative) in leaves {
        classify(&msg.parts[id], alternative, &mut pieces, &mut parsed);
    }
    join_body(pieces, &mut parsed);
    parsed
}

/// Nesting deeper than this is not walked. Real mail nests a handful of levels.
const MAX_DEPTH: usize = 64;

/// Collect leaf part ids without descending into attached messages. Each leaf
/// carries the id of the nearest enclosing `multipart/alternative`, if any.
fn walk(
    msg: &Message<'_>,
    id: usize,
    alternative: Option<usize>,
    depth: usize,
    out: &mut Vec<(usize, Option<usize>)>,
) {
    let Some(part) = msg.parts.get(id) else {
        return;
    };
    match &part.body {
        PartType::Multipart(children) => {
            if depth >= MAX_DEPTH {
                return;
            }
            let alternative = if content_type(part) == "multipart/alternative" {
                Some(id)
            } else {
                alternative
            };
            for child in children {
                walk(msg, *child as usize, alternative, depth + 1, out);
            }
        }
        _ => out.push((id, alternative)),
    }
}

/// The piece this body part belongs to: the open piece of its
/// `multipart/alternative`, or a new one.
fn piece_for(pieces: &mut Vec<BodyPiece>, alternative: Option<usize>) -> &mut BodyPiece {
    let found =
        alternative.and_then(|group| pieces.iter().rposition(|p| p.alternative == Some(group)));
    let index = found.unwrap_or_else(|| {
        pieces.push(BodyPiece {
            alternative,
            ..Default::default()
        });
        pieces.len() - 1
    });
    &mut pieces[index]
}

fn content_type(part: &MessagePart<'_>) -> String {
    part.content_type()
        .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")).to_ascii_lowercase())
        .unwrap_or_else(|| "text/plain".to_string())
}

fn is_message_body_type(ct: &str) -> bool {
    ct == "text/html" || ct == "text/plain"
}

fn classify(
    part: &MessagePart<'_>,
    alternative: Option<usize>,
    pieces: &mut Vec<BodyPiece>,
    parsed: &mut ParsedEmail,
) {
    let ct = content_type(part);
    let filename = part.attachment_name().map(str::to_string);
    let disposition = part
        .content_disposition()
        .map(|d| d.ctype().to_ascii_lowercase());
    // A filename on text/html or text/plain is normal (`name="message.html"`,
    // or `Content-Disposition: inline; filename=...`). Only an explicit
    // attachment disposition takes those parts out of the body.
    let explicit_attachment = disposition.as_deref() == Some("attachment");
    let is_attachment = explicit_attachment
        || (filename.is_some() && !ct.starts_with("image/") && !is_message_body_type(&ct));
    let is_message = matches!(part.body, PartType::Message(_));

    if !is_attachment && !is_message && ct == "text/html" {
        let text = text_of(part);
        if text.trim().is_empty() {
            // Not a body and not an attachment, so a text/plain alternative can be shown.
            return;
        }
        // A second HTML rendering inside one multipart/alternative is a
        // duplicate of the first, and stays an attachment. HTML parts outside
        // it (text, attachment, more text) are all body, in order.
        let piece = piece_for(pieces, alternative);
        if piece.html.is_none() {
            piece.html = Some(text);
            return;
        }
    } else if !is_attachment && !is_message && ct == "text/plain" {
        let text = text_of(part);
        if text.trim().is_empty() {
            return;
        }
        let piece = piece_for(pieces, alternative);
        if piece.plain.is_none() {
            piece.plain = Some(text);
            return;
        }
    }

    let default_name = if is_message || ct.starts_with("message/") {
        "forwarded.eml"
    } else {
        "attachment"
    };
    parsed.attachments.push(Attachment {
        filename: filename.unwrap_or_else(|| default_name.to_string()),
        content_type: ct,
        data: part.contents().to_vec(),
        content_id: part
            .content_id()
            .map(|s| s.trim().trim_matches(['<', '>']).to_string())
            .filter(|s| !s.is_empty()),
        display_size: None,
    });
}

fn text_of(part: &MessagePart<'_>) -> String {
    match &part.body {
        PartType::Text(t) | PartType::Html(t) => t.to_string(),
        _ => String::from_utf8_lossy(part.contents()).into_owned(),
    }
}

fn raw_header(msg: &Message<'_>, name: HeaderName<'_>) -> String {
    msg.header_raw(name).map(unfold).unwrap_or_default()
}

/// Collapse folded header lines and trim, like Python's `str(msg[name])`.
fn unfold(raw: &str) -> String {
    raw.split(['\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn address_header(msg: &Message<'_>, name: HeaderName<'_>) -> String {
    let Some(value) = msg.header(name.clone()) else {
        return String::new();
    };
    match value.as_address() {
        Some(addr) => format_address(addr),
        None => value
            .as_text()
            .map(str::to_string)
            .unwrap_or_else(|| raw_header(msg, name)),
    }
}

pub(crate) fn format_addr(name: Option<&str>, email: Option<&str>) -> String {
    let name = name.map(|n| {
        if n.contains([',', ';', ':', '<', '>', '@', '"']) {
            format!("\"{}\"", n.replace('"', "\\\""))
        } else {
            n.to_string()
        }
    });
    match (name, email) {
        (Some(n), Some(e)) => format!("{n} <{e}>"),
        (None, Some(e)) => e.to_string(),
        (Some(n), None) => n,
        (None, None) => String::new(),
    }
}

fn format_address(addr: &Address<'_>) -> String {
    match addr {
        Address::List(list) => list
            .iter()
            .map(|a| format_addr(a.name(), a.address()))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Address::Group(groups) => groups
            .iter()
            .map(|g| {
                let inner = g
                    .addresses
                    .iter()
                    .map(|a| format_addr(a.name(), a.address()))
                    .collect::<Vec<_>>()
                    .join(", ");
                match &g.name {
                    Some(n) => format!("{n}: {inner};"),
                    None => inner,
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
    }
}
