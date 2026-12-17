use std::io;
use std::time::{Duration, Instant};

use doteml::cdp::{HANDOFF_GRACE, still_starting, wait_for_port};

#[test]
fn port_file_retries_while_locked() {
    let mut attempts = 0;
    let got = wait_for_port(
        || {
            attempts += 1;
            if attempts <= 3 {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked"))
            } else {
                Ok("9222\n/devtools/browser/abc\n".into())
            }
        },
        || true,
        String::new,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(got, (9222, "/devtools/browser/abc".to_string()));
    assert_eq!(attempts, 4);
}

#[test]
fn exited_browser_reports_log() {
    let err = wait_for_port(
        || Err(io::ErrorKind::NotFound.into()),
        || false,
        || "boom".into(),
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert!(err.to_string().contains("Browser exited on startup:\nboom"));
}

#[test]
fn running_launcher_is_starting() {
    let mut handoff = None;
    assert!(still_starting(None, &mut handoff));
    assert!(handoff.is_none());
}

#[test]
fn failed_launcher_is_not_starting() {
    assert!(!still_starting(Some(false), &mut None));
}

#[test]
fn clean_exit_waits_for_relaunched_browser() {
    // Elevated Chrome relaunches itself and the launcher exits 0 before the port appears.
    let mut handoff = None;
    assert!(still_starting(Some(true), &mut handoff));
    assert!(handoff.is_some());
    let mut expired = Some(Instant::now() - HANDOFF_GRACE);
    assert!(!still_starting(Some(true), &mut expired));
}

#[test]
fn handoff_then_port_connects() {
    let mut reads = 0;
    let mut handoff = None;
    let got = wait_for_port(
        || {
            reads += 1;
            if reads < 5 {
                Err(io::ErrorKind::NotFound.into())
            } else {
                Ok("9333\n/devtools/browser/x\n".into())
            }
        },
        || still_starting(Some(true), &mut handoff),
        String::new,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(got.0, 9333);
}

/// The real browser on this machine is driven over the private pipe, not a
/// loopback port that other accounts could connect to. The port stays only as
/// the fallback for a browser older than 117 on Windows.
#[cfg(any(unix, windows))]
#[test]
fn installed_browser_is_driven_over_a_private_pipe() {
    let Ok(exe) = doteml::browser::find_browser() else {
        eprintln!("no Chrome-family browser found; skipping");
        return;
    };
    let mut browser =
        doteml::cdp::Browser::launch(&exe, std::time::Duration::from_secs(60)).unwrap();
    let version = browser
        .send("Browser.getVersion", serde_json::json!({}), None)
        .unwrap();
    let product = version["product"].as_str().unwrap_or_default().to_string();
    let transport = browser.transport_name();
    browser.close();
    eprintln!("{product} at {} over a {transport}", exe.display());
    // A Windows prompt started with "Run as administrator" uses the port by
    // design, so there the pipe is only required on CI, which is not elevated
    // that way.
    let expect_pipe = cfg!(unix) || std::env::var_os("CI").is_some();
    if expect_pipe && doteml::browser::parse_major(&product).is_some_and(|major| major >= 117) {
        assert_eq!(transport, "pipe", "{product}");
    }
}

/// A command's own time limit applies instead of the browser's, and a reply that
/// arrives after its command gave up does not confuse the next command.
#[cfg(any(unix, windows))]
#[test]
fn send_within_keeps_its_own_time_limit() {
    let Ok(exe) = doteml::browser::find_browser() else {
        eprintln!("no Chrome-family browser found; skipping");
        return;
    };
    let mut browser = doteml::cdp::Browser::launch(&exe, Duration::from_secs(60)).unwrap();
    let err = browser
        .send_within(
            "Browser.getVersion",
            serde_json::json!({}),
            None,
            Duration::ZERO,
        )
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Timed out waiting for Browser.getVersion"),
        "{err}"
    );
    let version = browser
        .send_within(
            "Browser.getVersion",
            serde_json::json!({}),
            None,
            Duration::from_secs(60),
        )
        .unwrap();
    assert!(version["product"].is_string(), "{version}");
    browser.close();
}
