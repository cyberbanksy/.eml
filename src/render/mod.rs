//! Rendering backends: Chrome/Edge over DevTools and Firefox over WebDriver BiDi
//! everywhere, WebKit on macOS.

use std::path::Path;
use std::time::Duration;

use crate::browser::{DOWNLOAD_URL, MIN_VERSION, parse_major};
use crate::error::{Error, Result};
use crate::page::PdfPage;

mod chrome;
mod gecko;
#[cfg(target_os = "macos")]
mod webkit;

/// How long the Chrome and Firefox backends wait for the body's images and web fonts
/// to load again after the body leaves its frame. They are `data:` URLs, so this is
/// decoding time only.
pub(crate) const IMAGE_RELOAD_WAIT: Duration = Duration::from_secs(5);

/// How long a backend waits for the browser to print the PDF or capture the image.
/// This step grows with the message (a long email with many large images), and on a
/// busy or slow machine it can take far longer than any other command, so it gets its
/// own limit instead of the browser's 30 or 60 seconds per command.
pub(crate) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, clap::ValueEnum)]
pub enum BackendChoice {
    /// WebKit on macOS, Chrome/Edge elsewhere; Firefox when neither is available
    #[default]
    Auto,
    Chrome,
    Webkit,
    /// Firefox, LibreWolf or another Gecko browser
    #[value(alias = "gecko")]
    Firefox,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderFormat {
    Pdf,
    Png,
    Jpg,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    pub allow_remote: bool,
    pub backend: BackendChoice,
    /// How long to wait for the page (and any allowed remote images) to load.
    pub timeout: Duration,
    /// PDF paper. Screenshots ignore it. The default is US Letter portrait.
    pub page: PdfPage,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            allow_remote: false,
            backend: BackendChoice::Auto,
            timeout: Duration::from_secs(15),
            page: PdfPage::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct BackendInfo {
    pub name: &'static str,
    pub executable: String,
    pub product: String,
    /// How doteml talks to the engine, as shown by `doteml doctor`.
    pub control: &'static str,
}

pub(crate) trait Backend {
    fn info(&self) -> BackendInfo;
    fn render(&mut self, html: &str, output: &Path, fmt: RenderFormat, quality: u8) -> Result<()>;
}

/// One browser engine, reused across a batch of conversions.
pub struct Renderer {
    backend: Box<dyn Backend>,
}

impl Renderer {
    pub fn new(opts: RenderOptions) -> Result<Renderer> {
        let backend: Box<dyn Backend> = match opts.backend {
            BackendChoice::Chrome => Box::new(chrome::ChromeBackend::new(opts)?),
            BackendChoice::Webkit => webkit_backend(opts)?,
            BackendChoice::Firefox => Box::new(gecko::GeckoBackend::new(opts)?),
            BackendChoice::Auto => {
                if cfg!(target_os = "macos") {
                    match webkit_backend(opts) {
                        Ok(b) => b,
                        Err(e) => {
                            eprintln!("webkit backend unavailable ({e}); falling back to chrome");
                            chrome_or_firefox(opts)?
                        }
                    }
                } else {
                    chrome_or_firefox(opts)?
                }
            }
        };
        Ok(Renderer { backend })
    }

    pub fn info(&self) -> BackendInfo {
        self.backend.info()
    }

    pub fn render(
        &mut self,
        html: &str,
        output: &Path,
        fmt: RenderFormat,
        quality: u8,
    ) -> Result<()> {
        self.backend.render(html, output, fmt, quality)
    }
}

/// Chrome/Edge, or Firefox when no Chromium browser is installed. A `DOTEML_BROWSER`
/// that names a missing or unusable browser is reported, not silently replaced.
fn chrome_or_firefox(opts: RenderOptions) -> Result<Box<dyn Backend>> {
    let chose_browser = std::env::var_os("DOTEML_BROWSER").is_some_and(|v| !v.is_empty());
    match chrome::ChromeBackend::new(opts) {
        Ok(b) => Ok(Box::new(b)),
        Err(chrome_err @ Error::BrowserNotFound(_)) if !chose_browser => {
            match gecko::GeckoBackend::new(opts) {
                Ok(b) => Ok(Box::new(b)),
                // Neither browser: the Chrome message names the usual fix.
                Err(Error::BrowserNotFound(_)) => Err(chrome_err),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

/// JPEG stores each dimension in 16 bits, so taller images cannot be encoded.
const JPEG_MAX_HEIGHT: f64 = 65_535.0;

/// Refuse an image the format cannot hold, before spending time rendering it.
pub(crate) fn check_image_height(fmt: RenderFormat, height: f64) -> Result<()> {
    if fmt == RenderFormat::Jpg && height > JPEG_MAX_HEIGHT {
        return Err(Error::Backend(format!(
            "the email is {height:.0} px tall; JPG allows at most 65,535 px (use -f png or -f pdf)"
        )));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn webkit_backend(opts: RenderOptions) -> Result<Box<dyn Backend>> {
    Ok(Box::new(webkit::WebKitBackend::new(opts)?))
}

#[cfg(not(target_os = "macos"))]
fn webkit_backend(_opts: RenderOptions) -> Result<Box<dyn Backend>> {
    Err(Error::Backend(
        "the webkit backend is only available on macOS".into(),
    ))
}

pub fn check_version(product: &str, executable: &Path) -> Result<()> {
    match parse_major(product) {
        Some(major) if major < MIN_VERSION => Err(Error::BrowserNotFound(format!(
            "{product} at {} is too old (need {MIN_VERSION}+).\n  Update it, or install Google Chrome: {DOWNLOAD_URL}",
            executable.display()
        ))),
        _ => Ok(()),
    }
}

/// `file://` URL for a local path (forward slashes, percent-encoded, Windows drive aware).
pub(crate) fn file_url(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut s = path.to_string_lossy().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let mut out = String::from("file://");
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpg_height_limit() {
        assert!(check_image_height(RenderFormat::Jpg, 65_535.0).is_ok());
        let err = check_image_height(RenderFormat::Jpg, 65_536.0).unwrap_err();
        assert!(err.to_string().contains("65,535"));
        assert!(check_image_height(RenderFormat::Png, 200_000.0).is_ok());
        assert!(check_image_height(RenderFormat::Pdf, 200_000.0).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn file_url_unix() {
        assert_eq!(
            file_url(Path::new("/tmp/a b/é.html")),
            "file:///tmp/a%20b/%C3%A9.html"
        );
    }

    #[cfg(windows)]
    #[test]
    fn file_url_windows() {
        assert_eq!(
            file_url(Path::new(r"C:\Users\A B\x.html")),
            "file:///C:/Users/A%20B/x.html"
        );
    }
}
