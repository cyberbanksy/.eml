use doteml::html::build_html;
use doteml::{Attachment, ParsedEmail};

fn html(e: &ParsedEmail) -> String {
    build_html(e, false)
}

#[test]
fn contains_subject() {
    assert!(
        html(&ParsedEmail {
            subject: "Test Subject".into(),
            ..Default::default()
        })
        .contains("Test Subject")
    );
}

#[test]
fn contains_from() {
    assert!(
        html(&ParsedEmail {
            from: "sender@example.com".into(),
            ..Default::default()
        })
        .contains("sender@example.com")
    );
}

#[test]
fn escapes_html() {
    let h = html(&ParsedEmail {
        subject: "<script>alert('xss')</script>".into(),
        ..Default::default()
    });
    assert!(!h.contains("<script>"));
    assert!(h.contains("&lt;script&gt;"));
}

#[test]
fn cc_row_present() {
    let h = html(&ParsedEmail {
        cc: "cc@example.com".into(),
        ..Default::default()
    });
    assert!(h.contains("cc@example.com"));
    assert!(h.contains("Cc"));
}

#[test]
fn cc_row_absent() {
    assert!(!html(&ParsedEmail::default()).contains("Cc"));
}

#[test]
fn body_included() {
    let e = ParsedEmail {
        html_body: "<p>Hello world</p>".into(),
        ..Default::default()
    };
    assert!(doteml::html::body_document(&e).contains("<p>Hello world</p>"));
    assert!(html(&e).contains("&lt;p&gt;Hello world&lt;/p&gt;"));
}

#[test]
fn cid_exact_match() {
    let e = ParsedEmail {
        html_body: r#"<img src="cid:a"><img src="CID:ab">"#.into(),
        attachments: vec![
            Attachment {
                filename: "a.png".into(),
                content_type: "image/png".into(),
                data: b"A".to_vec(),
                content_id: Some("a".into()),
                display_size: None,
            },
            Attachment {
                filename: "ab.png".into(),
                content_type: "image/png".into(),
                data: b"B".to_vec(),
                content_id: Some("ab".into()),
                display_size: None,
            },
        ],
        ..Default::default()
    };
    let h = doteml::html::body_document(&e);
    assert!(h.contains(r#"src="data:image/png;base64,QQ==""#));
    assert!(h.contains(r#"src="data:image/png;base64,Qg==""#));
    assert!(!h.to_lowercase().contains("cid:"));
}

/// A `<link>` cannot load anything under the page policy, and its prefetch
/// hints are outside that policy, so none reaches the page.
#[test]
fn strips_link_tags_and_turns_dns_prefetch_off() {
    let e = ParsedEmail {
        html_body: concat!(
            r#"<link rel="dns-prefetch" href="//id123.tracker.example">"#,
            r#"<LINK REL=preconnect HREF=https://id123.tracker.example>"#,
            r#"<link rel="stylesheet" href="https://cdn.example/site.css">"#,
            r#"<p>kept <a href="https://example.com/">a link</a></p>"#
        )
        .into(),
        ..Default::default()
    };
    let h = build_html(&e, false);
    assert!(!h.contains("tracker.example"), "{h}");
    assert!(!h.contains("site.css"), "{h}");
    assert!(h.contains("kept"), "{h}");
    assert!(h.contains("https://example.com/"), "{h}");
    assert!(
        h.contains(r#"<meta http-equiv="x-dns-prefetch-control" content="off">"#),
        "{h}"
    );
}

#[test]
fn strips_meta_refresh_and_base() {
    let h = html(&ParsedEmail {
        html_body: r#"<meta http-equiv="refresh" content="0;url=https://evil.test"><base href="https://evil.test/"><p>ok</p>"#.into(),
        ..Default::default()
    });
    assert!(!h.contains("refresh"));
    assert!(!h.contains("<base"));
}

#[test]
fn csp_blocks_remote_by_default() {
    assert!(build_html(&ParsedEmail::default(), false).contains("img-src data:;"));
    assert!(build_html(&ParsedEmail::default(), true).contains("https:"));
}

#[test]
fn metadata_rows() {
    let e = ParsedEmail {
        message_id: "<id@example.com>".into(),
        reply_to: "r@example.com".into(),
        attachments: vec![Attachment {
            filename: "doc.pdf".into(),
            content_type: "application/pdf".into(),
            data: b"12345".to_vec(),
            content_id: None,
            display_size: None,
        }],
        ..Default::default()
    };
    let h = html(&e);
    assert!(h.contains("&lt;id@example.com&gt;"));
    assert!(h.contains("r@example.com"));
    assert!(h.contains("doc.pdf (5 bytes)"));
}

#[test]
fn content_type_injection_is_escaped() {
    let e = ParsedEmail {
        html_body: r#"<img src="cid:a">"#.into(),
        attachments: vec![Attachment {
            filename: "a.png".into(),
            content_type: r#"image/png" onerror="x" data-z="#.into(),
            data: b"A".to_vec(),
            content_id: Some("a".into()),
            display_size: None,
        }],
        ..Default::default()
    };
    let h = doteml::html::body_document(&e);
    assert!(!h.contains(r#"" onerror="#), "{h}");
    assert!(
        h.contains("data:application/octet-stream;base64,QQ=="),
        "{h}"
    );
}

#[test]
fn bidi_controls_stripped_from_headers() {
    let e = ParsedEmail {
        from: "bank\u{202E}moc.live <a@b>".into(),
        ..Default::default()
    };
    let h = html(&e);
    assert!(!h.contains('\u{202E}'));
    assert!(h.contains("bankmoc.live"));
}

#[test]
fn huge_inline_image_not_embedded() {
    let e = ParsedEmail {
        html_body: r#"<img src="cid:big">"#.into(),
        attachments: vec![Attachment {
            filename: "big.png".into(),
            content_type: "image/png".into(),
            data: vec![0; doteml::html::MAX_INLINE_IMAGE_BYTES + 1],
            content_id: Some("big".into()),
            display_size: None,
        }],
        ..Default::default()
    };
    let h = doteml::html::body_document(&e);
    assert!(h.contains("cid:big"));
    assert!(h.len() < 1000);
}

#[test]
fn body_is_isolated_in_a_frame() {
    let e = ParsedEmail {
        html_body: "<p>hi</p><style>#doteml-hdr{display:none}</style>".into(),
        ..Default::default()
    };
    let h = html(&e);
    assert!(h.contains(r#"<iframe id="doteml-body""#));
    assert!(h.contains(r#"sandbox="allow-same-origin""#));
    // The message's own CSS lives inside the escaped srcdoc, not in the page.
    assert!(!h.contains("<style>#doteml-hdr{display:none}</style>"));
    assert!(h.contains("&lt;style&gt;#doteml-hdr{display:none}&lt;/style&gt;"));
}

#[test]
fn finds_remote_content() {
    let remote = |body: &str| {
        let raw = format!("From: a@example.com\nSubject: x\nContent-Type: text/html\n\n{body}");
        doteml::html::has_remote_content(&doteml::parser::parse_eml_bytes(raw.as_bytes()))
    };
    assert!(remote(
        r#"<img src="https://sign.example.com/static/logo.png">"#
    ));
    assert!(remote(r#"<img alt="" SRC = 'http://x.example/a.gif'>"#));
    assert!(remote(r#"<td background="//cdn.example/bg.png">"#));
    assert!(remote(
        r#"<div style="background:url( 'https://x.example/a.png')">"#
    ));
    assert!(remote(
        r#"<style>@import "https://x.example/a.css";</style>"#
    ));
    assert!(remote(
        r#"<link rel="stylesheet" href="https://cdn.example/a.css">"#
    ));
    assert!(remote(
        r#"<link href='//cdn.example/a.css' rel="stylesheet">"#
    ));
    assert!(remote(r#"<image href="https://cdn.example/a.png"/>"#));
    assert!(remote(r#"<use href="https://cdn.example/a.svg#x"/>"#));
    assert!(remote(
        r#"<object data="https://cdn.example/a.pdf"></object>"#
    ));
    assert!(remote(r#"<object data = '//cdn.example/a.pdf'></object>"#));
    assert!(!remote(
        r#"<img src="cid:logo@x"><img src="data:image/png;base64,AAAA">"#
    ));
    assert!(!remote(
        r#"<a href="https://example.com">a link is not loaded</a>"#
    ));
    assert!(!remote("<p>see https://example.com/a.png</p>"));
}
