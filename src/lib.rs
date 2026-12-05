//! Convert `.eml` email files to PDF, PNG, JPG, or HTML.

pub mod attachments;
pub mod bidi;
pub mod browser;
pub mod cdp;
pub mod cli;
pub mod convert;
pub mod error;
pub mod fsutil;
pub mod html;
pub mod integrations;
pub mod page;
pub mod parser;
pub mod pdfmeta;
pub mod render;
#[cfg(target_os = "macos")]
pub mod services_prefs;
pub mod verify;
pub(crate) mod ws;

pub use convert::{ConvertOptions, Converted, Format, convert};
pub use error::{Error, Result};
pub use page::{Orientation, PageSize, PdfPage};
pub use parser::{Attachment, ParsedEmail, parse_eml, parse_eml_bytes};
pub use render::{BackendChoice, RenderOptions, Renderer};
