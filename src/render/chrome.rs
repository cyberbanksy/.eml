use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

use super::{
    Backend, BackendInfo, IMAGE_RELOAD_WAIT, RenderFormat, RenderOptions, check_image_height,
    check_version, file_url,
};
use crate::browser::find_browser;
use crate::cdp::Browser;
use crate::error::{Error, Result};
use crate::fsutil::{private_tempdir, write_output, write_private};
use crate::html::{PENDING_SCRIPT, RESIZE_SCRIPT, UNFRAME_SCRIPT};
use crate::page::PDF_MARGIN_INCHES;

const REMOTE_TYPES: [&str; 3] = ["Image", "Stylesheet", "Font"];
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct ChromeBackend {
    browser: Browser,
    opts: RenderOptions,
    executable: String,
    product: String,
}

impl ChromeBackend {
    pub fn new(opts: RenderOptions) -> Result<Self> {
        let exe = find_browser()?;
        let mut browser = Browser::launch(&exe, LAUNCH_TIMEOUT)?;
        let version = browser.send("Browser.getVersion", json!({}), None)?;
        let product = version["product"].as_str().unwrap_or_default().to_string();
        check_version(&product, &exe)?;
        Ok(Self {
            browser,
            opts,
            executable: exe.display().to_string(),
            product,
        })
    }
}

/// Render-stage tracing (`DOTEML_DEBUG=1`).
fn trace(stage: &str) {
    if std::env::var_os("DOTEML_DEBUG").is_some() {
        eprintln!("[chrome] {stage}");
    }
}

/// Move the message body out of its frame so it breaks between lines across PDF
/// pages (see [`UNFRAME_SCRIPT`]), then give its images and web fonts, which load
/// again from their `data:` URLs, up to [`IMAGE_RELOAD_WAIT`]. If the move fails the
/// frame stays.
fn unframe(b: &mut Browser, s: Option<&str>) -> Result<()> {
    let start = Instant::now();
    let state = b.send(
        "Runtime.evaluate",
        json!({"expression": UNFRAME_SCRIPT, "returnByValue": true}),
        s,
    )?;
    if state["result"]["value"].as_str() != Some("ok") {
        trace(&format!("body stays in its frame: {state}"));
        return Ok(());
    }
    let copied = start.elapsed();
    let deadline = Instant::now() + IMAGE_RELOAD_WAIT;
    loop {
        let pending = b.send(
            "Runtime.evaluate",
            json!({"expression": PENDING_SCRIPT, "returnByValue": true}),
            s,
        )?;
        let left = deadline.saturating_duration_since(Instant::now());
        let pending = pending["result"]["value"].as_u64().unwrap_or(0);
        if pending == 0 || left.is_zero() {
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

fn allowed(url: &str, doc_url: &str, resource_type: &str, allow_remote: bool) -> bool {
    url == doc_url
        || url.starts_with("data:")
        || url.starts_with("about:")
        || (allow_remote
            && (url.starts_with("http:") || url.starts_with("https:"))
            && REMOTE_TYPES.contains(&resource_type))
}

impl Backend for ChromeBackend {
    fn info(&self) -> BackendInfo {
        BackendInfo {
            name: "chrome",
            executable: self.executable.clone(),
            product: self.product.clone(),
            control: match self.browser.transport_name() {
                "pipe" => "private pipe",
                _ => "port on 127.0.0.1 (other accounts on this machine can reach it)",
            },
        }
    }

    fn render(&mut self, html: &str, output: &Path, fmt: RenderFormat, quality: u8) -> Result<()> {
        let dir = private_tempdir("doteml-")?;
        let doc = dir.path().join("email.html");
        write_private(&doc, html.as_bytes())?;
        let doc_url = file_url(&doc);
        let b = &mut self.browser;

        let target = b.send("Target.createTarget", json!({"url": "about:blank"}), None)?;
        let target_id = target["targetId"].as_str().unwrap_or_default().to_string();
        let attached = b.send(
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
            None,
        )?;
        let session = attached["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_string();

        let loaded = Rc::new(Cell::new(false));
        {
            let loaded = loaded.clone();
            let doc_url = doc_url.clone();
            let allow_remote = self.opts.allow_remote;
            b.on(
                &session,
                Box::new(move |msg: &Value| match msg["method"].as_str() {
                    Some("Page.loadEventFired") => {
                        loaded.set(true);
                        vec![]
                    }
                    Some("Fetch.requestPaused") => {
                        let p = &msg["params"];
                        let id = p["requestId"].clone();
                        let url = p["request"]["url"].as_str().unwrap_or_default();
                        let rtype = p["resourceType"].as_str().unwrap_or_default();
                        if allowed(url, &doc_url, rtype, allow_remote) {
                            vec![("Fetch.continueRequest".into(), json!({"requestId": id}))]
                        } else {
                            vec![(
                                "Fetch.failRequest".into(),
                                json!({"requestId": id, "errorReason": "BlockedByClient"}),
                            )]
                        }
                    }
                    _ => vec![],
                }),
            );
        }

        let result = (|| -> Result<Vec<u8>> {
            let s = Some(session.as_str());
            b.send(
                "Fetch.enable",
                json!({"patterns": [{"urlPattern": "*"}]}),
                s,
            )?;
            b.send("Page.enable", json!({}), s)?;
            b.send(
                "Emulation.setScriptExecutionDisabled",
                json!({"value": true}),
                s,
            )?;
            b.send(
                "Emulation.setDeviceMetricsOverride",
                json!({"width": 800, "height": 600, "deviceScaleFactor": 1, "mobile": false}),
                s,
            )?;
            let started = Instant::now();
            b.send("Page.navigate", json!({"url": doc_url}), s)?;
            // Render whatever loaded; a slow remote image shouldn't fail the job.
            let flag = loaded.clone();
            b.pump_until(move || flag.get(), self.opts.timeout)?;
            trace(&format!(
                "{} KB page loaded in {} ms",
                html.len() / 1024,
                started.elapsed().as_millis()
            ));
            // Page scripts are off, but DevTools can still evaluate.
            // TEMPORARY macOS print-time experiment; removed before merge.
            let exp = std::env::var("DOTEML_EXPERIMENT").unwrap_or_default();
            if exp != "noframe" {
                unframe(b, s)?;
            }
            if exp == "decode" {
                let t = Instant::now();
                let r = b.send(
                    "Runtime.evaluate",
                    json!({"expression": "(function(){var o=document.getElementById('doteml-msg');\
var r=o&&o.firstChild&&o.firstChild.shadowRoot;if(!r)return Promise.resolve(-1);\
return Promise.all(Array.from(r.querySelectorAll('img')).map(function(i){\
return i.decode().catch(function(){})})).then(function(a){return a.length})})()",
                           "awaitPromise": true, "returnByValue": true}),
                    s,
                )?;
                trace(&format!(
                    "decoded {} images in {} ms",
                    r["result"]["value"],
                    t.elapsed().as_millis()
                ));
            }
            if exp == "nocontain" {
                b.send(
                    "Runtime.evaluate",
                    json!({"expression": "document.getElementById('doteml-msg').style.contain='none'"}),
                    s,
                )?;
            }
            b.send(
                "Runtime.evaluate",
                json!({"expression": RESIZE_SCRIPT, "returnByValue": true}),
                s,
            )?;

            let started = Instant::now();
            let data = match fmt {
                RenderFormat::Pdf => {
                    let (paper_width, paper_height) = self.opts.page.inches();
                    let m = PDF_MARGIN_INCHES;
                    b.send(
                        "Page.printToPDF",
                        json!({"printBackground": true,
                               "paperWidth": paper_width, "paperHeight": paper_height,
                               "landscape": self.opts.page.landscape(),
                               "marginTop": m, "marginBottom": m, "marginLeft": m, "marginRight": m}),
                        s,
                    )?
                }
                RenderFormat::Png | RenderFormat::Jpg => {
                    let metrics = b.send("Page.getLayoutMetrics", json!({}), s)?;
                    let size = if metrics["cssContentSize"].is_object() {
                        &metrics["cssContentSize"]
                    } else {
                        &metrics["contentSize"]
                    };
                    let w = size["width"].as_f64().unwrap_or(800.0).ceil().max(1.0);
                    let h = size["height"].as_f64().unwrap_or(600.0).ceil().max(1.0);
                    check_image_height(fmt, h)?;
                    let mut params = json!({
                        "format": if fmt == RenderFormat::Png { "png" } else { "jpeg" },
                        "captureBeyondViewport": true,
                        "clip": {"x": 0, "y": 0, "width": w, "height": h, "scale": 1},
                    });
                    if fmt == RenderFormat::Jpg {
                        params["quality"] = json!(quality);
                    }
                    // Chrome occasionally has no frame ready on a busy machine; retry once.
                    match b.send("Page.captureScreenshot", params.clone(), s) {
                        Err(Error::Cdp(msg)) if msg.contains("Unable to capture screenshot") => {
                            b.pump_until(|| false, Duration::from_millis(500))?;
                            b.send("Page.captureScreenshot", params, s)?
                        }
                        other => other?,
                    }
                }
            };
            trace(&format!("rendered in {} ms", started.elapsed().as_millis()));
            // Chrome answers an image it cannot encode with empty data, not an error.
            let encoded = data["data"].as_str().unwrap_or_default();
            if encoded.is_empty() {
                return Err(Error::Cdp("the browser returned an empty render".into()));
            }
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|e| Error::Cdp(format!("Bad render output: {e}")))
        })();

        b.off(&session);
        let _ = b.send("Target.closeTarget", json!({"targetId": target_id}), None);
        write_output(output, &result?)?;
        Ok(())
    }
}
