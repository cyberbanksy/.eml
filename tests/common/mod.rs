#![allow(dead_code)]

pub mod msg;

use std::path::{Path, PathBuf};

use tempfile::TempDir;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

pub fn legoland() -> PathBuf {
    fixtures().join("legoland.eml")
}

/// Write `raw` (with `\n` turned into `\r\n`) to `<tmp>/<name>`.
pub fn write_eml(name: &str, raw: &str) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, raw.replace('\n', "\r\n")).unwrap();
    (dir, path)
}

pub fn simple_eml() -> (TempDir, PathBuf) {
    write_eml(
        "simple.eml",
        "From: sender@example.com\nTo: recipient@example.com\nSubject: Test Email\n\
         Date: Mon, 1 Jan 2024 12:00:00 +0000\nMIME-Version: 1.0\n\
         Content-Type: text/html; charset=\"utf-8\"\n\n\
         <html><body><h1>Hello</h1><p>This is a test.</p></body></html>\n",
    )
}

pub fn plaintext_eml() -> (TempDir, PathBuf) {
    write_eml(
        "plain.eml",
        "From: alice@example.com\nTo: bob@example.com\nSubject: Plain text email\n\
         Date: Tue, 2 Jan 2024 09:30:00 +0000\nMIME-Version: 1.0\n\
         Content-Type: text/plain; charset=\"utf-8\"\n\n\
         Hello Bob,\n\nThis is a plain text email.\n\nBest,\nAlice\n",
    )
}

pub fn multipart_eml() -> (TempDir, PathBuf) {
    write_eml(
        "multipart.eml",
        "From: sender@example.com\nTo: recipient@example.com\nSubject: Multipart Email\n\
         Date: Wed, 3 Jan 2024 15:00:00 +0000\nMIME-Version: 1.0\n\
         Content-Type: multipart/alternative; boundary=\"B\"\n\n\
         --B\nContent-Type: text/plain; charset=\"us-ascii\"\n\nPlain text version\n\
         --B\nContent-Type: text/html; charset=\"us-ascii\"\n\n\
         <html><body><h1>HTML Version</h1><p>Rich content here.</p></body></html>\n\
         --B--\n",
    )
}

pub fn cc_eml() -> (TempDir, PathBuf) {
    write_eml(
        "cc.eml",
        "From: sender@example.com\nTo: recipient@example.com\n\
         Cc: cc1@example.com, cc2@example.com\nSubject: Email with CC\n\
         Date: Thu, 4 Jan 2024 10:00:00 +0000\nMIME-Version: 1.0\n\
         Content-Type: text/html; charset=\"utf-8\"\n\n<html><body><p>CC test</p></body></html>\n",
    )
}

pub fn encoded_subject_eml() -> (TempDir, PathBuf) {
    write_eml(
        "encoded.eml",
        "From: sender@example.com\nTo: recipient@example.com\n\
         Subject: =?UTF-8?B?SGVsbG8g8J+RiyBXb3JsZA==?=\n\
         Date: Fri, 5 Jan 2024 08:00:00 +0000\nMIME-Version: 1.0\n\
         Content-Type: text/html; charset=\"utf-8\"\n\n<html><body><p>Encoded subject test</p></body></html>\n",
    )
}

/// An email about 70,000 px tall: past JPEG's 65,535 px height limit.
pub fn tall_eml() -> (TempDir, PathBuf) {
    write_eml(
        "tall.eml",
        "From: sender@example.com\nSubject: Tall\nContent-Type: text/html\n\n\
         <html><body><div style=\"height:70000px\">tall</div></body></html>\n",
    )
}

/// A plain-text email of 240 numbered lines, long enough for four or five PDF pages.
/// Each line holds a token `L001x` ... `L240x` with no spaces, so a test can count it.
pub fn long_eml() -> (TempDir, PathBuf) {
    let lines: String = (1..=240)
        .map(|i| format!("L{i:03}x The quick brown fox jumps over the lazy dog.\n"))
        .collect();
    write_eml(
        "long.eml",
        &format!(
            "From: sender@example.com\nTo: recipient@example.com\nSubject: Long\n\
             Date: Mon, 1 Jan 2024 12:00:00 +0000\nMIME-Version: 1.0\n\
             Content-Type: text/plain; charset=\"utf-8\"\n\n{lines}"
        ),
    )
}

/// Checks a PDF of [`long_eml`]: the body starts on page 1, under the header, and
/// no line was cut at a page break. A browser that slices content across pages draws
/// the cut line on both pages, so its token shows up twice in the text.
pub fn assert_long_eml_pdf(path: &Path) {
    let doc = lopdf::Document::load(path).unwrap();
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    assert!(
        pages.len() > 1,
        "expected several pages, got {}",
        pages.len()
    );
    let first = doc.extract_text(&pages[..1]).unwrap_or_default();
    assert!(
        first.contains("L001x"),
        "page 1 has no body text: {first:?}"
    );
    let all = doc.extract_text(&pages).unwrap_or_default();
    for i in 1..=240 {
        let token = format!("L{i:03}x");
        let n = all.matches(&token).count();
        assert_eq!(n, 1, "{token} appears {n} times (cut at a page break?)");
    }
}

/// A security-test email with the given HTML body.
pub fn security_eml(body: &str) -> (TempDir, PathBuf) {
    write_eml(
        "sec.eml",
        &format!(
            "From: a@example.com\nTo: b@example.com\nSubject: Security\n\
             Date: Mon, 1 Jan 2024 12:00:00 +0000\nMessage-ID: <sec@example.com>\n\
             Content-Type: text/html; charset=\"utf-8\"\n\n{body}"
        ),
    )
}

fn pdf_number(object: &lopdf::Object) -> f64 {
    match object {
        lopdf::Object::Integer(i) => *i as f64,
        lopdf::Object::Real(r) => *r,
        other => panic!("expected a number, got {other:?}"),
    }
}

fn deref<'a>(doc: &'a lopdf::Document, object: &'a lopdf::Object) -> &'a lopdf::Object {
    match object {
        lopdf::Object::Reference(id) => doc.get_object(*id).expect("page object"),
        other => other,
    }
}

/// Width and height of the first page's media box, in PDF points.
pub fn pdf_media_box(path: &Path) -> (f64, f64) {
    let doc = lopdf::Document::load(path).unwrap();
    let mut id = *doc.get_pages().values().next().expect("pdf has no pages");
    for _ in 0..8 {
        let dict = doc.get_dictionary(id).unwrap();
        if let Ok(object) = dict.get(b"MediaBox") {
            let arr = deref(&doc, object).as_array().expect("MediaBox");
            return (pdf_number(&arr[2]), pdf_number(&arr[3]));
        }
        id = dict.get(b"Parent").unwrap().as_reference().unwrap();
    }
    panic!("no MediaBox");
}

/// All text in a PDF, page by page.
pub fn pdf_text(path: &Path) -> String {
    let doc = lopdf::Document::load(path).unwrap();
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    doc.extract_text(&pages).unwrap_or_default()
}

/// The PDF Info dictionary as decoded strings.
pub fn pdf_info(path: &Path) -> std::collections::BTreeMap<String, String> {
    let doc = lopdf::Document::load(path).unwrap();
    let id = doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
    doc.get_dictionary(id)
        .unwrap()
        .iter()
        .filter_map(|(k, v)| {
            let v = match v {
                lopdf::Object::Integer(i) => Some(i.to_string()),
                other => doteml::pdfmeta::pdf_text_decode(other),
            }?;
            Some((String::from_utf8_lossy(k).into_owned(), v))
        })
        .collect()
}

/// Decoded RGBA pixels of a PNG: (width, height, bytes).
pub fn png_pixels(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => bytes
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => panic!("unexpected PNG color type {other:?}"),
    };
    (info.width, info.height, rgba)
}

/// PNG height from the IHDR chunk, without decoding.
pub fn png_height(path: &Path) -> u32 {
    let b = std::fs::read(path).unwrap();
    u32::from_be_bytes([b[20], b[21], b[22], b[23]])
}

/// Does any pixel in rows `from..to` look pure red?
pub fn has_red(px: &(u32, u32, Vec<u8>), from: u32, to: u32) -> bool {
    let (w, h, data) = px;
    (from..to.min(*h)).any(|y| {
        (0..*w).any(|x| {
            let i = ((y * w + x) * 4) as usize;
            data[i] > 200 && data[i + 1] < 60 && data[i + 2] < 60
        })
    })
}

/// A one-page PDF with an embedded file named `name` (the name is not sanitized).
pub fn pdf_with_embedded(path: &Path, name: &str, bytes: &[u8]) {
    use lopdf::{Dictionary, Document, Object, Stream};

    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set("Parent", Object::Reference(pages_id));
    page.set(
        "MediaBox",
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Integer(200),
            Object::Integer(200),
        ]),
    );
    let page_id = doc.add_object(Object::Dictionary(page));
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
    pages.set("Count", Object::Integer(1));
    doc.set_object(pages_id, Object::Dictionary(pages));

    let mut stream_dict = Dictionary::new();
    stream_dict.set("Type", Object::Name(b"EmbeddedFile".to_vec()));
    stream_dict.set("Subtype", Object::Name(b"message/rfc822".to_vec()));
    let stream_id = doc.add_object(Stream::new(stream_dict, bytes.to_vec()));

    let mut ef = Dictionary::new();
    ef.set("F", Object::Reference(stream_id));
    let mut spec = Dictionary::new();
    spec.set("Type", Object::Name(b"Filespec".to_vec()));
    spec.set("F", Object::string_literal(name));
    spec.set("UF", Object::string_literal(name));
    spec.set("AFRelationship", Object::Name(b"Source".to_vec()));
    spec.set("EF", Object::Dictionary(ef));
    let spec_id = doc.add_object(spec);

    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    let mut tree = Dictionary::new();
    tree.set(
        "Names",
        Object::Array(vec![
            Object::string_literal(name),
            Object::Reference(spec_id),
        ]),
    );
    let mut names = Dictionary::new();
    names.set("EmbeddedFiles", Object::Dictionary(tree));
    catalog.set("Names", Object::Dictionary(names));
    let catalog_id = doc.add_object(Object::Dictionary(catalog));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    doc.save(path).unwrap();
}

/// A body that tries to paint a fake From line over doteml's header.
/// Markup the Chrome and Firefox renderers must not carry out of the body frame: a
/// cloneable declarative shadow root holding text and a frame of its own. Also a
/// `noscript` fallback, which must still show (it did in the frame).
pub const INERT_MARKUP: &str = r#"<p>VISIBLE-TEXT</p>
<div><template shadowrootmode="open" shadowrootclonable><p>SHADOW-TEXT</p>
<iframe srcdoc="<p>FRAMED-TEXT</p>"></iframe></template></div>
<noscript><p>FALLBACK-TEXT</p></noscript>"#;

/// Asserts what a PDF of [`INERT_MARKUP`] shows.
pub fn assert_inert_markup_pdf(path: &Path) {
    let text = pdf_text(path);
    assert!(text.contains("VISIBLE-TEXT"), "body missing: {text:?}");
    assert!(text.contains("FALLBACK-TEXT"), "noscript hidden: {text:?}");
    assert!(
        !text.contains("SHADOW-TEXT"),
        "shadow root copied: {text:?}"
    );
    assert!(
        !text.contains("FRAMED-TEXT"),
        "nested frame copied: {text:?}"
    );
}

/// Asserts that prefixed tags, which Outlook writes in nearly every paragraph
/// (`<o:p>`, `<st1:place>`), draw exactly like the unknown inline elements they are.
/// Copied by their part after the colon they would become paragraphs.
pub fn assert_prefixed_tags_stay_inline(opts: &doteml::ConvertOptions) {
    let prefixed = "<p>Row one<o:p></o:p></p><p><o:p>&nbsp;</o:p></p>".repeat(8)
        + "<p>Meet at <st1:place>Wichita</st1:place>, <x:div>then</x:div> leave</p>";
    let plain = "<p>Row one<span></span></p><p><span>&nbsp;</span></p>".repeat(8)
        + "<p>Meet at <span>Wichita</span>, <span>then</span> leave</p>";
    let render = |body: &str| {
        let (d, p) = security_eml(body);
        let out = d.path().join("o.png");
        doteml::convert(&p, Some(&out), opts, None).unwrap();
        png_pixels(&out)
    };
    let (a, b) = (render(&prefixed), render(&plain));
    assert_eq!((a.0, a.1), (b.0, b.1), "image size changed");
    // Firefox on Windows smooths letter edges slightly differently from one run to the
    // next, by up to 35 of 255 for the very same email. Text that moved differs by far more.
    let max = a.2.iter().zip(&b.2).map(|(x, y)| x.abs_diff(*y)).max();
    assert!(max < Some(64), "pixels changed by up to {max:?}");
}

/// Asserts that a blocked element cannot get out of the body frame under a prefix, in
/// HTML or in SVG: no frame is drawn, and no `preconnect` hint reaches the network.
pub fn assert_prefixed_elements_stay_inert(opts: &doteml::ConvertOptions) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (d, p) = security_eml(&format!(
        r#"<p>VISIBLE-TEXT</p>
<x:link rel="preconnect" href="{url}"></x:link>
<x:iframe srcdoc="<p>FRAMED-TEXT</p>" width="300" height="100"></x:iframe>
<x:meta http-equiv="refresh" content="0;url=data:text/html,HIJACKED"></x:meta>
<svg width="300" height="50"><x:text x="5" y="20">SVG-TEXT</x:text></svg>"#
    ));
    let out = d.path().join("o.pdf");
    doteml::convert(&p, Some(&out), opts, None).unwrap();
    let text = pdf_text(&out);
    assert!(text.contains("VISIBLE-TEXT"), "body missing: {text:?}");
    for bad in ["FRAMED-TEXT", "HIJACKED", "SVG-TEXT"] {
        assert!(!text.contains(bad), "{bad} drawn: {text:?}");
    }
    // The system completes a connection before anyone accepts it, so one made during
    // the render is waiting here.
    assert!(listener.accept().is_err(), "the browser connected out");
}

/// [`long_eml`] as HTML, after addresses in angle brackets that nobody escaped. An
/// HTML parser reads them as tags with names no script can pass to `createElementNS`.
pub fn long_eml_with_odd_tags() -> (TempDir, PathBuf) {
    let lines: String = (1..=240)
        .map(|i| format!("L{i:03}x The quick brown fox jumps over the lazy dog.<br>\n"))
        .collect();
    security_eml(&format!(
        "<p>See <https://example.com/x> or <bob@example.com> or <a\"b></p>\n{lines}"
    ))
}

/// Rules a message can only write once its body is in a shadow tree (Chrome and
/// Firefox): `:host` with `!important`, which beats the page's own `!important`,
/// pinning the body's box to the top of the page over the header. Only doteml's
/// paint containment on the box around it keeps that below the header.
pub const HOST_ATTACK: &str = r#"<style>:host{position:fixed!important;top:0!important;
left:0!important;width:100%!important;height:600px!important;background:#ff0000!important;
z-index:2147483647!important;contain:none!important;overflow:visible!important}</style>
<div style="position:fixed;top:0;left:0;width:100%;height:600px;background:#ff0000">
From attacker@evil.com (SPOOFED)</div><p>real body</p>"#;

/// Asserts that rendering `attack` leaves the first `rows` pixel rows of a PNG (the
/// header) identical to a harmless email's, with no red in them.
pub fn assert_header_untouched(opts: &doteml::ConvertOptions, attack: &str, rows: usize) {
    let (d1, benign) = security_eml("<p>real body</p>");
    let (d2, bad) = security_eml(attack);
    let a = d1.path().join("a.png");
    let b = d2.path().join("b.png");
    doteml::convert(&benign, Some(&a), opts, None).unwrap();
    doteml::convert(&bad, Some(&b), opts, None).unwrap();
    let (pa, pb) = (png_pixels(&a), png_pixels(&b));
    assert_eq!(pa.0, pb.0);
    let row_bytes = (pa.0 * 4) as usize;
    assert_eq!(
        &pa.2[..row_bytes * rows],
        &pb.2[..row_bytes * rows],
        "header pixels changed"
    );
    assert!(!has_red(&pb, 0, rows as u32), "red reached the header");
}

pub const OVERLAY_ATTACK: &str = r#"<style>#doteml-hdr{display:none}html,body{margin-top:-600px}</style>
<div style="position:fixed;top:0;left:0;width:100%;height:600px;background:#ff0000;z-index:2147483647">
From attacker@evil.com (SPOOFED)</div><p>real body</p>"#;
