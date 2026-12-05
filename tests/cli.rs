mod common;

use assert_cmd::Command;
use common::*;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;

/// Every CLI run is bounded so a hung renderer fails the test instead of the CI job.
fn bin(name: &str) -> Command {
    let mut cmd = Command::cargo_bin(name).unwrap();
    cmd.timeout(std::time::Duration::from_secs(120));
    cmd
}

fn doteml() -> Command {
    bin("doteml")
}

#[test]
fn cli_convert() {
    let (d, p) = simple_eml();
    let out = d.path().join("cli_out.pdf");
    doteml().arg(&p).arg("-o").arg(&out).assert().success();
    assert!(out.exists());
}

#[test]
fn cli_version() {
    doteml()
        .arg("--version")
        .assert()
        .success()
        .stdout(contains("doteml"));
}

#[test]
fn cli_jpg() {
    let (d, p) = simple_eml();
    let out = d.path().join("cli_out.jpg");
    doteml()
        .arg(&p)
        .args(["-f", "jpg", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn cli_png_format() {
    let (d, p) = simple_eml();
    let out = d.path().join("cli_out.png");
    doteml()
        .arg(&p)
        .args(["-f", "png", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn cli_html_format() {
    let (d, p) = simple_eml();
    let out = d.path().join("cli_out.html");
    doteml()
        .arg(&p)
        .args(["-f", "html", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn options_before_files() {
    let (d, p) = simple_eml();
    let out = d.path().join("first.png");
    doteml()
        .args(["-f", "png", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success();
    assert_eq!(&std::fs::read(&out).unwrap()[..4], b"\x89PNG");
}

#[test]
fn batch_continues_after_failure() {
    let (d, p) = simple_eml();
    let bad = d.path().join("bad.txt");
    std::fs::write(&bad, "nope").unwrap();
    doteml()
        .args(["-f", "html"])
        .arg(&bad)
        .arg(&p)
        .assert()
        .code(1);
    assert!(p.with_extension("html").exists());
}

#[test]
fn quality_out_of_range_is_usage_error() {
    let (_d, p) = simple_eml();
    doteml().args(["-q", "0"]).arg(&p).assert().code(2);
}

#[test]
fn output_with_many_files_is_usage_error() {
    let (d, p) = simple_eml();
    doteml()
        .arg("-o")
        .arg(d.path().join("x.pdf"))
        .arg(&p)
        .arg(&p)
        .assert()
        .code(2);
}

#[test]
fn doctor_ok() {
    doteml()
        .args(["doctor", "--backend", "chrome"])
        .assert()
        .success()
        .stdout(contains("OK"));
}

#[test]
fn doctor_reports_missing_browser() {
    doteml()
        .args(["doctor", "--backend", "chrome"])
        .env("DOTEML_BROWSER", "nope/chrome")
        .assert()
        .code(1)
        .stderr(contains("missing file"));
}

#[test]
fn webkit_backend_unavailable_off_macos() {
    if cfg!(target_os = "macos") {
        return;
    }
    doteml()
        .args(["doctor", "--backend", "webkit"])
        .assert()
        .code(1)
        .stderr(contains("only available on macOS"));
}

#[test]
fn verify_cli_reports_verified() {
    let d = tempfile::tempdir().unwrap();
    let pdf = d.path().join("legoland.pdf");
    doteml()
        .arg(legoland())
        .arg("-o")
        .arg(&pdf)
        .assert()
        .success();
    doteml()
        .arg("verify")
        .arg(&pdf)
        .assert()
        .success()
        .stdout(contains("VERIFIED"));
    let extracted = d.path().join("back.eml");
    doteml()
        .args(["verify", "--json", "--extract"])
        .arg(&extracted)
        .arg(&pdf)
        .assert()
        .success()
        .stdout(contains("\"ok\": true"));
    assert_eq!(
        std::fs::read(extracted).unwrap(),
        std::fs::read(legoland()).unwrap()
    );
}

#[test]
fn verify_cli_rejects_foreign_pdf() {
    let (d, p) = simple_eml();
    let pdf = d.path().join("x.pdf");
    doteml().arg(&p).arg("-o").arg(&pdf).assert().success();
    let mut doc = lopdf::Document::load(&pdf).unwrap();
    doc.catalog_mut().unwrap().remove(b"Names");
    doc.save(&pdf).unwrap();
    doteml()
        .arg("verify")
        .arg(&pdf)
        .assert()
        .code(2)
        .stderr(contains("no embedded email"));
}

#[test]
fn eml2pdf_entrypoint() {
    let (d, p) = simple_eml();
    let out = d.path().join("ep.pdf");
    bin("eml2pdf")
        .arg(&p)
        .arg("-o")
        .arg(&out)
        .assert()
        .success();
    assert_eq!(&std::fs::read(&out).unwrap()[..5], b"%PDF-");
}

#[test]
fn eml2png_entrypoint() {
    let (d, p) = simple_eml();
    let out = d.path().join("ep.png");
    bin("eml2png")
        .arg(&p)
        .arg("-o")
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn eml2jpg_entrypoint() {
    let (d, p) = simple_eml();
    let out = d.path().join("ep.jpg");
    bin("eml2jpg")
        .arg(&p)
        .arg("-o")
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn eml2html_entrypoint() {
    let (d, p) = simple_eml();
    let out = d.path().join("ep.html");
    bin("eml2html")
        .arg(&p)
        .arg("-o")
        .arg(&out)
        .assert()
        .success();
    assert!(out.exists());
}

#[test]
fn eml2_version_names_itself() {
    bin("eml2jpg")
        .arg("--version")
        .assert()
        .success()
        .stdout(contains("eml2jpg"));
}

#[test]
fn render_html_renders_a_raw_page() {
    let d = tempfile::tempdir().unwrap();
    let page = d.path().join("page.html");
    std::fs::write(
        &page,
        "<html><body><div style=\"height:900px;background:red\">x</div></body></html>",
    )
    .unwrap();
    let out = d.path().join("page.png");
    doteml()
        .args(["render-html", "--backend", "chrome", "-o"])
        .arg(&out)
        .arg(&page)
        .assert()
        .success();
    assert!(png_height(&out) >= 900, "{}", png_height(&out));
}

#[test]
fn chrome_refuses_jpg_taller_than_jpeg_allows() {
    let (d, p) = tall_eml();
    let out = d.path().join("tall.jpg");
    doteml()
        .args(["--backend", "chrome", "-f", "jpg", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .failure()
        .stderr(contains("65,535"));
    assert!(!out.exists(), "no empty or partial file is left behind");
}

#[test]
fn cli_notes_web_images_left_out() {
    let (d, p) = security_eml(r#"<img src="https://images.example/logo.png"><p>hi</p>"#);
    let out = d.path().join("o.html");
    doteml()
        .args(["-f", "html", "--no-remote-images", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("--no-remote-images"));
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("Note:").not());
    // The old opt-in flag is still accepted, and the last of the two flags wins.
    doteml()
        .args(["-f", "html", "--no-remote-images", "--remote-images", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("Note:").not());
}

#[test]
fn cli_notes_stylesheet_href_but_not_a_link() {
    let (d, p) =
        security_eml(r#"<link rel="stylesheet" href="https://cdn.example/a.css"><p>hi</p>"#);
    let out = d.path().join("o.html");
    doteml()
        .args(["-f", "html", "--no-remote-images", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("--no-remote-images"));

    let (d, p) = security_eml(r#"<a href="https://example.com">a link</a><p>hi</p>"#);
    let out = d.path().join("o.html");
    doteml()
        .args(["-f", "html", "--no-remote-images", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("Note:").not());
}

#[test]
fn verify_extract_normal_name_stays_in_dir() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("in.pdf");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    pdf_with_embedded(&pdf, "message.eml", b"embedded-bytes");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1)
        .stdout(contains("extracted "));
    let extracted = out.join("message.eml");
    assert_eq!(std::fs::read(&extracted).unwrap(), b"embedded-bytes");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&extracted).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn verify_extract_absolute_and_parent_names_stay_in_dir() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();

    let outside = std::env::temp_dir().join(format!(
        "doteml-pwn-abs-{}-{}.eml",
        std::process::id(),
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    let _cleanup = RemoveOnDrop(&outside);
    let _ = std::fs::remove_file(&outside);

    let pdf = dir.path().join("abs.pdf");
    pdf_with_embedded(&pdf, &outside.to_string_lossy(), b"abs-secret");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1)
        .stdout(contains("extracted "));
    assert!(
        !outside.exists(),
        "wrote outside the directory at {}",
        outside.display()
    );
    let base = outside.file_name().unwrap();
    assert_eq!(std::fs::read(out.join(base)).unwrap(), b"abs-secret");

    let pdf = dir.path().join("parent.pdf");
    pdf_with_embedded(&pdf, "../doteml-escaped.eml", b"parent-secret");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1)
        .stdout(contains("extracted "));
    assert!(
        !dir.path().join("doteml-escaped.eml").exists(),
        "parent traversal wrote next to the extract directory"
    );
    assert_eq!(
        std::fs::read(out.join("doteml-escaped.eml")).unwrap(),
        b"parent-secret"
    );

    let pdf = dir.path().join("nested.pdf");
    pdf_with_embedded(&pdf, "foo/../../doteml-nested.eml", b"nested-secret");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1);
    assert!(!dir.path().join("doteml-nested.eml").exists());
    assert_eq!(
        std::fs::read(out.join("doteml-nested.eml")).unwrap(),
        b"nested-secret"
    );
}

#[test]
fn verify_extract_rejects_empty_dot_and_dotdot() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    for name in ["", ".", "..", "foo/.."] {
        let pdf = dir.path().join(format!("bad-{}.pdf", name.len()));
        pdf_with_embedded(&pdf, name, b"nope");
        doteml()
            .args(["verify", "--extract"])
            .arg(&out)
            .arg(&pdf)
            .assert()
            .code(1)
            .stderr(contains("refusing to extract"))
            .stdout(predicates::str::contains("extracted ").not());
    }
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
}

#[test]
fn verify_extract_refuses_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let existing = out.join("message.eml");
    std::fs::write(&existing, b"keep").unwrap();
    let pdf = dir.path().join("in.pdf");
    pdf_with_embedded(&pdf, "message.eml", b"new");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1)
        .stderr(contains("refusing to overwrite"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn verify_extract_refuses_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let precious = dir.path().join("precious.eml");
    std::fs::write(&precious, b"keep").unwrap();
    let link = out.join("message.eml");
    std::os::unix::fs::symlink(&precious, &link).unwrap();
    let pdf = dir.path().join("in.pdf");
    pdf_with_embedded(&pdf, "message.eml", b"new");
    doteml()
        .args(["verify", "--extract"])
        .arg(&out)
        .arg(&pdf)
        .assert()
        .code(1)
        .stderr(contains("symlink"));
    assert_eq!(std::fs::read(&precious).unwrap(), b"keep");
}

struct RemoveOnDrop<'a>(&'a std::path::Path);

impl Drop for RemoveOnDrop<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

#[test]
fn cli_no_note_without_web_images() {
    let (d, p) = security_eml("<p>hi</p>");
    let out = d.path().join("o.html");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("Note:").not());
}
