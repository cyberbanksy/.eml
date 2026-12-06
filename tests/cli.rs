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

/// The Windows Send To shortcut passes `--pause` so its console window stays
/// open until the user has read the result.
#[test]
fn pause_waits_for_enter_after_converting() {
    let (d, p) = simple_eml();
    let out = d.path().join("paused.html");
    doteml()
        .args(["--pause", "-f", "html", "-o"])
        .arg(&out)
        .arg(&p)
        .write_stdin("\n")
        .assert()
        .success()
        .stderr(contains("Press Enter"));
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
    // The old opt-in flag is still accepted, and the last of the two flags wins.
    doteml()
        .args(["-f", "html", "--no-remote-images", "--remote-images", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("--no-remote-images").not());
}

/// An image that cannot be fetched is left out and reported. The page is not
/// opened to the web for it, which would also load every URL nobody checked.
#[test]
fn cli_failed_image_fetch_keeps_the_page_offline() {
    // `.invalid` never resolves (RFC 2606), so this fetch fails with or without a network.
    let (d, p) = security_eml(concat!(
        r#"<img src="https://images.invalid/logo.png" width="80">"#,
        r#"<p style="background:url(http://192.168.1.1/cgi?reboot=1)">hi</p>"#,
        r#"<link rel="stylesheet" href="https://images.invalid/site.css">"#
    ));
    let out = d.path().join("o.html");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&p)
        .assert()
        .success()
        .stderr(contains("1 web image could not be loaded"));
    let html = std::fs::read_to_string(&out).unwrap();
    assert!(html.contains("img-src data:;"), "{html}");
    assert!(!html.contains("http: https:"), "{html}");
    assert!(!html.contains("images.invalid/logo.png"), "{html}");
    assert!(html.contains("1 web image could not be loaded"), "{html}");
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
fn verify_extract_never_writes_over_a_file_or_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("mail.pdf");
    pdf_with_embedded(&pdf, "message.eml", b"embedded-bytes");

    let existing = dir.path().join("kept.eml");
    std::fs::write(&existing, b"keep").unwrap();
    doteml()
        .args(["verify", "--extract"])
        .arg(&existing)
        .arg(&pdf)
        .assert()
        .code(1)
        .stderr(contains("refusing to overwrite"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");

    // A link to a file that does not exist yet: nothing may be created through it.
    #[cfg(unix)]
    {
        let outside = dir.path().join("outside.eml");
        let link = dir.path().join("link.eml");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        doteml()
            .args(["verify", "--extract"])
            .arg(&link)
            .arg(&pdf)
            .assert()
            .code(1)
            .stderr(contains("symlink"));
        assert!(!outside.exists());
    }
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

fn write_min_eml(path: &std::path::Path, subject: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(
        path,
        format!(
            "From: a@example.com\r\nSubject: {subject}\r\n\
             MIME-Version: 1.0\r\nContent-Type: text/plain\r\n\r\n{subject}\r\n"
        ),
    )
    .unwrap();
}

#[test]
fn help_lists_page_size_attachments_and_recursive() {
    doteml()
        .args(["convert", "--help"])
        .assert()
        .success()
        .stdout(contains("--page-size"))
        .stdout(contains("--orientation"))
        .stdout(contains("--extract-attachments"))
        .stdout(contains("--recursive"))
        .stdout(contains("directory"));
}

#[test]
fn unknown_page_size_is_usage_error() {
    let (_d, p) = simple_eml();
    doteml()
        .args(["--page-size", "tabloid"])
        .arg(&p)
        .assert()
        .code(2);
}

#[test]
fn folder_converts_tree_and_skips_non_eml() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("in");
    write_min_eml(&input.join("a.eml"), "alpha");
    write_min_eml(&input.join("sub").join("b.eml"), "beta");
    std::fs::write(
        input.join("note.msg"),
        msg::build_msg(&msg::MsgSpec {
            subject: "Folder".into(),
            html: Some(b"<p>folder</p>".to_vec()),
            ..Default::default()
        }),
    )
    .unwrap();
    std::fs::create_dir_all(input.join("sub")).unwrap();
    std::fs::write(
        input.join("sub").join("c.msg"),
        msg::build_msg(&msg::MsgSpec {
            subject: "Nested".into(),
            html: Some(b"<p>nested</p>".to_vec()),
            ..Default::default()
        }),
    )
    .unwrap();
    std::fs::write(input.join("notes.txt"), "not mail").unwrap();
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&input)
        .assert()
        .success()
        .stdout(contains("a.eml ->"))
        .stdout(contains("note.msg ->"))
        .stderr(contains("converted 2, failed 0"));
    assert!(out.join("a.html").is_file());
    assert!(out.join("note.html").is_file());
    assert!(!out.join("sub").exists());

    doteml()
        .args(["-f", "html", "--recursive", "-o"])
        .arg(&out)
        .arg(&input)
        .assert()
        .success()
        .stderr(contains("converted 4, failed 0"));
    assert!(out.join("sub").join("b.html").is_file());
    assert!(out.join("sub").join("c.html").is_file());
    assert!(!out.join("notes.html").exists());
}

#[test]
fn folder_continues_past_a_bad_file() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("in");
    write_min_eml(&input.join("good.eml"), "ok");
    let bad = input.join("big.eml");
    std::fs::create_dir_all(&input).unwrap();
    let file = std::fs::File::create(&bad).unwrap();
    file.set_len(doteml::convert::MAX_EML_BYTES + 1).unwrap();
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&input)
        .assert()
        .code(1)
        .stderr(contains("converted 1, failed 1"))
        .stderr(contains("big.eml"));
    assert!(out.join("good.html").is_file());
    assert!(!out.join("big.html").exists());
}

#[test]
fn two_directories_keep_their_names() {
    let d = tempfile::tempdir().unwrap();
    let a = d.path().join("inbox");
    let b = d.path().join("archive");
    write_min_eml(&a.join("m.eml"), "inbox");
    write_min_eml(&b.join("m.eml"), "archive");
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&a)
        .arg(&b)
        .assert()
        .success()
        .stderr(contains("converted 2, failed 0"));
    assert!(out.join("inbox").join("m.html").is_file());
    assert!(out.join("archive").join("m.html").is_file());
    assert!(!out.join("m.html").exists());
}

#[test]
fn folder_requires_a_directory_output() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("in");
    write_min_eml(&input.join("a.eml"), "alpha");
    doteml()
        .args(["-f", "html"])
        .arg(&input)
        .assert()
        .code(2)
        .stderr(contains("--output is required"));
    let file = d.path().join("not-a-dir");
    std::fs::write(&file, "x").unwrap();
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&file)
        .arg(&input)
        .assert()
        .code(2);
    doteml()
        .args(["-f", "html", "--recursive"])
        .arg(d.path().join("a.eml"))
        .assert()
        .code(2)
        .stderr(contains("--recursive"));
}

#[cfg(unix)]
#[test]
fn folder_does_not_follow_symlinks() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("in");
    std::fs::create_dir_all(&input).unwrap();
    let outside = d.path().join("secret.eml");
    write_min_eml(&outside, "secret");
    std::os::unix::fs::symlink(&outside, input.join("link.eml")).unwrap();
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&input)
        .assert()
        .success()
        .stderr(contains("skipped 1 symlink"))
        .stderr(contains("converted 0, failed 0"));
    assert!(!out.join("link.html").exists());

    let linked_dir = d.path().join("linked");
    std::os::unix::fs::symlink(&input, &linked_dir).unwrap();
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&linked_dir)
        .assert()
        .code(2)
        .stderr(contains("symlink"));

    // A symlink already inside the output directory must not receive a file.
    let elsewhere = d.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, out.join("nested")).unwrap();
    write_min_eml(&input.join("nested").join("c.eml"), "cee");
    doteml()
        .args(["-f", "html", "--recursive", "-o"])
        .arg(&out)
        .arg(&input)
        .assert()
        .code(1)
        .stderr(contains("symlink"));
    assert!(!elsewhere.join("c.html").exists());
}

#[test]
fn missing_input_is_usage_error() {
    doteml()
        .args(["-f", "html"])
        .assert()
        .code(2)
        .stderr(contains("required"));
}

#[test]
fn extract_flag_does_not_swallow_the_only_path() {
    let (d, p) = simple_eml();
    let out = d.path().join("out.html");
    doteml()
        .args(["-f", "html", "--extract-attachments"])
        .arg(&p)
        .arg("-o")
        .arg(&out)
        .assert()
        .success();
    assert!(out.is_file());
    assert!(!d.path().join("out_attachments").exists());
}

/// An input named `...eml` has the stem `..`. Its attachments must land inside
/// the chosen directory, not in that directory's parent.
#[test]
fn extract_attachments_folder_cannot_be_the_parent_directory() {
    let d = tempfile::tempdir().unwrap();
    let with_attachment = |subject: &str, name: &str| {
        format!(
            "From: a@example.com\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/mixed; boundary=\"B\"\r\n\r\n\
             --B\r\nContent-Type: text/plain\r\n\r\nbody\r\n\
             --B\r\nContent-Type: text/plain\r\n\
             Content-Disposition: attachment; filename=\"{name}\"\r\n\r\n\
             planted\r\n\
             --B--\r\n"
        )
    };
    std::fs::write(d.path().join("a.eml"), with_attachment("first", "note.txt")).unwrap();
    std::fs::write(d.path().join("...eml"), with_attachment("dots", ".zshenv")).unwrap();
    doteml()
        .current_dir(d.path())
        .args([
            "-f",
            "html",
            "--extract-attachments",
            "out",
            "a.eml",
            "...eml",
        ])
        .assert()
        .success();
    assert!(
        !d.path().join(".zshenv").exists(),
        "an attachment was written beside the attachment directory"
    );
    assert!(d.path().join("out/a/note.txt").is_file());
    assert!(d.path().join("out/message/.zshenv").is_file());
}

#[test]
fn extract_attachments_sanitizes_and_refuses_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let eml = d.path().join("msg.eml");
    std::fs::write(
        &eml,
        "From: a@example.com\r\nSubject: att\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"B\"\r\n\r\n\
         --B\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:logo\">body\r\n\
         --B\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\n\
         Content-Disposition: inline; filename=\"logo.png\"\r\n\r\nPNG\r\n\
         --B\r\nContent-Type: text/plain\r\n\
         Content-Disposition: attachment; filename=\"../../etc/passwd\"\r\n\r\n\
         secret-bytes\r\n\
         --B\r\nContent-Type: text/plain\r\n\
         Content-Disposition: attachment; filename=\"CON.txt\"\r\n\r\n\
         device\r\n\
         --B--\r\n",
    )
    .unwrap();
    let out = d.path().join("msg.html");
    doteml()
        .args(["-f", "html", "--extract-attachments", "-o"])
        .arg(&out)
        .arg(&eml)
        .assert()
        .success()
        .stdout(contains("attachment "));
    let dir = d.path().join("msg_attachments");
    assert_eq!(std::fs::read(dir.join("passwd")).unwrap(), b"secret-bytes");
    assert_eq!(std::fs::read(dir.join("_CON.txt")).unwrap(), b"device");
    assert!(!dir.join("logo.png").exists());
    assert!(!d.path().join("etc").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(dir.join("passwd"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    std::fs::write(dir.join("passwd"), b"keep").unwrap();
    doteml()
        .args(["-f", "html", "--extract-attachments", "-o"])
        .arg(&out)
        .arg(&eml)
        .assert()
        .code(1)
        .stderr(contains("refusing to overwrite"));
    assert_eq!(std::fs::read(dir.join("passwd")).unwrap(), b"keep");
}

#[test]
fn extract_attachments_dir_stays_inside_and_nests_a_batch() {
    let d = tempfile::tempdir().unwrap();
    let a = d.path().join("a.eml");
    let b = d.path().join("b.eml");
    for (path, name) in [(&a, "a"), (&b, "b")] {
        std::fs::write(
            path,
            format!(
                "From: a@example.com\r\nSubject: {name}\r\nMIME-Version: 1.0\r\n\
                 Content-Type: multipart/mixed; boundary=\"B\"\r\n\r\n\
                 --B\r\nContent-Type: text/plain\r\n\r\nbody\r\n\
                 --B\r\nContent-Type: text/plain\r\n\
                 Content-Disposition: attachment; filename=\"note.txt\"\r\n\r\n\
                 {name}\r\n\
                 --B--\r\n"
            ),
        )
        .unwrap();
    }
    let atts = d.path().join("atts");
    doteml()
        .args(["-f", "html", "--extract-attachments"])
        .arg(&atts)
        .arg(&a)
        .arg(&b)
        .assert()
        .success();
    assert_eq!(
        std::fs::read(atts.join("a").join("note.txt")).unwrap(),
        b"a"
    );
    assert_eq!(
        std::fs::read(atts.join("b").join("note.txt")).unwrap(),
        b"b"
    );
}

#[test]
fn default_pdf_is_letter_and_a4_landscape_changes_it() {
    let (d, p) = simple_eml();
    let letter = d.path().join("letter.pdf");
    doteml()
        .args(["--backend", "chrome", "-o"])
        .arg(&letter)
        .arg(&p)
        .assert()
        .success();
    let (w, h) = pdf_media_box(&letter);
    assert!(
        (w - 612.0).abs() < 2.0 && (h - 792.0).abs() < 2.0,
        "default page {w}x{h}, expected US Letter 612x792"
    );

    let a4 = d.path().join("a4.pdf");
    doteml()
        .args([
            "--backend",
            "chrome",
            "--page-size",
            "a4",
            "--orientation",
            "landscape",
            "-o",
        ])
        .arg(&a4)
        .arg(&p)
        .assert()
        .success();
    let (w, h) = pdf_media_box(&a4);
    let expect_w = 297.0 / 25.4 * 72.0;
    let expect_h = 210.0 / 25.4 * 72.0;
    assert!(
        (w - expect_w).abs() < 2.0 && (h - expect_h).abs() < 2.0,
        "a4 landscape {w}x{h}, expected {expect_w}x{expect_h}"
    );

    let msg_path = d.path().join("note.msg");
    std::fs::write(
        &msg_path,
        msg::build_msg(&msg::MsgSpec {
            subject: "Page".into(),
            html: Some(b"<p>page size</p>".to_vec()),
            ..Default::default()
        }),
    )
    .unwrap();
    let msg_pdf = d.path().join("msg-a4.pdf");
    doteml()
        .args([
            "--backend",
            "chrome",
            "--page-size",
            "a4",
            "--orientation",
            "landscape",
            "-o",
        ])
        .arg(&msg_pdf)
        .arg(&msg_path)
        .assert()
        .success();
    let (w, h) = pdf_media_box(&msg_pdf);
    assert!(
        (w - expect_w).abs() < 2.0 && (h - expect_h).abs() < 2.0,
        "msg a4 landscape {w}x{h}, expected {expect_w}x{expect_h}"
    );
}

/// `a.eml` and `a.msg` both used to write `a.html`; the run said "converted 2"
/// with one file on disk.
#[test]
fn same_stem_inputs_get_separate_outputs() {
    let d = tempfile::tempdir().unwrap();
    let inbox = d.path().join("inbox");
    std::fs::create_dir(&inbox).unwrap();
    write_min_eml(&inbox.join("a.eml"), "from the eml");
    write_min_eml(&inbox.join("a.msg"), "not really a msg");
    write_min_eml(&inbox.join("b.eml"), "alone");
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(&inbox)
        .assert()
        .success()
        .stderr(contains("converted 3, failed 0"));
    assert!(out.join("a.eml.html").is_file());
    assert!(out.join("a.msg.html").is_file());
    assert!(out.join("b.html").is_file());
    assert!(!out.join("a.html").exists());
    let eml = std::fs::read_to_string(out.join("a.eml.html")).unwrap();
    assert!(eml.contains("from the eml"), "{eml}");

    // The same pair named as files, written beside the inputs.
    doteml()
        .args(["-f", "html"])
        .arg(inbox.join("a.eml"))
        .arg(inbox.join("a.msg"))
        .assert()
        .success();
    assert!(inbox.join("a.eml.html").is_file());
    assert!(inbox.join("a.msg.html").is_file());
    assert!(!inbox.join("a.html").exists());
}

#[test]
fn same_named_input_directories_do_not_overwrite_each_other() {
    let d = tempfile::tempdir().unwrap();
    for (parent, subject) in [("x", "first folder"), ("y", "second folder")] {
        let dir = d.path().join(parent).join("inbox");
        std::fs::create_dir_all(&dir).unwrap();
        write_min_eml(&dir.join("m.eml"), subject);
    }
    let out = d.path().join("out");
    doteml()
        .args(["-f", "html", "-o"])
        .arg(&out)
        .arg(d.path().join("x/inbox"))
        .arg(d.path().join("y/inbox"))
        .assert()
        .success()
        .stderr(contains("converted 2, failed 0"));
    let first = std::fs::read_to_string(out.join("inbox-1/m.html")).unwrap();
    let second = std::fs::read_to_string(out.join("inbox-2/m.html")).unwrap();
    assert!(first.contains("first folder"), "{first}");
    assert!(second.contains("second folder"), "{second}");
}

#[test]
fn the_same_file_twice_is_an_error_not_a_silent_overwrite() {
    let d = tempfile::tempdir().unwrap();
    let eml = d.path().join("a.eml");
    write_min_eml(&eml, "once");
    doteml()
        .args(["-f", "html"])
        .arg(&eml)
        .arg(&eml)
        .assert()
        .failure()
        .stderr(contains("refusing to overwrite"));
    assert!(d.path().join("a.eml.html").is_file());
}
