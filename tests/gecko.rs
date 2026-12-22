//! Firefox backend end-to-end tests. They are skipped when no Firefox is installed,
//! unless `DOTEML_REQUIRE_FIREFOX=1` (set in CI), which turns a missing Firefox into a
//! failure.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use assert_cmd::Command;
use common::*;
use doteml::browser::find_firefox;
use doteml::{BackendChoice, ConvertOptions, Format, convert};
use predicates::str::contains;

/// Firefox tests run one at a time: a dozen cold starts at once overload a CI runner.
static ONE_FIREFOX: Mutex<()> = Mutex::new(());

/// A lock to hold for the test, and options for the Firefox backend; `None` (test
/// skipped) when there is no Firefox.
fn firefox(format: Format) -> Option<(MutexGuard<'static, ()>, ConvertOptions)> {
    if let Err(e) = find_firefox() {
        assert!(
            std::env::var_os("DOTEML_REQUIRE_FIREFOX").is_none(),
            "DOTEML_REQUIRE_FIREFOX is set but Firefox is missing: {e}"
        );
        eprintln!("skipped: {e}");
        return None;
    }
    let guard = ONE_FIREFOX.lock().unwrap_or_else(|e| e.into_inner());
    Some((
        guard,
        ConvertOptions {
            format,
            backend: BackendChoice::Firefox,
            ..Default::default()
        },
    ))
}

struct Tracker {
    base: String,
    hits: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl Tracker {
    fn start() -> Tracker {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (hits.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                if let Ok(Some(req)) = server.recv_timeout(Duration::from_millis(100)) {
                    h.lock().unwrap().push(req.url().to_string());
                    let _ = req.respond(tiny_http::Response::empty(404));
                }
            }
        });
        Tracker { base, hits, stop }
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[test]
fn firefox_legoland_pdf() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("legoland.pdf");
    convert(&legoland(), Some(&out), &opts, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.len() > 1000);
    assert!(!lopdf::Document::load(&out).unwrap().get_pages().is_empty());
    assert!(pdf_info(&out).contains_key("EmlSHA256"));
}

#[test]
fn firefox_leaves_shadow_roots_and_frames_behind() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let (d, p) = security_eml(INERT_MARKUP);
    let out = d.path().join("inert.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    assert_inert_markup_pdf(&out);
}

#[test]
fn firefox_long_email_breaks_between_lines() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let (d, p) = long_eml();
    let out = d.path().join("long.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    assert_long_eml_pdf(&out);
}

#[test]
fn firefox_prefixed_tags_stay_inline() {
    let Some((_one, opts)) = firefox(Format::Png) else {
        return;
    };
    assert_prefixed_tags_stay_inline(&opts);
}

#[test]
fn firefox_prefixed_elements_stay_inert() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    assert_prefixed_elements_stay_inert(&opts);
}

#[test]
fn firefox_odd_tag_names_still_break_between_lines() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let (d, p) = long_eml_with_odd_tags();
    let out = d.path().join("odd.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    assert_long_eml_pdf(&out);
}

#[test]
fn firefox_a4_landscape_page() {
    let Some((_one, mut opts)) = firefox(Format::Pdf) else {
        return;
    };
    opts.page = doteml::PdfPage {
        size: doteml::PageSize::A4,
        orientation: doteml::Orientation::Landscape,
    };
    let (d, p) = simple_eml();
    let out = d.path().join("a4.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    let (w, h) = pdf_media_box(&out);
    let expect_w = 297.0 / 25.4 * 72.0;
    let expect_h = 210.0 / 25.4 * 72.0;
    assert!(
        (w - expect_w).abs() < 2.0 && (h - expect_h).abs() < 2.0,
        "a4 landscape {w}x{h}, expected {expect_w}x{expect_h}"
    );
}

#[test]
fn firefox_legoland_png() {
    let Some((_one, opts)) = firefox(Format::Png) else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("legoland.png");
    convert(&legoland(), Some(&out), &opts, None).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"\x89PNG"));
    assert!(png_height(&out) > 1000, "png height {}", png_height(&out));
}

#[test]
fn firefox_simple_jpg() {
    let Some((_one, opts)) = firefox(Format::Jpg) else {
        return;
    };
    let (d, p) = simple_eml();
    let out = d.path().join("simple.jpg");
    convert(&p, Some(&out), &opts, None).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(&[0xFF, 0xD8]));
}

#[test]
fn firefox_js_does_not_run() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let (d, p) = security_eml(
        r#"<p id="x">static text</p><script>document.getElementById('x').textContent='JSRAN'</script>"#,
    );
    let out = d.path().join("o.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    let text = pdf_text(&out);
    assert!(text.contains("static text"), "{text}");
    assert!(!text.contains("JSRAN"));
}

#[test]
fn firefox_meta_refresh_cannot_replace_document() {
    let Some((_one, opts)) = firefox(Format::Pdf) else {
        return;
    };
    let (d, p) = security_eml(
        r#"<meta http-equiv="refresh" content="0;url=data:text/html,HIJACKED"><p>real body</p>"#,
    );
    let out = d.path().join("o.pdf");
    convert(&p, Some(&out), &opts, None).unwrap();
    let text = pdf_text(&out);
    assert!(text.contains("real body"), "{text}");
    assert!(!text.contains("HIJACKED"));
}

#[test]
fn firefox_does_not_request_a_loopback_image() {
    let Some((_one, opts)) = firefox(Format::Png) else {
        return;
    };
    let t = Tracker::start();
    let (d, p) = security_eml(&format!(
        r#"<img src="{0}/pixel.gif" width="1" height="1"><link rel="stylesheet" href="{0}/s.css"><p>hi</p>"#,
        t.base
    ));
    convert(&p, Some(&d.path().join("o.png")), &opts, None).unwrap();
    let hits = t.hits.lock().unwrap().clone();
    assert!(
        !hits.iter().any(|h| h.contains("pixel")),
        "a 1px image is not requested: {hits:?}"
    );
}

#[test]
fn firefox_remote_opt_in_still_refuses_loopback() {
    let Some((_one, mut opts)) = firefox(Format::Png) else {
        return;
    };
    opts.remote = doteml::RemoteMode::All;
    let t = Tracker::start();
    let (d, p) = security_eml(&format!(r#"<img src="{}/pixel.gif"><p>hi</p>"#, t.base));
    convert(&p, Some(&d.path().join("o.png")), &opts, None).unwrap();
    assert!(t.hits.lock().unwrap().is_empty());
}

#[test]
fn firefox_body_cannot_overpaint_header() {
    let Some((_one, opts)) = firefox(Format::Png) else {
        return;
    };
    let (d1, benign) = security_eml("<p>real body</p>");
    let (d2, attack) = security_eml(OVERLAY_ATTACK);
    let a = d1.path().join("a.png");
    let b = d2.path().join("b.png");
    convert(&benign, Some(&a), &opts, None).unwrap();
    convert(&attack, Some(&b), &opts, None).unwrap();
    let (pa, pb) = (png_pixels(&a), png_pixels(&b));
    assert_eq!(pa.0, pb.0);
    let header_rows = 150;
    let row_bytes = (pa.0 * 4) as usize;
    assert_eq!(
        &pa.2[..row_bytes * header_rows],
        &pb.2[..row_bytes * header_rows],
        "header pixels changed"
    );
    assert!(!has_red(&pb, 0, header_rows as u32));
    assert!(has_red(&pb, header_rows as u32, pb.1));
}

#[test]
fn firefox_host_rules_cannot_lift_the_body_over_the_header() {
    let Some((_one, opts)) = firefox(Format::Png) else {
        return;
    };
    assert_header_untouched(&opts, HOST_ATTACK, 150);
}

#[test]
fn firefox_refuses_jpg_taller_than_jpeg_allows() {
    let Some((_one, opts)) = firefox(Format::Jpg) else {
        return;
    };
    let (d, p) = tall_eml();
    let out = d.path().join("tall.jpg");
    let err = convert(&p, Some(&out), &opts, None).unwrap_err();
    assert!(err.to_string().contains("65,535"), "{err}");
    assert!(!out.exists());
}

#[test]
fn firefox_doctor() {
    let Some((_one, _)) = firefox(Format::Pdf) else {
        return;
    };
    Command::cargo_bin("doteml")
        .unwrap()
        .args(["doctor", "--backend", "gecko"])
        .env("DOTEML_NO_AUTO_INSTALL", "1")
        .timeout(Duration::from_secs(120))
        .assert()
        .success()
        .stdout(contains("Backend:  firefox"))
        .stdout(contains("OK: ready"));
}

#[test]
fn firefox_override_missing_errors() {
    let err = doteml::browser::find_firefox_in(Some("nope/firefox".as_ref()), &[]).unwrap_err();
    assert!(
        err.to_string()
            .contains("DOTEML_FIREFOX points to a missing file")
    );
    let err = doteml::browser::find_firefox_in(None, &[]).unwrap_err();
    assert!(err.to_string().contains("mozilla.org/firefox"));
}

/// A command's own time limit applies instead of Firefox's, and a reply that arrives
/// after its command gave up does not confuse the next command.
#[test]
fn firefox_send_within_keeps_its_own_time_limit() {
    let Some((_one, _)) = firefox(Format::Pdf) else {
        return;
    };
    let exe = find_firefox().unwrap();
    let mut ff = doteml::bidi::Firefox::launch(&exe, Duration::from_secs(60)).unwrap();
    let err = ff
        .send_within("session.status", serde_json::json!({}), Duration::ZERO)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Timed out waiting for session.status"),
        "{err}"
    );
    let status = ff
        .send_within(
            "session.status",
            serde_json::json!({}),
            Duration::from_secs(60),
        )
        .unwrap();
    assert!(status["ready"].is_boolean(), "{status}");
    ff.close();
}
