mod common;

use common::*;
use doteml::{ParsedEmail, parse_eml, parse_eml_bytes};

#[test]
fn simple_subject() {
    let (_d, p) = simple_eml();
    assert_eq!(parse_eml(&p).unwrap().subject, "Test Email");
}

#[test]
fn simple_from() {
    let (_d, p) = simple_eml();
    assert!(parse_eml(&p).unwrap().from.contains("sender@example.com"));
}

#[test]
fn simple_to() {
    let (_d, p) = simple_eml();
    assert!(parse_eml(&p).unwrap().to.contains("recipient@example.com"));
}

#[test]
fn simple_date() {
    let (_d, p) = simple_eml();
    assert!(parse_eml(&p).unwrap().date.contains("2024"));
}

#[test]
fn simple_html_body() {
    let (_d, p) = simple_eml();
    assert!(parse_eml(&p).unwrap().html_body.contains("<h1>Hello</h1>"));
}

#[test]
fn simple_body_html() {
    let (_d, p) = simple_eml();
    assert!(
        parse_eml(&p)
            .unwrap()
            .body_html()
            .contains("<h1>Hello</h1>")
    );
}

#[test]
fn plain_text_body() {
    let (_d, p) = plaintext_eml();
    assert!(
        parse_eml(&p)
            .unwrap()
            .text_body
            .contains("plain text email")
    );
}

#[test]
fn plain_no_html() {
    let (_d, p) = plaintext_eml();
    assert_eq!(parse_eml(&p).unwrap().html_body, "");
}

#[test]
fn plain_body_html_wraps_pre() {
    let (_d, p) = plaintext_eml();
    let body = parse_eml(&p).unwrap().body_html();
    assert!(body.contains("<pre"));
    assert!(body.contains("plain text email"));
}

#[test]
fn multipart_prefers_html() {
    let (_d, p) = multipart_eml();
    assert!(
        parse_eml(&p)
            .unwrap()
            .html_body
            .contains("<h1>HTML Version</h1>")
    );
}

#[test]
fn multipart_keeps_text() {
    let (_d, p) = multipart_eml();
    assert!(
        parse_eml(&p)
            .unwrap()
            .text_body
            .contains("Plain text version")
    );
}

#[test]
fn cc_field() {
    let (_d, p) = cc_eml();
    let cc = parse_eml(&p).unwrap().cc;
    assert!(cc.contains("cc1@example.com"));
    assert!(cc.contains("cc2@example.com"));
}

#[test]
fn encoded_subject_decoded() {
    let (_d, p) = encoded_subject_eml();
    let subject = parse_eml(&p).unwrap().subject;
    assert!(subject.contains("Hello"));
    assert!(subject.contains('👋'));
}

#[test]
fn legoland_parses() {
    let e = parse_eml(&legoland()).unwrap();
    assert!(e.from.contains("LEGOLAND"));
    assert!(!e.subject.is_empty());
    assert!(!e.html_body.is_empty() || !e.text_body.is_empty());
}

#[test]
fn legoland_from_utf8_alias() {
    let e = parse_eml(&legoland()).unwrap();
    assert!(
        e.from.starts_with("LEGOLAND® California Resort"),
        "{}",
        e.from
    );
}

#[test]
fn legoland_subject() {
    let s = parse_eml(&legoland()).unwrap().subject;
    assert!(s.contains("Ends Tonight") && s.contains("Tickets"), "{s}");
}

#[test]
fn legoland_date() {
    let d = parse_eml(&legoland()).unwrap().date;
    assert!(d.contains("2026") || d.contains("Nov"), "{d}");
}

#[test]
fn legoland_message_id() {
    let id = parse_eml(&legoland()).unwrap().message_id;
    assert!(id.starts_with('<') && id.ends_with('>'), "{id}");
}

#[test]
fn unknown_charset_does_not_crash() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: x\nContent-Type: text/plain; charset=x-nonsense\n\nhello world\n",
    );
    assert!(parse_eml(&p).unwrap().text_body.contains("hello world"));
}

#[test]
fn forwarded_message_is_attachment() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: Fwd\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/html\n\n<p>outer body</p>\n\
         --B\nContent-Type: message/rfc822\n\n\
         From: b@example.com\nSubject: inner\nContent-Type: text/html\n\n<p>INNER body</p>\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("outer body"));
    assert!(!e.html_body.contains("INNER"));
    let names: Vec<_> = e.attachments.iter().map(|a| a.filename.as_str()).collect();
    assert_eq!(names, ["forwarded.eml"]);
}

#[test]
fn attachments_listed_in_order() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: att\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain\n\nbody\n\
         --B\nContent-Type: text/calendar\n\
         Content-Disposition: attachment; filename=\"invite.ics\"\n\nBEGIN:VCALENDAR\n\
         --B\nContent-Type: application/pdf\n\
         Content-Disposition: attachment; filename=\"doc.pdf\"\n\
         Content-Transfer-Encoding: base64\n\nJVBERi0=\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert_eq!(e.text_body.trim(), "body");
    let names: Vec<_> = e
        .listed_attachments()
        .iter()
        .map(|a| a.filename.clone())
        .collect();
    assert_eq!(names, ["invite.ics", "doc.pdf"]);
}

/// Gmail gives every attachment a Content-ID. Only an image the body shows
/// through `cid:` is inline; the rest are attachments.
#[test]
fn image_with_content_id_is_listed_unless_the_body_shows_it() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: photo\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/html\n\n<p>Logo: <img src=\"cid:LOGO@x\"></p>\n\
         --B\nContent-Type: image/png; name=\"logo.png\"\n\
         Content-Disposition: inline; filename=\"logo.png\"\n\
         Content-ID: <logo@x>\n\
         Content-Transfer-Encoding: base64\n\niVBORw0KGgo=\n\
         --B\nContent-Type: image/jpeg; name=\"IMG_0001.jpg\"\n\
         Content-Disposition: attachment; filename=\"IMG_0001.jpg\"\n\
         X-Attachment-Id: f_abc123\n\
         Content-ID: <f_abc123>\n\
         Content-Transfer-Encoding: base64\n\n/9j/4AAQSkZJRg==\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    let names: Vec<_> = e
        .listed_attachments()
        .iter()
        .map(|a| a.filename.clone())
        .collect();
    assert_eq!(names, ["IMG_0001.jpg"]);
    let header = doteml::html::header_block(&e);
    assert!(header.contains("IMG_0001.jpg"), "{header}");
    assert!(!header.contains("logo.png"), "{header}");
}

#[test]
fn named_html_is_the_body() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: named\nMIME-Version: 1.0\n\
         Content-Type: text/html; charset=utf-8; name=\"message.html\"\n\n\
         <html><body><p>Hello body</p></body></html>\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("Hello body"), "{}", e.html_body);
    assert!(e.attachments.is_empty(), "{:?}", e.attachments);
    assert!(!e.body_html().contains("No content"));
}

#[test]
fn inline_filename_plain_is_the_body() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: named\nMIME-Version: 1.0\n\
         Content-Type: text/plain; charset=utf-8\n\
         Content-Disposition: inline; filename=\"notes.txt\"\n\n\
         Hello plain\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.text_body.contains("Hello plain"), "{:?}", e.text_body);
    assert!(e.attachments.is_empty(), "{:?}", e.attachments);
    assert!(e.body_html().contains("Hello plain"));
}

#[test]
fn named_html_in_alternative_is_the_body() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: alt\nMIME-Version: 1.0\n\
         Content-Type: multipart/alternative; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain; charset=utf-8; name=\"message.txt\"\n\n\
         Plain fallback\n\
         --B\nContent-Type: text/html; charset=utf-8; name=\"message.html\"\n\
         Content-Disposition: inline; filename=\"message.html\"\n\n\
         <html><body><p>HTML body</p></body></html>\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("HTML body"), "{}", e.html_body);
    assert!(e.text_body.contains("Plain fallback"), "{:?}", e.text_body);
    assert!(
        e.attachments.is_empty(),
        "{:?}",
        e.attachments
            .iter()
            .map(|a| a.filename.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn explicit_attachment_text_stays_an_attachment() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: att\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain\n\nCover note\n\
         --B\nContent-Type: text/html; name=\"message.html\"\n\
         Content-Disposition: attachment; filename=\"message.html\"\n\n\
         <p>Attached html</p>\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.text_body.contains("Cover note"), "{:?}", e.text_body);
    assert!(e.html_body.is_empty(), "{}", e.html_body);
    assert_eq!(e.attachments.len(), 1);
    assert_eq!(e.attachments[0].filename, "message.html");
    assert!(e.body_html().contains("Cover note"));
    assert!(!e.body_html().contains("Attached html"));
}

/// Apple Mail writes text, attachment, text as separate body parts. All of the
/// text is the message, in order.
#[test]
fn every_body_part_is_rendered_in_order() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: parts\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/html\n\n<p>before the file</p>\n\
         --B\nContent-Type: application/pdf; name=\"doc.pdf\"\n\
         Content-Disposition: inline; filename=\"doc.pdf\"\n\
         Content-Transfer-Encoding: base64\n\nJVBERi0=\n\
         --B\nContent-Type: text/html\n\n<p>after the file</p>\n\
         --B\nContent-Type: text/plain\n\nlist footer <unsubscribe>\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    let body = e.body_html();
    let (before, after, footer) = (
        body.find("before the file").expect("first part"),
        body.find("after the file").expect("second part"),
        body.find("list footer &lt;unsubscribe&gt;")
            .expect("plain part, escaped"),
    );
    assert!(before < after && after < footer, "{body}");
    let names: Vec<_> = e.attachments.iter().map(|a| a.filename.as_str()).collect();
    assert_eq!(names, ["doc.pdf"]);
}

/// A plain-text message split around an attachment keeps all of its text.
#[test]
fn every_plain_part_is_kept() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: parts\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain\n\nfirst half\n\
         --B\nContent-Type: application/pdf; name=\"doc.pdf\"\n\
         Content-Transfer-Encoding: base64\n\nJVBERi0=\n\
         --B\nContent-Type: text/plain\n\nsecond half\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.is_empty(), "{}", e.html_body);
    assert!(e.text_body.contains("first half"), "{:?}", e.text_body);
    assert!(e.text_body.contains("second half"), "{:?}", e.text_body);
    assert_eq!(e.attachments.len(), 1);
}

/// Two alternatives side by side: each contributes its HTML once, and the
/// plain renderings are not drawn a second time.
#[test]
fn alternatives_are_not_drawn_twice() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: alts\nMIME-Version: 1.0\n\
         Content-Type: multipart/mixed; boundary=\"M\"\n\n\
         --M\nContent-Type: multipart/alternative; boundary=\"A\"\n\n\
         --A\nContent-Type: text/plain\n\nplain one\n\
         --A\nContent-Type: text/html\n\n<p>html one</p>\n\
         --A--\n\
         --M\nContent-Type: multipart/alternative; boundary=\"C\"\n\n\
         --C\nContent-Type: text/plain\n\nplain two\n\
         --C\nContent-Type: text/html\n\n<p>html two</p>\n\
         --C--\n\
         --M--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("html one"), "{}", e.html_body);
    assert!(e.html_body.contains("html two"), "{}", e.html_body);
    assert!(!e.html_body.contains("plain"), "{}", e.html_body);
    assert!(e.text_body.contains("plain one"), "{:?}", e.text_body);
    assert!(e.text_body.contains("plain two"), "{:?}", e.text_body);
    assert!(e.attachments.is_empty());
}

#[test]
fn second_html_in_one_alternative_stays_an_attachment() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: two\nMIME-Version: 1.0\n\
         Content-Type: multipart/alternative; boundary=\"B\"\n\n\
         --B\nContent-Type: text/html\n\n<p>main</p>\n\
         --B\nContent-Type: text/html\n\n<p>extra</p>\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("main"), "{}", e.html_body);
    assert!(!e.html_body.contains("extra"));
    assert_eq!(e.attachments.len(), 1);
    assert!(
        String::from_utf8_lossy(&e.attachments[0].data).contains("extra"),
        "{:?}",
        e.attachments
    );
}

#[test]
fn blank_html_falls_back_to_plain() {
    for (label, raw) in [
        (
            "html after plain",
            "From: a@example.com\nSubject: blank\nMIME-Version: 1.0\n\
             Content-Type: multipart/alternative; boundary=\"B\"\n\n\
             --B\nContent-Type: text/plain; charset=utf-8\n\n\
             Useful plain text\n\
             --B\nContent-Type: text/html; charset=utf-8\n\n\
             \n   \n\t\n\
             --B--\n",
        ),
        (
            "html before plain",
            "From: a@example.com\nSubject: blank\nMIME-Version: 1.0\n\
             Content-Type: multipart/alternative; boundary=\"B\"\n\n\
             --B\nContent-Type: text/html; charset=utf-8\n\n\
             \n\n\
             --B\nContent-Type: text/plain; charset=utf-8\n\n\
             Useful plain text\n\
             --B--\n",
        ),
    ] {
        let (_d, p) = write_eml("m.eml", raw);
        let e = parse_eml(&p).unwrap();
        assert!(
            e.html_body.trim().is_empty(),
            "{label}: html={:?}",
            e.html_body
        );
        assert!(
            e.text_body.contains("Useful plain text"),
            "{label}: text={:?}",
            e.text_body
        );
        let body = e.body_html();
        assert!(body.contains("Useful plain text"), "{label}: {body}");
        assert!(!body.contains("No content"), "{label}: {body}");
        assert!(e.attachments.is_empty(), "{label}: {:?}", e.attachments);
    }
}

#[test]
fn whitespace_html_field_falls_back_to_text() {
    let e = ParsedEmail {
        html_body: " \n\t ".into(),
        text_body: "Useful plain text".into(),
        ..Default::default()
    };
    let body = e.body_html();
    assert!(body.contains("Useful plain text"), "{body}");
    assert!(!body.contains("No content"));
}

#[test]
fn html_without_visible_text_still_wins_over_plain() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nSubject: img\nMIME-Version: 1.0\n\
         Content-Type: multipart/alternative; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain\n\nFallback words\n\
         --B\nContent-Type: text/html\n\n<img src=\"cid:logo\">\n\
         --B--\n",
    );
    let e = parse_eml(&p).unwrap();
    assert!(e.html_body.contains("cid:logo"), "{}", e.html_body);
    assert!(e.body_html().contains("cid:logo"));
}

#[test]
fn multibyte_charsets_are_decoded() {
    // Byte sequences and expected text match mail-parser's charset fixtures.
    let cases: &[(&str, &[u8], &str)] = &[
        (
            "gb2312",
            b"\xc4\xe3\xba\xc3\xa3\xac\xca\xc0\xbd\xe7",
            "\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}",
        ),
        (
            "gbk",
            b"\xc4\xe3\xba\xc3\xa3\xac\xca\xc0\xbd\xe7",
            "\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}",
        ),
        (
            "gb18030",
            b"\xc4\xe3\xba\xc3\xa3\xac\xca\xc0\xbd\xe7",
            "\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}",
        ),
        (
            "shift_jis",
            b"\x83n\x83\x8D\x81[\x81E\x83\x8F\x81[\x83\x8B\x83h",
            "\u{30cf}\u{30ed}\u{30fc}\u{30fb}\u{30ef}\u{30fc}\u{30eb}\u{30c9}",
        ),
        (
            "big5",
            b"\xa7A\xa6n\xa1A\xa5@\xac\xc9",
            "\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}",
        ),
        (
            "iso-2022-jp",
            b"\x1b$B%O%m!<!&%o!<%k%I\x1b(B",
            "\u{30cf}\u{30ed}\u{30fc}\u{30fb}\u{30ef}\u{30fc}\u{30eb}\u{30c9}",
        ),
        ("iso-8859-1", b"\xe1\xe9\xed\xf3\xfa", "áéíóú"),
        (
            "windows-1252",
            b"\xa1El \xf1and\xfa comi\xf3 \xf1oquis!",
            "¡El ñandú comió ñoquis!",
        ),
        (
            "koi8-r",
            b"\xf0\xd2\xc9\xd7\xc5\xd4, \xcd\xc9\xd2",
            "Привет, мир",
        ),
    ];
    for (charset, body, expected) in cases {
        let text = parse_eml_bytes(&plain_charset_message(charset, body)).text_body;
        assert_eq!(text.trim(), *expected, "{charset}: {text:?}");
        assert!(!text.contains('\u{FFFD}'), "{charset}: {text:?}");
    }

    let html = parse_eml_bytes(&html_charset_message(
        "gb18030",
        b"\xc4\xe3\xba\xc3\xa3\xac\xca\xc0\xbd\xe7",
    ))
    .html_body;
    assert!(
        html.contains("\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}"),
        "{html:?}"
    );
}

fn plain_charset_message(charset: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "From: a@example.com\r\nSubject: charset\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset={charset}\r\n\
         Content-Transfer-Encoding: 8bit\r\n\r\n"
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

fn html_charset_message(charset: &str, inner: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "From: a@example.com\r\nSubject: charset\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/html; charset={charset}\r\n\
         Content-Transfer-Encoding: 8bit\r\n\r\n<p>"
    )
    .into_bytes();
    raw.extend_from_slice(inner);
    raw.extend_from_slice(b"</p>");
    raw
}

#[test]
fn extra_headers_bcc_reply_to_message_id() {
    let (_d, p) = write_eml(
        "m.eml",
        "From: a@example.com\nTo: b@example.com\nBcc: c@example.com\n\
         Reply-To: r@example.com\nMessage-ID: <abc@example.com>\nSubject: h\n\nx\n",
    );
    let e = parse_eml(&p).unwrap();
    assert_eq!(e.bcc, "c@example.com");
    assert_eq!(e.reply_to, "r@example.com");
    assert_eq!(e.message_id, "<abc@example.com>");
}
