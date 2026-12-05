mod common;

use common::*;
use doteml::pdfmeta::sha256_hex;
use doteml::verify::extract_embedded_eml;
use doteml::{ConvertOptions, convert};

#[test]
fn embeds_eml_and_hash() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("legoland.pdf");
    convert(&legoland(), Some(&out), &ConvertOptions::default(), None).unwrap();
    let original = std::fs::read(legoland()).unwrap();

    let doc = lopdf::Document::load(&out).unwrap();
    let (name, bytes) = extract_embedded_eml(&doc).unwrap().expect("embedded eml");
    assert_eq!(name, "legoland.eml");
    assert_eq!(bytes, original);

    let info = pdf_info(&out);
    assert_eq!(info["EmlSHA256"], sha256_hex(&original));
    assert_eq!(info["EmlSize"], original.len().to_string());
}

#[test]
fn metadata_rewrite_replaces_pdf_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("out.pdf");
    pdf_with_embedded(&pdf, "seed.eml", b"seed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&pdf, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    let source = b"From: a@example.com\r\nSubject: s\r\n\r\nhello\r\n";
    doteml::pdfmeta::write_pdf_metadata(
        &pdf,
        &doteml::ParsedEmail::default(),
        doteml::pdfmeta::EmlSource {
            bytes: source,
            file_name: "message.eml",
        },
    )
    .unwrap();

    assert!(pdf.is_file(), "rewrite removed the PDF");
    assert!(!pdf.with_extension("pdf.tmp").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&pdf).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let doc = lopdf::Document::load(&pdf).unwrap();
    let (name, bytes) = extract_embedded_eml(&doc).unwrap().expect("embedded");
    assert_eq!(name, "message.eml");
    assert_eq!(bytes, source);
}

#[test]
fn utf16_strings_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("legoland.pdf");
    convert(&legoland(), Some(&out), &ConvertOptions::default(), None).unwrap();
    let info = pdf_info(&out);
    assert!(info["Title"].contains('🚨'), "{}", info["Title"]);
    assert!(
        info["Author"].starts_with("LEGOLAND®"),
        "{}",
        info["Author"]
    );
}
