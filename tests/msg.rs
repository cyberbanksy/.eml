mod common;

use common::msg::{Att, MsgSpec, Person, build_msg, filetime_2024, uncompressed_rtf};
use doteml::html::build_html;
use doteml::parse_msg_bytes;
use doteml::{ConvertOptions, Format, convert};

fn person(name: &str, email: &str) -> Person {
    Person {
        name: name.into(),
        email: email.into(),
    }
}

fn sample() -> MsgSpec {
    MsgSpec {
        subject: "Quarterly notes".into(),
        from_name: "Ada Lovelace".into(),
        from_email: "ada@example.com".into(),
        to: vec![person("Bob", "bob@example.com")],
        cc: vec![person("Cara", "cara@example.com")],
        bcc: vec![person("Dee", "dee@example.com")],
        date: Some(filetime_2024()),
        message_id: "msg-1@example.com".into(),
        html: Some(b"<p>Hello <b>team</b></p>".to_vec()),
        plain: Some("Hello team".into()),
        ..Default::default()
    }
}

#[test]
fn headers_html_and_message_id() {
    let msg = parse_msg_bytes(&build_msg(&sample()));
    assert_eq!(msg.subject, "Quarterly notes");
    assert_eq!(msg.from, "Ada Lovelace <ada@example.com>");
    assert_eq!(msg.to, "Bob <bob@example.com>");
    assert_eq!(msg.cc, "Cara <cara@example.com>");
    assert_eq!(msg.bcc, "Dee <dee@example.com>");
    assert_eq!(msg.date, "Mon, 01 Jan 2024 12:00:00 +0000");
    assert_eq!(msg.message_id, "<msg-1@example.com>");
    assert!(msg.html_body.contains("<b>team</b>"));
    assert!(msg.body_html().contains("<b>team</b>"));
    assert_eq!(msg.date_parts.unwrap().year, 2024);
}

#[test]
fn plain_body_when_there_is_no_html() {
    let spec = MsgSpec {
        subject: "Plain".into(),
        plain: Some("just text".into()),
        html: None,
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert!(msg.html_body.is_empty());
    assert!(msg.text_body.contains("just text"));
    assert!(msg.body_html().contains("<pre"));
    assert!(msg.body_html().contains("just text"));
}

#[test]
fn string8_codepage_subject_and_prefix() {
    // "Привет" in windows-1251.
    let spec = MsgSpec {
        subject_string8: Some(vec![0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]),
        codepage: 1251,
        subject_prefix: None,
        ..sample()
    };
    assert_eq!(parse_msg_bytes(&build_msg(&spec)).subject, "Привет");

    let spec = MsgSpec {
        subject: "Hello".into(),
        subject_prefix: Some("RE: ".into()),
        ..sample()
    };
    assert_eq!(parse_msg_bytes(&build_msg(&spec)).subject, "Hello");
}

#[test]
fn html_meta_charset_overrides_codepage() {
    let html = b"<meta charset=\"utf-8\">caf\xc3\xa9";
    let spec = MsgSpec {
        html: Some(html.to_vec()),
        codepage: 1252,
        plain: None,
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert!(msg.html_body.contains("café"), "{}", msg.html_body);
}

#[test]
fn inline_image_and_listed_attachment() {
    let spec = MsgSpec {
        html: Some(br#"<img src="cid:logo"><p>body</p>"#.to_vec()),
        attachments: vec![
            Att {
                filename: "logo.png".into(),
                mime: "image/png".into(),
                data: b"PNGDATA".to_vec(),
                content_id: Some("logo".into()),
                ..Default::default()
            },
            Att {
                filename: "notes.pdf".into(),
                mime: "application/pdf".into(),
                data: b"PDF".to_vec(),
                ..Default::default()
            },
        ],
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    let page = build_html(&msg, false);
    assert!(page.contains("data:image/png;base64,"), "{page}");
    assert!(!page.to_lowercase().contains("cid:logo"), "{page}");
    assert!(page.contains("notes.pdf (3 bytes)"), "{page}");
    assert!(!page.contains("logo.png ("), "{page}");
}

#[test]
fn rtf_html_and_text_fallback() {
    let html_rtf = uncompressed_rtf(
        "{\\rtf1\\ansi\\ansicpg1252\\fromhtml1{\\fonttbl{\\f0 Arial;}}\
         {\\*\\htmltag64 <p>}\\htmlrtf skip\\htmlrtf0 From RTF\
         {\\*\\htmltag72 </p>}}",
    );
    let spec = MsgSpec {
        html: None,
        plain: None,
        rtf_compressed: Some(html_rtf),
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert!(msg.html_body.contains("<p>"), "{}", msg.html_body);
    assert!(msg.html_body.contains("From RTF"), "{}", msg.html_body);
    assert!(!msg.html_body.contains("skip"), "{}", msg.html_body);
    assert!(!msg.html_body.contains("Arial"), "{}", msg.html_body);

    let text_rtf = uncompressed_rtf("{\\rtf1\\ansi\\pard Only text\\par}");
    let spec = MsgSpec {
        rtf_compressed: Some(text_rtf),
        ..spec
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert!(msg.html_body.is_empty(), "{}", msg.html_body);
    assert!(msg.text_body.contains("Only text"), "{}", msg.text_body);
}

#[test]
fn rtf_with_a_bad_checksum_is_dropped() {
    let mut rtf = uncompressed_rtf("{\\rtf1\\ansi\\pard secret}");
    // Claim LZFu compression but leave a CRC of zero so the check fails.
    rtf[8..12].copy_from_slice(&0x7546_5A4Cu32.to_le_bytes());
    let spec = MsgSpec {
        html: None,
        plain: None,
        rtf_compressed: Some(rtf),
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert!(msg.html_body.is_empty());
    assert!(!msg.text_body.contains("secret"), "{}", msg.text_body);
}

#[test]
fn embedded_message_is_listed() {
    let spec = MsgSpec {
        attachments: vec![Att {
            filename: String::new(),
            embedded: true,
            embedded_subject: "Inner note".into(),
            ..Default::default()
        }],
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    let listed: Vec<_> = msg
        .listed_attachments()
        .iter()
        .map(|a| (a.filename.clone(), a.display_len(), a.content_type.clone()))
        .collect();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].0, "Inner note.msg");
    assert!(listed[0].1 > 0, "{listed:?}");
    assert_eq!(listed[0].2, "application/vnd.ms-outlook");
}

#[test]
fn transport_headers_override_date_only() {
    let spec = MsgSpec {
        transport_headers: Some(
            "From: Other <other@example.com>\r\n\
             Reply-To: reply@example.com\r\n\
             Date: Sun, 01 Nov 2026 16:46:52 -0600\r\n\
             Subject: Header subject\r\n"
                .into(),
        ),
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert_eq!(msg.from, "Ada Lovelace <ada@example.com>");
    assert_eq!(msg.subject, "Quarterly notes");
    assert_eq!(msg.date, "Sun, 01 Nov 2026 16:46:52 -0600");
    assert_eq!(msg.reply_to, "reply@example.com");
}

#[test]
fn display_to_is_used_when_there_are_no_recipients() {
    let spec = MsgSpec {
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        display_to: "The whole team".into(),
        ..sample()
    };
    assert_eq!(parse_msg_bytes(&build_msg(&spec)).to, "The whole team");
}

#[test]
fn lowercase_property_names_still_parse() {
    let spec = MsgSpec {
        lowercase_names: true,
        ..sample()
    };
    let msg = parse_msg_bytes(&build_msg(&spec));
    assert_eq!(msg.subject, "Quarterly notes");
    assert!(msg.from.contains("ada@example.com"));
}

#[test]
fn unreadable_msg_does_not_panic() {
    let msg = parse_msg_bytes(b"not a compound file");
    assert!(msg.text_body.contains("could not be read"));
    let page = build_html(&msg, false);
    assert!(page.contains("could not be read"));
}

#[test]
fn convert_html_and_uppercase_extension() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Note.MSG");
    std::fs::write(&path, build_msg(&sample())).unwrap();
    let opts = ConvertOptions {
        format: Format::Html,
        ..Default::default()
    };
    let out = convert(&path, None, &opts, None).unwrap();
    assert_eq!(out.path, path.with_extension("html"));
    let html = std::fs::read_to_string(&out.path).unwrap();
    assert!(html.contains("Quarterly notes"), "{html}");
    assert!(html.contains("Ada Lovelace"), "{html}");
    assert!(html.contains("Hello"));
}

#[test]
fn msg_over_the_eml_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.msg");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(doteml::convert::MAX_EML_BYTES + 1).unwrap();
    let err = convert(&path, None, &ConvertOptions::default(), None).unwrap_err();
    assert!(matches!(err, doteml::Error::TooLarge { .. }), "{err}");
}

#[test]
fn remote_image_is_reported() {
    let spec = MsgSpec {
        html: Some(br#"<img src="https://example.com/a.png">"#.to_vec()),
        ..sample()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("remote.msg");
    std::fs::write(&path, build_msg(&spec)).unwrap();
    assert!(doteml::convert::has_remote_content(&path));
    let msg = parse_msg_bytes(&std::fs::read(&path).unwrap());
    let blocked = build_html(&msg, false);
    assert!(blocked.contains("img-src data:;"));
    assert!(blocked.contains("https://example.com/a.png"));
}

#[test]
fn pdf_embeds_the_original_msg_and_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.msg");
    let bytes = build_msg(&sample());
    std::fs::write(&path, &bytes).unwrap();
    let out = dir.path().join("note.pdf");
    convert(&path, Some(&out), &ConvertOptions::default(), None).unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    let (name, embedded) = doteml::verify::extract_embedded_eml(&doc)
        .unwrap()
        .expect("embedded source");
    assert_eq!(name, "note.msg");
    assert_eq!(embedded, bytes);

    let report = doteml::verify::verify_pdf(&out).unwrap();
    assert!(report.ok, "{report:?}");
    assert!(report.hash_matches);
    assert_eq!(report.embedded_file_name, "note.msg");
    let from = report
        .header_checks
        .iter()
        .find(|c| c.key == "EmailFrom")
        .unwrap();
    assert!(from.matches, "{from:?}");
    assert!(from.recorded.contains("ada@example.com"));
}

#[test]
fn converts_to_png_and_jpg() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.msg");
    std::fs::write(&path, build_msg(&sample())).unwrap();
    for (format, magic) in [
        (Format::Png, &b"\x89PNG"[..]),
        (Format::Jpg, &b"\xFF\xD8"[..]),
    ] {
        let out = dir.path().join(format!("note.{}", format.extension()));
        convert(
            &path,
            Some(&out),
            &ConvertOptions {
                format,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert!(
            bytes.starts_with(magic),
            "{format:?} {:?}",
            &bytes[..8.min(bytes.len())]
        );
    }
}

#[test]
fn extract_attachments_writes_msg_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.msg");
    let spec = MsgSpec {
        attachments: vec![Att {
            filename: "notes.txt".into(),
            mime: "text/plain".into(),
            data: b"hello attachment".to_vec(),
            ..Default::default()
        }],
        ..sample()
    };
    std::fs::write(&path, build_msg(&spec)).unwrap();
    let out = dir.path().join("note.html");
    let dest = dir.path().join("atts");
    let done = convert(
        &path,
        Some(&out),
        &ConvertOptions {
            format: Format::Html,
            extract_dir: Some(dest.clone()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(dest.join("notes.txt")).unwrap(),
        b"hello attachment"
    );
    assert!(done.attachments.iter().any(|p| p.ends_with("notes.txt")));
}

#[test]
fn cli_accepts_msg() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.msg");
    std::fs::write(&path, build_msg(&sample())).unwrap();
    let out = dir.path().join("out.html");
    assert_cmd::Command::cargo_bin("doteml")
        .unwrap()
        .arg(&path)
        .args(["-f", "html", "-o"])
        .arg(&out)
        .assert()
        .success()
        .stdout(predicates::str::contains("note.msg"));
    assert!(
        std::fs::read_to_string(out)
            .unwrap()
            .contains("Quarterly notes")
    );
}
