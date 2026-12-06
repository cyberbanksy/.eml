use std::path::{Path, PathBuf};

use crate::attachments::extract_attachments;
use crate::error::{Error, Result};
use crate::fsutil::{reject_symlink, write_output};
use crate::html;
use crate::msg::parse_msg_bytes;
use crate::page::PdfPage;
use crate::parser::parse_eml_bytes;
use crate::pdfmeta::{EmlSource, write_pdf_metadata};
use crate::remote::{self, RemoteMode};
use crate::render::{BackendChoice, RenderFormat, RenderOptions, Renderer};

pub const FORMATS: [&str; 4] = ["pdf", "png", "jpg", "html"];

/// Inputs (`.eml` or `.msg`) above this size are refused: every attachment is
/// held in memory and inline images are base64-expanded, so memory use is a
/// multiple of it.
pub const MAX_EML_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, clap::ValueEnum)]
pub enum Format {
    #[default]
    Pdf,
    Png,
    Jpg,
    Html,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Html => "html",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConvertOptions {
    pub format: Format,
    pub quality: u8,
    /// Which remote images doteml fetches and inlines. The browser itself never
    /// loads a remote URL, whatever the mode.
    pub remote: RemoteMode,
    pub backend: BackendChoice,
    /// Paper for PDF output. PNG, JPG, and HTML ignore it.
    pub page: PdfPage,
    /// Directory for non-inline attachments. `None` leaves them in the email only.
    pub extract_dir: Option<PathBuf>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            format: Format::Pdf,
            quality: 85,
            remote: RemoteMode::BlockTrackers,
            backend: BackendChoice::Auto,
            page: PdfPage::default(),
            extract_dir: None,
        }
    }
}

impl ConvertOptions {
    pub(crate) fn render_options(&self) -> RenderOptions {
        RenderOptions {
            // Remote images are inlined before render; the browser stays offline.
            allow_remote: false,
            backend: self.backend,
            page: self.page,
            ..Default::default()
        }
    }
}

/// One finished conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub path: PathBuf,
    /// Non-inline attachments written for this email, when extraction was asked for.
    pub attachments: Vec<PathBuf>,
    /// Tracking pixels removed before render.
    pub blocked_pixels: usize,
    /// Remote images left out because fetching them failed or timed out.
    pub failed_images: usize,
}

/// Whether the email at `input` refers to remote images or styles, which a
/// conversion without `allow_remote` leaves out. `false` if it cannot be read.
pub fn has_remote_content(input: &Path) -> bool {
    let msg = is_msg(input);
    std::fs::metadata(input).is_ok_and(|m| m.len() <= MAX_EML_BYTES)
        && std::fs::read(input).is_ok_and(|raw| {
            let email = if msg {
                parse_msg_bytes(&raw)
            } else {
                parse_eml_bytes(&raw)
            };
            crate::html::has_remote_content(&email)
        })
}

fn is_msg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("msg"))
}

/// Convert one `.eml` or `.msg` file. Pass a shared `renderer` to reuse a browser across files.
pub fn convert(
    input: &Path,
    output: Option<&Path>,
    opts: &ConvertOptions,
    renderer: Option<&mut Renderer>,
) -> Result<Converted> {
    if !input.exists() {
        return Err(Error::NotFound(input.to_path_buf()));
    }
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("");
    let msg = ext.eq_ignore_ascii_case("msg");
    if !ext.eq_ignore_ascii_case("eml") && !msg {
        let shown = if input.is_dir() {
            "a directory".into()
        } else if ext.is_empty() {
            "a file with no extension".into()
        } else {
            format!(".{ext}")
        };
        return Err(Error::NotEml(shown));
    }
    let output = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| input.with_extension(opts.format.extension()));

    let size = std::fs::metadata(input)?.len();
    if size > MAX_EML_BYTES {
        return Err(Error::TooLarge {
            size,
            limit: MAX_EML_BYTES,
        });
    }
    reject_symlink(&output)?;

    let raw = std::fs::read(input)?;
    let eml = if msg {
        parse_msg_bytes(&raw)
    } else {
        parse_eml_bytes(&raw)
    };
    let fragment = html::body_fragment(&eml);
    let prepared = remote::prepare(&fragment, opts.remote);
    // The page policy stays closed to the web. Fetched pictures are inlined, and
    // one that could not be fetched is left out: opening the policy for it would
    // also load every URL the fetcher never checked (trackers, private addresses).
    let html = html::assemble(
        &eml,
        &prepared.fragment,
        false,
        prepared.blocked,
        prepared.failed,
    );

    let fmt = match opts.format {
        Format::Html => {
            write_output(&output, html.as_bytes())?;
            return finish(output, &eml, opts, &prepared);
        }
        Format::Pdf => RenderFormat::Pdf,
        Format::Png => RenderFormat::Png,
        Format::Jpg => RenderFormat::Jpg,
    };
    match renderer {
        Some(r) => {
            r.render(&html, &output, fmt, opts.quality)?;
        }
        None => {
            let mut r = Renderer::new(opts.render_options())?;
            r.render(&html, &output, fmt, opts.quality)?;
        }
    }
    if fmt == RenderFormat::Pdf {
        let file_name = input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(if msg { "message.msg" } else { "message.eml" });
        write_pdf_metadata(
            &output,
            &eml,
            EmlSource {
                bytes: &raw,
                file_name,
            },
        )?;
    }
    finish(output, &eml, opts, &prepared)
}

fn finish(
    path: PathBuf,
    eml: &crate::parser::ParsedEmail,
    opts: &ConvertOptions,
    prepared: &remote::Prepared,
) -> Result<Converted> {
    let attachments = match &opts.extract_dir {
        Some(dir) => extract_attachments(eml, dir)?,
        None => Vec::new(),
    };
    Ok(Converted {
        path,
        attachments,
        blocked_pixels: prepared.blocked,
        failed_images: prepared.failed,
    })
}
