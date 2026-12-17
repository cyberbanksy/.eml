//! Firefox (and other Gecko browsers) over WebDriver BiDi.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

use super::{
    Backend, BackendInfo, CAPTURE_TIMEOUT, IMAGE_RELOAD_WAIT, RenderFormat, RenderOptions,
    check_image_height, file_url,
};
use crate::bidi::{Firefox, parse_major};
use crate::browser::{FIREFOX_DOWNLOAD_URL, FIREFOX_MIN_VERSION, find_firefox};
use crate::error::{Error, Result};
use crate::fsutil::{private_tempdir, write_output, write_private};
use crate::html::{PENDING_SCRIPT, RESIZE_SCRIPT, UNFRAME_SCRIPT};
use crate::page::PDF_MARGIN_CM;

/// Remote request destinations [`RenderOptions::allow_remote`] permits (Fetch
/// `destination` values). doteml's own conversions never set it.
const REMOTE_DESTINATIONS: [&str; 3] = ["image", "style", "font"];
/// Firefox's first start on Windows (new profile, software compositor) can take well
/// over Chrome's 30 seconds.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) struct GeckoBackend {
    browser: Firefox,
    opts: RenderOptions,
    executable: String,
    product: String,
}

/// Refuse a Firefox too old for the BiDi commands doteml uses.
pub fn check_firefox_version(version: &str, executable: &Path) -> Result<()> {
    match parse_major(version) {
        Some(major) if major < FIREFOX_MIN_VERSION => Err(Error::BrowserNotFound(format!(
            "Firefox {version} at {} is too old (need {FIREFOX_MIN_VERSION}+).\n  \
             Update it: {FIREFOX_DOWNLOAD_URL}",
            executable.display()
        ))),
        _ => Ok(()),
    }
}

impl GeckoBackend {
    pub fn new(opts: RenderOptions) -> Result<Self> {
        let exe = find_firefox()?;
        let browser = Firefox::launch(&exe, LAUNCH_TIMEOUT).map_err(|e| snap_hint(&exe, e))?;
        check_firefox_version(&browser.browser_version, &exe)?;
        let product = format!(
            "{} {}",
            capitalize(&browser.browser_name),
            browser.browser_version
        );
        Ok(Self {
            browser,
            opts,
            executable: exe.display().to_string(),
            product,
        })
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Snap packages run with a private /tmp, so they cannot open doteml's profile there.
fn snap_hint(exe: &Path, err: Error) -> Error {
    let real = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    if real.starts_with("/snap") || exe.starts_with("/snap") {
        return Error::Backend(format!(
            "{err}\n  This looks like the Snap package of Firefox, which cannot read doteml's \
             temporary profile. Install Firefox from Mozilla's tarball or apt repository, or \
             point DOTEML_FIREFOX at it."
        ));
    }
    err
}

/// Whether the browser may load `url`. Only the email page itself and inline data
/// loads; with `allow_remote`, also remote images, stylesheets and fonts. A request
/// without a destination is refused.
pub(crate) fn allowed(url: &str, doc_url: &str, destination: &str, allow_remote: bool) -> bool {
    url == doc_url
        || url.starts_with("data:")
        || url.starts_with("about:")
        || (allow_remote
            && (url.starts_with("http:") || url.starts_with("https:"))
            && REMOTE_DESTINATIONS.contains(&destination))
}

/// Request and setup tracing for diagnosing Firefox (`DOTEML_DEBUG=1`).
fn trace(stage: &str) {
    if std::env::var_os("DOTEML_DEBUG").is_some() {
        eprintln!("[firefox] {stage}");
    }
}

fn decode(data: &Value) -> Result<Vec<u8>> {
    let encoded = data["data"].as_str().unwrap_or_default();
    if encoded.is_empty() {
        return Err(Error::Backend(
            "the browser returned an empty render".into(),
        ));
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| Error::Backend(format!("Bad render output: {e}")))
}

/// The number a `script.evaluate` returned.
fn number(result: &Value) -> Result<f64> {
    if result["type"] == "exception" {
        let text = result["exceptionDetails"]["text"]
            .as_str()
            .unwrap_or("script failed");
        return Err(Error::Backend(format!("Firefox: {text}")));
    }
    result["result"]["value"]
        .as_f64()
        .ok_or_else(|| Error::Backend("Firefox: page size unavailable".into()))
}

/// Move the message body out of its frame so it breaks between lines across PDF
/// pages (see [`UNFRAME_SCRIPT`]), then give its images and web fonts, which load
/// again from their `data:` URLs, up to [`IMAGE_RELOAD_WAIT`]. If the move fails the
/// frame stays.
fn unframe(b: &mut Firefox, context: &str) -> Result<()> {
    let evaluate = |b: &mut Firefox, expression: &str| {
        b.send(
            "script.evaluate",
            json!({"expression": expression, "target": {"context": context},
                   "awaitPromise": false}),
        )
    };
    let start = Instant::now();
    let state = evaluate(b, UNFRAME_SCRIPT)?;
    if state["result"]["value"].as_str() != Some("ok") {
        trace(&format!("body stays in its frame: {state}"));
        return Ok(());
    }
    let copied = start.elapsed();
    let deadline = Instant::now() + IMAGE_RELOAD_WAIT;
    loop {
        let pending = number(&evaluate(b, PENDING_SCRIPT)?).unwrap_or(0.0);
        let left = deadline.saturating_duration_since(Instant::now());
        if pending == 0.0 || left.is_zero() {
            trace(&format!(
                "body copied out of its frame in {} ms, then {} ms for images and fonts \
                 ({pending} still loading)",
                copied.as_millis(),
                (start.elapsed() - copied).as_millis()
            ));
            return Ok(());
        }
        b.pump_until(|| false, left.min(Duration::from_millis(50)))?;
    }
}

impl Backend for GeckoBackend {
    fn info(&self) -> BackendInfo {
        BackendInfo {
            name: "firefox",
            executable: self.executable.clone(),
            product: self.product.clone(),
            control: "port on 127.0.0.1 (one session, held by doteml)",
        }
    }

    fn render(&mut self, html: &str, output: &Path, fmt: RenderFormat, quality: u8) -> Result<()> {
        let dir = private_tempdir("doteml-")?;
        let doc = dir.path().join("email.html");
        write_private(&doc, html.as_bytes())?;
        let doc_url = file_url(&doc);
        let b = &mut self.browser;

        let created = b.send("browsingContext.create", json!({"type": "tab"}))?;
        let context = created["context"].as_str().unwrap_or_default().to_string();
        let subscription = b.send(
            "session.subscribe",
            json!({"events": ["network.beforeRequestSent", "browsingContext.load"],
                   "contexts": [context]}),
        )?;
        let intercept = b.send(
            "network.addIntercept",
            json!({"phases": ["beforeRequestSent"], "contexts": [context]}),
        )?;

        let loaded = Rc::new(Cell::new(false));
        {
            let loaded = loaded.clone();
            let doc_url = doc_url.clone();
            let context = context.clone();
            let allow_remote = self.opts.allow_remote;
            b.on(Box::new(move |msg: &Value| {
                let p = &msg["params"];
                match msg["method"].as_str() {
                    Some("browsingContext.load") => {
                        if p["context"].as_str() == Some(context.as_str())
                            && p["url"].as_str().is_some_and(|u| !u.starts_with("about:"))
                        {
                            loaded.set(true);
                        }
                        vec![]
                    }
                    // Requests from the body frame carry the frame's own context id, so
                    // every request our intercept blocked is answered, whatever its frame.
                    Some("network.beforeRequestSent") if p["isBlocked"] == true => {
                        let request = p["request"]["request"].clone();
                        let url = p["request"]["url"].as_str().unwrap_or_default();
                        let dest = p["request"]["destination"].as_str().unwrap_or_default();
                        let ok = allowed(url, &doc_url, dest, allow_remote);
                        trace(&format!(
                            "{} {dest} {url}",
                            if ok { "allow" } else { "block" }
                        ));
                        let method = if ok {
                            "network.continueRequest"
                        } else {
                            "network.failRequest"
                        };
                        vec![(method.into(), json!({"request": request}))]
                    }
                    _ => vec![],
                }
            }));
        }

        let result = (|| -> Result<Vec<u8>> {
            // Scripts in the email never run (sandboxed frame, CSP); this also stops the
            // page's own sizing script, so the fit below is the only script that runs.
            // Older Firefox lacks the command: the sandbox and CSP still apply.
            if let Err(e) = b.send(
                "emulation.setScriptingEnabled",
                json!({"enabled": false, "contexts": [context]}),
            ) {
                trace(&format!("scripting stays on: {e}"));
            }
            b.send(
                "browsingContext.setViewport",
                json!({"context": context, "viewport": {"width": 800, "height": 600},
                       "devicePixelRatio": 1}),
            )?;
            let started = Instant::now();
            b.send(
                "browsingContext.navigate",
                json!({"context": context, "url": doc_url, "wait": "none"}),
            )?;
            // Render whatever loaded; a slow remote image shouldn't fail the job.
            let flag = loaded.clone();
            b.pump_until(move || flag.get(), self.opts.timeout)?;
            trace(&format!(
                "{} KB page loaded in {} ms",
                html.len() / 1024,
                started.elapsed().as_millis()
            ));
            unframe(b, &context)?;
            let height = number(&b.send(
                "script.evaluate",
                json!({"expression": RESIZE_SCRIPT, "target": {"context": context},
                       "awaitPromise": false}),
            )?)?;

            let started = Instant::now();
            let data = match fmt {
                RenderFormat::Pdf => {
                    let (width, height) = self.opts.page.centimetres();
                    let m = PDF_MARGIN_CM;
                    b.send_within(
                        "browsingContext.print",
                        json!({"context": context, "background": true, "shrinkToFit": true,
                               "orientation": self.opts.page.gecko_orientation(),
                               "page": {"width": width, "height": height},
                               "margin": {"top": m, "bottom": m, "left": m, "right": m}}),
                        CAPTURE_TIMEOUT,
                    )?
                }
                RenderFormat::Png | RenderFormat::Jpg => {
                    let width = number(&b.send(
                        "script.evaluate",
                        json!({"expression": "Math.ceil(document.documentElement.scrollWidth)",
                               "target": {"context": context}, "awaitPromise": false}),
                    )?)?;
                    let w = width.ceil().max(1.0);
                    let h = height.ceil().max(1.0);
                    check_image_height(fmt, h)?;
                    let format = if fmt == RenderFormat::Png {
                        json!({"type": "image/png"})
                    } else {
                        json!({"type": "image/jpeg", "quality": f64::from(quality) / 100.0})
                    };
                    b.send_within(
                        "browsingContext.captureScreenshot",
                        json!({"context": context, "origin": "document", "format": format,
                               "clip": {"type": "box", "x": 0, "y": 0, "width": w, "height": h}}),
                        CAPTURE_TIMEOUT,
                    )?
                }
            };
            trace(&format!("rendered in {} ms", started.elapsed().as_millis()));
            decode(&data)
        })();

        // Close the tab while the intercept and its handler are still in place, so no
        // late request slips through unchecked.
        let _ = b.send("browsingContext.close", json!({"context": context}));
        b.off();
        let _ = b.send(
            "network.removeIntercept",
            json!({"intercept": intercept["intercept"]}),
        );
        if let Some(id) = subscription["subscription"].as_str() {
            let _ = b.send("session.unsubscribe", json!({"subscriptions": [id]}));
        }
        write_output(output, &result?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_policy() {
        let doc = "file:///tmp/x/email.html";
        assert!(allowed(doc, doc, "document", false));
        assert!(allowed("data:image/png;base64,AA", doc, "image", false));
        assert!(!allowed("https://t.example/p.gif", doc, "image", false));
        assert!(allowed("https://t.example/p.gif", doc, "image", true));
        assert!(allowed("http://t.example/s.css", doc, "style", true));
        assert!(allowed("https://t.example/f.woff2", doc, "font", true));
        // Remote documents, scripts, frames and unlabelled requests stay blocked.
        assert!(!allowed("https://t.example/", doc, "document", true));
        assert!(!allowed("https://t.example/a.js", doc, "script", true));
        assert!(!allowed("https://t.example/p.gif", doc, "", true));
        assert!(!allowed("file:///etc/passwd", doc, "image", true));
    }

    #[test]
    fn version_floor() {
        let exe = Path::new("/fake/firefox");
        assert!(check_firefox_version("115.0", exe).is_err());
        assert!(check_firefox_version(&format!("{FIREFOX_MIN_VERSION}.0"), exe).is_ok());
        assert!(check_firefox_version("146.0.1", exe).is_ok());
    }

    #[test]
    fn evaluate_results() {
        assert_eq!(
            number(&json!({"type": "success", "result": {"type": "number", "value": 1234}}))
                .unwrap(),
            1234.0
        );
        assert!(number(&json!({"type": "exception", "exceptionDetails": {"text": "x"}})).is_err());
        assert!(decode(&json!({"data": ""})).is_err());
    }
}
