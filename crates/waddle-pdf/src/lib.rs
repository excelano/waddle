//! A PDF written from a docling `DoclingDocument`.
//!
//! The document is written as ODT, or as ODP when it is a deck, and
//! `odox-pdf` lays that package out with the fonts the machine has.
//! `DESIGN.md` §11 is the reasoning.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

#![forbid(unsafe_code)]

use std::fmt;

use odox_core::doc::{Presentation, TextDocument};
use odox_pdf::{Exportable, Exported, Refusal, Shortfall};
use waddle_core::{DoclingDocument, Language, Output, Reason, Warning, odp, odt};

/// The language a PDF is in where the caller names none: PDF/UA has to name
/// one.
pub const ASSUMED_LANGUAGE: &str = "en-US";

/// What the document does not say about itself.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The language it is in; [`ASSUMED_LANGUAGE`] where there is none.
    pub language: Option<Language>,
    /// The title, where it has no level 1 heading and no name.
    pub title: Option<String>,
}

/// Why there is no PDF.
#[derive(Debug)]
pub enum Error {
    /// The package that is laid out could not be written.
    Package(waddle_core::Error),
    /// That package could not be read.
    Read(odox_core::Error),
    /// The document has nothing to put on a page.
    Empty,
    /// No font on the machine can stand for this family.
    Font(String),
    /// The PDF could not be written, with the reason.
    Writer(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Package(e) => e.fmt(f),
            Error::Read(e) => write!(f, "cannot lay out the document: {e}"),
            Error::Empty => f.write_str("the document has nothing to put on a page"),
            Error::Font(family) => write!(f, "no installed font can stand for {family}"),
            Error::Writer(reason) => write!(f, "cannot write the PDF: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

/// Write a document as a PDF. It is PDF/UA-1 and says so unless a warning says
/// what keeps it from being that.
pub fn write(doc: &DoclingDocument, options: &Options) -> Result<Output, Error> {
    if doc.nodes().is_empty() {
        return Err(Error::Empty);
    }
    let asked = odox_pdf::Options {
        title: title(doc, options),
        language: options
            .language
            .as_ref()
            .map_or_else(|| ASSUMED_LANGUAGE.to_string(), Language::to_string),
        untitled_slide: "Slide {number}".to_string(),
        // No package written here has a date that follows the clock.
        today: (1970, 1, 1),
        creator: Some("waddle".to_string()),
        accept_shortfalls: true,
    };
    let (package, exported) = if odp::is_deck(doc) {
        let package = odp::write_for_layout(doc).map_err(Error::Package)?;
        let deck = Presentation::read(&package.bytes).map_err(Error::Read)?;
        (package, deck.export(&asked))
    } else {
        let package = odt::write(doc).map_err(Error::Package)?;
        let text = TextDocument::read(&package.bytes).map_err(Error::Read)?;
        (package, text.export(&asked))
    };
    let Exported {
        pdf, shortfalls, ..
    } = exported.map_err(|refusal| match refusal {
        Refusal::Empty => Error::Empty,
        Refusal::Font(family) => Error::Font(family),
        other => Error::Writer(other.to_string()),
    })?;
    let mut warnings = package.warnings;
    for shortfall in shortfalls {
        let (node, reason, times) = match shortfall {
            Shortfall::Undescribed(pictures) => ("picture", Reason::Undescribed, pictures),
            Shortfall::Glyph(character) => ("text", Reason::NoGlyph(character), 1),
        };
        warnings.extend(std::iter::repeat_n(Warning { node, reason }, times));
    }
    Ok(Output {
        bytes: pdf,
        warnings,
    })
}

fn title(doc: &DoclingDocument, options: &Options) -> String {
    let name = Some(doc.name.trim()).filter(|name| !name.is_empty());
    waddle_core::title(doc)
        .or_else(|| name.map(str::to_string))
        .or_else(|| options.title.clone())
        .unwrap_or_else(|| "Untitled".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use docling::{DocumentConverter, InputFormat, SourceDocument};
    use waddle_core::Node;
    use waddle_core::docling_core::{CaptionParent, PictureDescription, PictureImage};

    /// A 16 by 12 grey PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x0c, 0x08, 0x02, 0x00, 0x00, 0x00, 0xe4,
        0x85, 0xaa, 0xd6, 0x00, 0x00, 0x00, 0x13, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xb8,
        0x40, 0x22, 0x60, 0x18, 0xd5, 0x30, 0xaa, 0x01, 0x3b, 0x00, 0x00, 0x99, 0xc3, 0xd4, 0x10,
        0x65, 0x6a, 0xad, 0xca, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60,
        0x82,
    ];

    fn count(pdf: &[u8], needle: &str) -> usize {
        let windows = pdf.windows(needle.len());
        windows.filter(|w| *w == needle.as_bytes()).count()
    }

    fn says_pdf_ua(pdf: &[u8]) -> bool {
        count(pdf, "pdfuaid:part") > 0
    }

    fn pages(pdf: &[u8]) -> usize {
        count(pdf, "/Type/Page") - count(pdf, "/Type/Pages")
    }

    fn picture(description: Option<&str>) -> DoclingDocument {
        let mut doc = DoclingDocument::new("t");
        doc.add_heading(1, "Ducks on *ponds*");
        doc.push(Node::Picture {
            caption: None,
            caption_href: None,
            image: Some(PictureImage {
                mimetype: "image/png".into(),
                width: 16,
                height: 12,
                data: PNG.to_vec(),
                dpi: PictureImage::DEFAULT_DPI,
                display_size: None,
            }),
            classification: None,
            description: description.map(PictureDescription::alt_text),
            caption_parent: CaptionParent::Body,
            caption_location: None,
        });
        doc
    }

    #[test]
    fn a_described_picture_is_pdf_ua_with_the_title_language_and_maker() {
        let options = Options {
            language: Some("de-AT".parse().unwrap()),
            title: None,
        };
        let out = write(&picture(Some("A duck")), &options).unwrap();
        assert!(out.bytes.starts_with(b"%PDF-"));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert!(says_pdf_ua(&out.bytes));
        for said in ["Ducks on ponds", "de-AT", "waddle"] {
            assert!(count(&out.bytes, said) > 0, "{said}");
        }
    }

    #[test]
    fn a_picture_with_no_alt_text_makes_an_ordinary_pdf_and_a_warning() {
        let out = write(&picture(None), &Options::default()).unwrap();
        let warnings: Vec<String> = out.warnings.iter().map(Warning::to_string).collect();
        assert_eq!(warnings, ["picture: no alt text, so the PDF is not PDF/UA"]);
        assert!(out.bytes.starts_with(b"%PDF-"));
        assert!(!says_pdf_ua(&out.bytes));
        assert!(count(&out.bytes, ASSUMED_LANGUAGE) > 0);
    }

    #[test]
    fn a_character_no_font_has_is_named() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("a \u{fdd8} b");
        let out = write(&doc, &Options::default()).unwrap();
        assert_eq!(
            out.warnings,
            [Warning {
                node: "text",
                reason: Reason::NoGlyph('\u{fdd8}'),
            }]
        );
        assert!(!says_pdf_ua(&out.bytes));
    }

    #[test]
    fn the_title_is_the_heading_then_the_name_then_the_callers() {
        let options = Options {
            language: None,
            title: Some("From the caller".into()),
        };
        let titled = |name: &str, heading: Option<&str>| {
            let mut doc = DoclingDocument::new(name);
            if let Some(heading) = heading {
                doc.add_heading(1, heading);
            }
            doc.add_paragraph("one");
            title(&doc, &options)
        };
        assert_eq!(titled("name", Some("A **heading**")), "A heading");
        assert_eq!(titled("name", None), "name");
        assert_eq!(titled("", None), "From the caller");
    }

    #[test]
    fn a_deck_has_a_page_for_each_slide() {
        let mut doc = DoclingDocument::new("t");
        for slide in ["One", "Two", "Three"] {
            doc.add_heading(1, slide);
            doc.add_paragraph("text");
        }
        assert_eq!(pages(&write(&doc, &Options::default()).unwrap().bytes), 1);
        let pptx = waddle_core::pptx::write(&doc).unwrap().bytes;
        let source = SourceDocument::from_bytes("t.pptx", InputFormat::Pptx, pptx);
        let deck = DocumentConverter::new().convert(source).unwrap().document;
        assert_eq!(pages(&write(&deck, &Options::default()).unwrap().bytes), 3);
    }

    #[test]
    fn a_document_with_nothing_in_it_is_refused() {
        let refused = write(&DoclingDocument::new("t"), &Options::default());
        assert!(matches!(refused, Err(Error::Empty)));
    }
}
