//! Minimal WebDriver BiDi client for Firefox and other Gecko browsers.
//!
//! Firefox has no pipe transport, so it listens on a WebSocket on 127.0.0.1 with a
//! port the OS picks. doteml opens the BiDi session the moment the port appears, and
//! Firefox allows one session at a time, so no other local process can take control
//! of the browser while an email renders.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::ws::{self, Ws};

/// Event handler. Returns commands to send back (method, params) without waiting.
pub type Handler = Box<dyn FnMut(&Value) -> Vec<(String, Value)>>;

/// Preferences for the throwaway profile: no first-run pages, telemetry, updates,
/// background connections or prefetching, so nothing but the email loads.
const PREFS: &[(&str, &str)] = &[
    ("app.normandy.enabled", "false"),
    ("app.shield.optoutstudies.enabled", "false"),
    ("app.update.auto", "false"),
    ("app.update.disabledForTesting", "true"),
    ("browser.aboutwelcome.enabled", "false"),
    ("browser.discovery.enabled", "false"),
    ("browser.newtabpage.enabled", "false"),
    ("browser.ping-centre.telemetry", "false"),
    ("browser.places.speculativeConnect.enabled", "false"),
    ("browser.safebrowsing.blockedURIs.enabled", "false"),
    ("browser.safebrowsing.downloads.enabled", "false"),
    ("browser.safebrowsing.malware.enabled", "false"),
    ("browser.safebrowsing.phishing.enabled", "false"),
    ("browser.search.update", "false"),
    ("browser.shell.checkDefaultBrowser", "false"),
    ("browser.startup.homepage", "\"about:blank\""),
    ("browser.startup.homepage_override.mstone", "\"ignore\""),
    ("browser.startup.page", "0"),
    ("browser.tabs.warnOnClose", "false"),
    ("datareporting.healthreport.uploadEnabled", "false"),
    ("datareporting.policy.dataSubmissionEnabled", "false"),
    ("extensions.getAddons.cache.enabled", "false"),
    ("extensions.update.enabled", "false"),
    // Page scripts never run; WebDriver BiDi's own `script.evaluate` still does.
    ("javascript.enabled", "false"),
    ("media.autoplay.default", "5"),
    ("network.captive-portal-service.enabled", "false"),
    ("network.connectivity-service.enabled", "false"),
    ("network.dns.disablePrefetch", "true"),
    ("network.http.speculative-parallel-limit", "0"),
    ("network.predictor.enabled", "false"),
    ("network.prefetch-next", "false"),
    ("security.remote_settings.crlite_filters.enabled", "false"),
    ("services.settings.server", "\"data:,\""),
    ("toolkit.telemetry.enabled", "false"),
    ("toolkit.telemetry.server", "\"data:,\""),
];

/// The `user.js` written into the throwaway profile.
pub fn user_js() -> String {
    PREFS
        .iter()
        .map(|(k, v)| format!("user_pref(\"{k}\", {v});\n"))
        .collect()
}

fn ff_err(msg: impl Into<String>) -> Error {
    Error::Backend(msg.into())
}

/// The BiDi port from Firefox's startup log line
/// `WebDriver BiDi listening on ws://127.0.0.1:PORT`. Only 127.0.0.1 counts, since
/// that is the address doteml connects to.
pub fn parse_listening(log: &str) -> Option<u16> {
    log.lines().find_map(|line| {
        let url = line.split("WebDriver BiDi listening on ws://").nth(1)?;
        let authority = url.split(['/', ' ']).next()?.trim();
        let (host, port) = authority.rsplit_once(':')?;
        if host != "127.0.0.1" {
            return None;
        }
        port.parse().ok()
    })
}

/// `"133.0.3"` -> `133`.
pub fn parse_major(version: &str) -> Option<u32> {
    version.split('.').next()?.trim().parse().ok()
}

/// Firefox's stdout and stderr, kept in the profile so it goes when the profile does.
const LOG_FILE: &str = "doteml-browser.log";

pub struct Firefox {
    child: Child,
    profile: PathBuf,
    ws: Option<Ws>,
    next_id: u64,
    handler: Option<Handler>,
    timeout: Duration,
    closed: bool,
    /// From `session.new`: e.g. `("firefox", "133.0")`.
    pub browser_name: String,
    pub browser_version: String,
}

impl Firefox {
    pub fn launch(executable: &Path, timeout: Duration) -> Result<Firefox> {
        // Removed by `TempDir` if anything fails before the browser starts; after that,
        // `shutdown` removes it.
        let profile_dir = crate::fsutil::private_tempdir("doteml-")?;
        let profile = profile_dir.path().to_path_buf();
        crate::fsutil::write_private(&profile.join("user.js"), user_js().as_bytes())?;
        // A file, not a pipe: the browser logs a lot and would block once a pipe fills.
        // It is read back by path, so the reads never move the offset Firefox writes at.
        let log = File::create(profile.join(LOG_FILE))?;
        let mut cmd = Command::new(executable);
        cmd.args(["--headless", "--no-remote", "--profile"])
            .arg(&profile)
            .arg("--remote-debugging-port=0");
        // Windows starts Firefox through a launcher process that exits at once; this
        // keeps it alive until the browser exits, so we keep a handle to stop it.
        #[cfg(windows)]
        cmd.arg("-wait-for-browser");
        cmd.arg("about:blank")
            .env("MOZ_CRASHREPORTER_DISABLE", "1")
            .env("MOZ_CRASHREPORTER_NO_REPORT", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));
        let child = cmd.spawn()?;
        let profile = profile_dir.keep();
        let mut ff = Firefox {
            child,
            profile,
            ws: None,
            next_id: 0,
            handler: None,
            timeout,
            closed: false,
            browser_name: String::new(),
            browser_version: String::new(),
        };
        match ff.connect() {
            Ok(()) => Ok(ff),
            Err(e) => {
                ff.shutdown();
                Err(e)
            }
        }
    }

    fn log_text(&self) -> String {
        std::fs::read(self.profile.join(LOG_FILE))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    }

    fn log_tail(&self) -> String {
        let text = self.log_text();
        let text = text.trim();
        text.chars()
            .rev()
            .take(800)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn connect(&mut self) -> Result<()> {
        let deadline = Instant::now() + self.timeout;
        let port = loop {
            if let Some(port) = parse_listening(&self.log_text()) {
                break port;
            }
            if self.exited() {
                return Err(ff_err(format!(
                    "Firefox exited on startup:\n{}",
                    self.log_tail()
                )));
            }
            if Instant::now() >= deadline {
                return Err(ff_err(format!(
                    "Timed out waiting for Firefox to start:\n{}",
                    self.log_tail()
                )));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        self.ws = Some(ws::connect(port, "/session", self.timeout)?);
        let session = self.send("session.new", json!({"capabilities": {}}))?;
        let caps = &session["capabilities"];
        self.browser_name = caps["browserName"].as_str().unwrap_or("firefox").into();
        self.browser_version = caps["browserVersion"].as_str().unwrap_or_default().into();
        Ok(())
    }

    fn ws(&mut self) -> Result<&mut Ws> {
        self.ws.as_mut().ok_or_else(ws::closed)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Value>> {
        let text = match self.ws()?.recv(timeout) {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(None),
            Err(e) => {
                if self.exited() {
                    return Err(ff_err(format!("Firefox exited:\n{}", self.log_tail())));
                }
                return Err(e);
            }
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| ff_err(format!("Bad WebDriver BiDi message: {e}")))
    }

    fn write(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        let message = json!({"id": id, "method": method, "params": params});
        self.ws()?.send(&message.to_string())?;
        Ok(id)
    }

    /// Send a command and wait for its result.
    pub fn send(&mut self, method: &str, params: Value) -> Result<Value> {
        self.send_within(method, params, self.timeout)
    }

    /// [`Firefox::send`], waiting up to `timeout` for the result.
    pub fn send_within(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.write(method, params)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ff_err(format!("Timed out waiting for {method}")));
            }
            let Some(reply) = self.read(left.min(Duration::from_millis(250)))? else {
                if self.exited() {
                    return Err(ff_err(format!("Firefox exited:\n{}", self.log_tail())));
                }
                continue;
            };
            if reply.get("id").and_then(Value::as_u64) == Some(id) {
                if reply["type"] == "error" {
                    let code = reply["error"].as_str().unwrap_or("error");
                    let msg = reply["message"].as_str().unwrap_or_default();
                    return Err(ff_err(format!("{method}: {code}: {msg}")));
                }
                return Ok(reply.get("result").cloned().unwrap_or(json!({})));
            }
            self.dispatch(&reply)?;
        }
    }

    /// Dispatch events until `done()` is true. `Ok(false)` on timeout.
    pub fn pump_until(
        &mut self,
        mut done: impl FnMut() -> bool,
        timeout: Duration,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        while !done() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            if let Some(message) = self.read(left.min(Duration::from_millis(250)))? {
                self.dispatch(&message)?;
            }
        }
        Ok(true)
    }

    pub fn on(&mut self, handler: Handler) {
        self.handler = Some(handler);
    }

    pub fn off(&mut self) {
        self.handler = None;
    }

    fn dispatch(&mut self, message: &Value) -> Result<()> {
        // Replies to commands sent from a handler are not awaited; drop them.
        if message["type"] != "event" {
            return Ok(());
        }
        let Some(handler) = self.handler.as_mut() else {
            return Ok(());
        };
        for (method, params) in handler(message) {
            self.write(&method, params)?;
        }
        Ok(())
    }

    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(mut ws) = self.ws.take() {
            self.next_id += 1;
            let id = self.next_id;
            let close = json!({"id": id, "method": "browser.close", "params": {}});
            if ws.send(&close.to_string()).is_ok() {
                // Wait for the reply or a dropped connection, so the request isn't lost.
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    match ws.recv(Duration::from_millis(100)) {
                        Ok(Some(text)) => {
                            let reply: Value = serde_json::from_str(&text).unwrap_or_default();
                            if reply.get("id").and_then(Value::as_u64) == Some(id) {
                                break;
                            }
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            }
            ws.close();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !self.exited() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if !self.exited() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        // Windows may hold profile files briefly after the browser exits.
        for _ in 0..50 {
            let _ = std::fs::remove_dir_all(&self.profile);
            if !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Firefox {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_line() {
        let log = "1700000000000\tRemoteAgent\tWARN\tTLS certificate errors will be ignored\n\
                   WebDriver BiDi listening on ws://127.0.0.1:41235\n";
        assert_eq!(parse_listening(log), Some(41235));
        assert_eq!(
            parse_listening("WebDriver BiDi listening on ws://127.0.0.1:9222/"),
            Some(9222)
        );
    }

    #[test]
    fn listening_refuses_other_hosts() {
        assert_eq!(
            parse_listening("WebDriver BiDi listening on ws://10.0.0.5:9222"),
            None
        );
        // doteml connects to 127.0.0.1 only, so another loopback name doesn't count.
        assert_eq!(
            parse_listening("WebDriver BiDi listening on ws://localhost:9222"),
            None
        );
        assert_eq!(
            parse_listening("WebDriver BiDi listening on ws://[::1]:9222"),
            None
        );
        assert_eq!(parse_listening("nothing yet"), None);
        assert_eq!(
            parse_listening("WebDriver BiDi listening on ws://127.0.0.1:"),
            None
        );
    }

    #[test]
    fn versions() {
        assert_eq!(parse_major("133.0.3"), Some(133));
        assert_eq!(parse_major("140.5.0esr"), Some(140));
        assert_eq!(parse_major(""), None);
    }

    #[test]
    fn prefs_are_valid_user_js() {
        let js = user_js();
        assert!(js.contains("user_pref(\"toolkit.telemetry.enabled\", false);"));
        assert!(js.contains("user_pref(\"browser.startup.homepage\", \"about:blank\");"));
        assert_eq!(js.lines().count(), PREFS.len());
    }
}
