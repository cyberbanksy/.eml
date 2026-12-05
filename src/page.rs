//! PDF paper size. The default is US Letter portrait, which is what the Chrome
//! and Firefox backends already produced.

/// Portrait width and height of a named paper size.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, clap::ValueEnum)]
pub enum PageSize {
    /// US Letter, 8.5 × 11 in.
    #[default]
    Letter,
    /// ISO A4, 210 × 297 mm.
    A4,
    /// US Legal, 8.5 × 14 in.
    Legal,
    /// ISO A3, 297 × 420 mm.
    A3,
    /// ISO A5, 148 × 210 mm.
    A5,
}

/// Which edge of the paper is the width.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, clap::ValueEnum)]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

/// Paper size and orientation for one PDF render.
///
/// Width and height here are the portrait measurements. Chrome's `landscape`
/// flag and Firefox's `orientation` rotate them; the numbers are not swapped
/// in advance, or the page would rotate twice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PdfPage {
    pub size: PageSize,
    pub orientation: Orientation,
}

impl Default for PdfPage {
    fn default() -> Self {
        Self {
            size: PageSize::Letter,
            orientation: Orientation::Portrait,
        }
    }
}

/// Margin on each edge. 0.4 in is what both browser backends already used.
pub const PDF_MARGIN_INCHES: f64 = 0.4;
/// 0.4 in in the centimetres Firefox's print command expects.
pub const PDF_MARGIN_CM: f64 = 1.016;

impl PageSize {
    /// Portrait width and height in inches (Chrome `Page.printToPDF`).
    pub fn inches(self) -> (f64, f64) {
        match self {
            // The same literals the Chrome backend used to hard-code, so the
            // default page is unchanged down to the float.
            Self::Letter => (8.5, 11.0),
            Self::Legal => (8.5, 14.0),
            Self::A4 => (210.0 / 25.4, 297.0 / 25.4),
            Self::A3 => (297.0 / 25.4, 420.0 / 25.4),
            Self::A5 => (148.0 / 25.4, 210.0 / 25.4),
        }
    }

    /// Portrait width and height in centimetres (Firefox `browsingContext.print`).
    pub fn centimetres(self) -> (f64, f64) {
        match self {
            // 8.5 in and 11 in, matching the old `PAGE_WIDTH_CM` / `PAGE_HEIGHT_CM`.
            Self::Letter => (21.59, 27.94),
            Self::Legal => (21.59, 35.56),
            Self::A4 => (21.0, 29.7),
            Self::A3 => (29.7, 42.0),
            Self::A5 => (14.8, 21.0),
        }
    }
}

impl PdfPage {
    pub fn inches(self) -> (f64, f64) {
        self.size.inches()
    }

    pub fn centimetres(self) -> (f64, f64) {
        self.size.centimetres()
    }

    pub fn landscape(self) -> bool {
        self.orientation == Orientation::Landscape
    }

    /// `browsingContext.print` orientation.
    pub fn gecko_orientation(self) -> &'static str {
        if self.landscape() {
            "landscape"
        } else {
            "portrait"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_us_letter_portrait() {
        let page = PdfPage::default();
        assert_eq!(page.inches(), (8.5, 11.0));
        assert_eq!(page.centimetres(), (21.59, 27.94));
        assert!(!page.landscape());
        assert_eq!(page.gecko_orientation(), "portrait");
    }

    #[test]
    fn landscape_flag_does_not_swap_the_numbers() {
        // The browser rotates. Swapping here as well would turn the page twice.
        let page = PdfPage {
            size: PageSize::A4,
            orientation: Orientation::Landscape,
        };
        assert_eq!(page.centimetres(), (21.0, 29.7));
        assert!(page.landscape());
        assert_eq!(page.gecko_orientation(), "landscape");
    }

    #[test]
    fn iso_sizes_match_millimetres() {
        assert_eq!(PageSize::A3.centimetres(), (29.7, 42.0));
        assert_eq!(PageSize::A5.centimetres(), (14.8, 21.0));
        assert_eq!(PageSize::Legal.inches(), (8.5, 14.0));
        let (w, h) = PageSize::A4.inches();
        assert!((w - 210.0 / 25.4).abs() < f64::EPSILON);
        assert!((h - 297.0 / 25.4).abs() < f64::EPSILON);
    }
}
