//! The OpenDocument Presentation writer: a `DoclingDocument` as slides.
//!
//! The reader this answers to is `walk_presentation` in docling.rs's
//! `backend/odf.rs`. Each `<draw:page>` is a slide. A frame carrying
//! `presentation:class="title"` is the slide's title and its paragraphs come
//! back as a level 1 `Heading`; a slide with no such frame is given one
//! anyway, from the page's `draw:name`. So the reader delimits slides with
//! level 1 headings and never with a `PageBreak`, and this writer does the
//! inverse.
//!
//! `slides` decides what is on each slide and where, and this writes it.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::mem;

use docling_core::{DoclingDocument, PictureImage};

use crate::inline::Run;
use crate::list::{Item, Style as ListStyle};
use crate::media::{self, PLACEHOLDER_PNG};
use crate::odt::list::{self, Step};
use crate::odt::span::{self, Span};
use crate::package::{self, Part};
use crate::report::{Output, Reason, Warning};
use crate::slides::layout::{self, CELL_EDGE, CELL_SIDE, Content, PAGE_HEIGHT, Place};
use crate::slides::{self, Block, Deck, Frame, Grid, Slide};
use crate::target::Target;
use crate::xml;
use crate::{Error, Language};

const STYLES: &str = include_str!("styles.xml");

/// Write `doc` as an ODP package.
pub fn write(doc: &DoclingDocument) -> Result<Output, Error> {
    write_in(doc, None)
}

/// The same, with the language the document is in where the caller knows it.
pub fn write_in(doc: &DoclingDocument, language: Option<&Language>) -> Result<Output, Error> {
    build(doc, language, false)
}

/// The same for a program that lays the slides out: a table's merged cells are
/// one cell and its header is marked, neither of which the ODP reader returns.
pub fn write_for_layout(doc: &DoclingDocument) -> Result<Output, Error> {
    build(doc, None, true)
}

/// Whether docling read the document from a presentation, whose slides it has.
pub fn is_deck(doc: &DoclingDocument) -> bool {
    slides::is_deck(doc)
}

fn build(
    doc: &DoclingDocument,
    language: Option<&Language>,
    whole_tables: bool,
) -> Result<Output, Error> {
    let deck = Deck::of(doc);
    let mut writer = Writer {
        warnings: deck.warnings,
        whole_tables,
        ..Writer::default()
    };
    writer.slides(&deck.slides);
    let content = writer.content();
    let styles = language.map_or_else(
        || STYLES.to_string(),
        |language| {
            let style = language.odf_default_style("graphic");
            STYLES.replacen(
                "<office:styles>",
                &format!("<office:styles>\n    {style}"),
                1,
            )
        },
    );
    let manifest = writer.manifest();
    let mut parts = vec![
        Part {
            name: "mimetype",
            bytes: Target::Odp.media_type().as_bytes(),
            stored: true,
        },
        Part {
            name: "content.xml",
            bytes: content.as_bytes(),
            stored: false,
        },
        Part {
            name: "styles.xml",
            bytes: styles.as_bytes(),
            stored: false,
        },
        Part {
            name: "META-INF/manifest.xml",
            bytes: manifest.as_bytes(),
            stored: false,
        },
    ];
    for picture in &writer.pictures {
        parts.push(Part {
            name: &picture.name,
            bytes: &picture.bytes,
            stored: false,
        });
    }
    let bytes = package::zip(&parts)?;
    Ok(Output {
        bytes,
        warnings: writer.warnings,
    })
}

struct Picture {
    name: String,
    media_type: String,
    bytes: Vec<u8>,
}

/// The paragraph styles. Each slide has its own set, named with its number,
/// because the text size is the slide's.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Style {
    Title,
    Heading,
    Text,
    TableHeader,
}

#[derive(Default)]
struct Writer {
    pages: String,
    /// Whether tables have their merged cells and headers.
    whole_tables: bool,
    styles: String,
    /// The number of the slide being written.
    slide: usize,
    /// The inside of the frame being written.
    body: String,
    /// How many column styles are written.
    columns: usize,
    warnings: Vec<Warning>,
    pictures: Vec<Picture>,
    lists: Vec<ListStyle>,
    spans: Vec<Span>,
}

impl Writer {
    fn slides(&mut self, slides: &[Slide]) {
        for (index, slide) in slides.iter().enumerate() {
            self.slide(index + 1, slide);
        }
    }

    fn slide(&mut self, number: usize, slide: &Slide) {
        self.slide = number;
        let (layout, contents) = slide.layout(PAGE_HEIGHT, 1.0);
        self.slide_styles(layout.title_size, layout.text_size);
        self.pages.push_str(&format!(
            "<draw:page draw:name=\"{}\" draw:master-page-name=\"Default\">\n",
            xml::attr(&format!("Slide {number}"))
        ));
        // A title frame is what the reader reads as the slide's title; a slide
        // without one is given a heading made from `draw:name` instead, which
        // is content this document did not have. §6.
        if let Some(title) = &slide.title {
            self.paragraph(Style::Title, title);
            let title = format!(
                "<draw:text-box>\n{}</draw:text-box>",
                mem::take(&mut self.body)
            );
            self.frame(" presentation:class=\"title\"", layout.title, &title);
        }
        for ((frame, content), place) in slide.frames.iter().zip(&contents).zip(&layout.frames) {
            let inside = match (frame, content) {
                (Frame::Text(blocks), _) => {
                    self.blocks(blocks, Style::Text);
                    format!(
                        "<draw:text-box>\n{}</draw:text-box>",
                        mem::take(&mut self.body)
                    )
                }
                (Frame::Table(grid), Content::Table { columns, .. }) => self.table(grid, columns),
                (Frame::Picture { image, alt }, _) => self.picture(image.as_ref(), alt.as_deref()),
                (Frame::Table(_), _) => continue,
            };
            self.frame("", *place, &inside);
        }
        self.pages.push_str("</draw:page>\n");
        if layout.overflows {
            self.warnings.push(Warning {
                node: "slide",
                reason: Reason::TooFull(number),
            });
        }
    }

    fn frame(&mut self, class: &str, place: Place, inside: &str) {
        let Place { top, width, height } = place;
        self.pages.push_str(&format!(
            "<draw:frame draw:style-name=\"Frame\"{class} svg:x=\"{}cm\" svg:y=\"{top:.3}cm\" svg:width=\"{width:.3}cm\" svg:height=\"{height:.3}cm\">{inside}</draw:frame>\n",
            layout::LEFT
        ));
    }

    fn slide_styles(&mut self, title: f64, text: f64) {
        for (style, size, bold) in [
            (Style::Title, title, true),
            (Style::Heading, text * layout::HEADING_SCALE, true),
            (Style::Text, text, false),
            (Style::TableHeader, text, true),
        ] {
            let weight = if bold { "bold" } else { "normal" };
            self.styles.push_str(&format!(
                "<style:style style:name=\"{}\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"start\" fo:margin-left=\"0cm\" fo:text-indent=\"0cm\" fo:margin-top=\"0cm\" fo:margin-bottom=\"{:.1}pt\"/><style:text-properties fo:font-family=\"'Liberation Sans'\" fo:font-size=\"{size:.1}pt\" style:font-size-asian=\"{size:.1}pt\" style:font-size-complex=\"{size:.1}pt\" fo:font-weight=\"{weight}\" style:font-weight-asian=\"{weight}\" style:font-weight-complex=\"{weight}\"/></style:style>\n",
                self.style_name(style),
                size * layout::PARAGRAPH_GAP
            ));
        }
        for (name, fill) in [
            ("Cell", "draw:fill=\"none\""),
            (
                "HeaderCell",
                "draw:fill=\"solid\" draw:fill-color=\"#e6e6e6\"",
            ),
        ] {
            self.styles.push_str(&format!(
                "<style:style style:name=\"{name}{}\" style:family=\"table-cell\"><style:graphic-properties {fill} fo:padding-left=\"{CELL_SIDE}cm\" fo:padding-right=\"{CELL_SIDE}cm\" fo:padding-top=\"{CELL_EDGE}cm\" fo:padding-bottom=\"{CELL_EDGE}cm\"/><style:paragraph-properties fo:border=\"0.5pt solid #999999\"/></style:style>\n",
                self.slide
            ));
        }
    }

    fn style_name(&self, style: Style) -> String {
        format!("{style:?}{}", self.slide)
    }

    /// Text, with its paragraphs in a style.
    fn blocks(&mut self, blocks: &[Block], style: Style) {
        for block in blocks {
            match block {
                // Level 1 is the slide's title, so ODF's outline level is one
                // shallower, the inverse of what the reader does. §5.
                Block::Heading { level, runs } => {
                    let outline = level.saturating_sub(1).max(1);
                    self.body.push_str(&format!(
                        "<text:h text:style-name=\"{}\" text:outline-level=\"{outline}\">",
                        self.style_name(Style::Heading)
                    ));
                    self.runs(runs);
                    self.body.push_str("</text:h>\n");
                }
                Block::Paragraph(runs) => self.paragraph(style, runs),
                Block::List(items) => self.list(items),
            }
        }
    }

    fn list(&mut self, items: &[Item]) {
        let mut depth = 0;
        // LibreOffice counts on from the list before on the same slide unless
        // the item says where to start, and adds that to the start in the
        // style, so the style starts at 1.
        let mut restart = String::new();
        for step in list::steps(items) {
            match step {
                Step::OpenList(mut style) => {
                    let level = style.levels[depth];
                    if level.ordered {
                        restart = format!(" text:start-value=\"{}\"", level.start);
                    }
                    for level in &mut style.levels {
                        level.start = 1;
                    }
                    let name = list::named(&mut self.lists, style);
                    self.body
                        .push_str(&format!("<text:list text:style-name=\"{name}\">"));
                    depth += 1;
                }
                Step::Item(item) => {
                    let restart = mem::take(&mut restart);
                    self.body.push_str(&format!("<text:list-item{restart}>"));
                    self.paragraph(Style::Text, &item.runs);
                }
                Step::CloseItem => self.body.push_str("</text:list-item>"),
                Step::CloseList => {
                    self.body.push_str("</text:list>\n");
                    depth -= 1;
                }
            }
        }
    }

    fn paragraph(&mut self, style: Style, runs: &[Run]) {
        self.body.push_str(&format!(
            "<text:p text:style-name=\"{}\">",
            self.style_name(style)
        ));
        self.runs(runs);
        self.body.push_str("</text:p>\n");
    }

    fn runs(&mut self, runs: &[Run]) {
        span::write_on_slide(&mut self.body, &mut self.spans, runs);
    }

    /// A table, which the reader takes from its frame's descendants.
    fn table(&mut self, grid: &Grid, columns: &[f64]) -> String {
        for (r, row) in grid.rows.iter().enumerate() {
            let (cell_style, text_style) = if r < grid.header_rows {
                ("HeaderCell", Style::TableHeader)
            } else {
                ("Cell", Style::Text)
            };
            if self.whole_tables && r == 0 && grid.header_rows > 0 {
                self.body.push_str("<table:table-header-rows>\n");
            }
            self.body.push_str("<table:table-row>");
            for cell in row {
                if self.whole_tables && (cell.under || cell.after) {
                    self.body.push_str("<table:covered-table-cell/>");
                    continue;
                }
                let mut spans = String::new();
                for (count, name) in [(cell.columns, "columns"), (cell.rows, "rows")] {
                    if self.whole_tables && count > 1 {
                        spans.push_str(&format!(" table:number-{name}-spanned=\"{count}\""));
                    }
                }
                self.body.push_str(&format!(
                    "<table:table-cell table:style-name=\"{cell_style}{}\"{spans}>",
                    self.slide
                ));
                self.blocks(&cell.blocks, text_style);
                // LibreOffice gives an empty cell the height of its own
                // default size, whatever its style says. The reader trims the
                // space away.
                if cell.blocks.is_empty() {
                    let style = self.style_name(text_style);
                    self.body.push_str(&format!(
                        "<text:p text:style-name=\"{style}\"><text:s/></text:p>"
                    ));
                }
                self.body.push_str("</table:table-cell>");
            }
            self.body.push_str("</table:table-row>\n");
            if self.whole_tables && r + 1 == grid.header_rows {
                self.body.push_str("</table:table-header-rows>\n");
            }
        }
        let mut xml = String::from("<table:table>\n");
        for width in columns {
            self.columns += 1;
            let name = format!("Column{}", self.columns);
            self.styles.push_str(&format!(
                "<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{width:.3}cm\"/></style:style>\n"
            ));
            xml.push_str(&format!(
                "<table:table-column table:style-name=\"{name}\"/>\n"
            ));
        }
        xml.push_str(&mem::take(&mut self.body));
        xml.push_str("</table:table>");
        xml
    }

    fn picture(&mut self, image: Option<&PictureImage>, alt: Option<&str>) -> String {
        let (media_type, bytes) = image.map_or(("image/png", PLACEHOLDER_PNG), |image| {
            (image.mimetype.as_str(), image.data.as_slice())
        });
        let index = self.pictures.len() + 1;
        let name = format!("Pictures/image{index}.{}", media::extension(media_type));
        let xml = format!(
            "<draw:image xlink:href=\"{}\" draw:mime-type=\"{}\"/>{}",
            xml::attr(&name),
            xml::attr(media_type),
            media::svg_title(alt)
        );
        self.pictures.push(Picture {
            name,
            media_type: media_type.to_string(),
            bytes: bytes.to_vec(),
        });
        xml
    }

    fn manifest(&self) -> String {
        let mut out = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">
  <manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.presentation"/>
  <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
  <manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>
"#,
        );
        for picture in &self.pictures {
            out.push_str(&format!(
                "  <manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>\n",
                xml::attr(&picture.name),
                xml::attr(&picture.media_type)
            ));
        }
        out.push_str("</manifest:manifest>\n");
        out
    }

    fn content(&self) -> String {
        let styles = self.lists.iter().enumerate();
        let lists: String = styles
            .map(|(i, style)| list::style_xml(style, &list::style_name(i), list_position))
            .collect();
        format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.3">
{}<office:automatic-styles>
<style:style style:name="Frame" style:family="graphic"><style:graphic-properties draw:stroke="none" draw:fill="none" draw:auto-grow-height="true" draw:auto-grow-width="false" fo:wrap-option="wrap" draw:textarea-vertical-align="top" draw:textarea-horizontal-align="left" fo:padding-left="0cm" fo:padding-right="0cm" fo:padding-top="0cm" fo:padding-bottom="0cm"/></style:style>
{}{}{}</office:automatic-styles>
<office:body><office:presentation>
{}</office:presentation></office:body></office:document-content>
"##,
            span::FONT_FACES,
            self.styles,
            span::styles_xml(&self.spans),
            lists,
            self.pages
        )
    }
}

/// Where a level's label and text are on a slide.
fn list_position(depth: usize) -> String {
    let width = layout::LIST_INDENT;
    let before = width * (depth - 1) as f64;
    format!(
        "<style:list-level-properties text:space-before=\"{before:.2}cm\" text:min-label-width=\"{width}cm\"/><style:text-properties fo:font-family=\"'Liberation Sans'\" fo:font-size=\"100%\"/>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use docling_core::CaptionParent;
    use docling_core::{Node, Table};

    #[test]
    fn a_table_for_layout_has_merged_cells_and_a_header() {
        let mut table = Table {
            rows: vec![
                vec!["wide".into(), "wide".into()],
                vec!["tall".into(), "one".into()],
                vec!["tall".into(), "two".into()],
            ],
            ..Default::default()
        };
        table.structure = Some(docling_core::TableStructure {
            header_row: vec![true, false, false],
            col_continuation: vec![vec![false, true], vec![false; 2], vec![false; 2]],
            row_continuation: vec![vec![false; 2], vec![false; 2], vec![true, false]],
            ..Default::default()
        });
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Table(table));
        let part = |out: Output| {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(out.bytes)).unwrap();
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut zip.by_name("content.xml").unwrap(), &mut xml)
                .unwrap();
            xml
        };
        let read = part(write(&doc).unwrap());
        assert_eq!(read.matches("wide</text:p>").count(), 2);
        assert!(!read.contains("-spanned") && !read.contains("table-header-rows"));

        let laid = part(write_for_layout(&doc).unwrap());
        assert_eq!(laid.matches("wide</text:p>").count(), 1);
        assert_eq!(laid.matches("tall</text:p>").count(), 1);
        assert!(laid.contains(" table:number-columns-spanned=\"2\""));
        assert!(laid.contains(" table:number-rows-spanned=\"2\""));
        assert_eq!(laid.matches("<table:covered-table-cell/>").count(), 2);
        let header = laid.split("<table:table-header-rows>").nth(1).unwrap();
        let header = header.split("</table:table-header-rows>").next().unwrap();
        assert!(header.contains("wide") && !header.contains("tall"));
    }

    fn content_of(doc: &DoclingDocument) -> String {
        let mut writer = Writer::default();
        writer.slides(&Deck::of(doc).slides);
        writer.content()
    }

    #[test]
    fn a_level_one_heading_starts_a_slide_and_titles_it() {
        let mut doc = DoclingDocument::new("t");
        doc.add_heading(1, "First");
        doc.add_paragraph("one");
        doc.add_heading(1, "Second");
        doc.add_paragraph("two");
        let xml = content_of(&doc);
        assert_eq!(xml.matches("<draw:page ").count(), 2);
        assert_eq!(
            xml.matches(r#" presentation:class="title" svg:x="#).count(),
            2
        );
        assert!(xml.contains("First"));
        assert!(xml.contains("Second"));
    }

    #[test]
    fn page_geometry_is_dropped_without_a_warning() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::PageInfo {
            page_no: 1,
            width: 1.0,
            height: 1.0,
        });
        doc.add_paragraph("one");
        let out = write(&doc).expect("the package writes");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[test]
    fn a_slide_that_runs_off_the_bottom_is_reported() {
        let mut doc = DoclingDocument::new("t");
        doc.add_heading(1, "Short");
        doc.add_paragraph("one");
        doc.add_heading(1, "Long");
        for _ in 0..60 {
            doc.add_paragraph("one");
        }
        let out = write(&doc).expect("the package writes");
        let warnings: Vec<String> = out.warnings.iter().map(Warning::to_string).collect();
        assert_eq!(warnings, ["slide 2: too full, its end runs off the bottom"]);
    }

    #[test]
    fn a_page_break_starts_a_slide_with_no_title() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("before");
        doc.push(Node::PageBreak);
        doc.add_paragraph("after");
        let xml = content_of(&doc);
        assert_eq!(xml.matches("<draw:page ").count(), 2);
        assert_eq!(xml.matches(r#"presentation:class="title""#).count(), 0);
    }

    #[test]
    fn a_document_with_no_split_point_is_one_slide() {
        let mut doc = DoclingDocument::new("t");
        doc.add_heading(2, "Not a split");
        doc.add_paragraph("body");
        let xml = content_of(&doc);
        assert_eq!(xml.matches("<draw:page ").count(), 1);
        // Level 1 is the slide title, so level 2 is ODF outline level 1 —
        // the inverse of what the reader does. DESIGN.md §5.
        assert!(xml.contains(r#"<text:h text:style-name="Heading1" text:outline-level="1">"#));
    }

    #[test]
    fn a_table_and_its_caption_take_frames_beside_the_text() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("intro");
        doc.push(Node::Table(Table {
            cell_anchors: Vec::new(),
            rows: vec![vec!["A".into(), "B".into()]],
            location: None,
            structure: None,
            cell_blocks: None,
            caption: Some("Table 1".into()),
            caption_parent: CaptionParent::Body,
            caption_location: None,
            cells: None,
            footnotes: Vec::new(),
            document_index: false,
            footnotes_as_runs: false,
            exact_cell_boxes: None,
        }));
        let xml = content_of(&doc);
        // The text box closes before the table's frame opens: a frame reads
        // its tables from its descendants and its text from a text box.
        let frames: Vec<&str> = xml.split("<draw:frame ").skip(1).collect();
        assert_eq!(frames.len(), 3);
        assert!(frames[0].contains("intro") && frames[1].contains("Table 1"));
        assert!(frames[2].contains("><table:table>") && !frames[2].contains("<draw:text-box>"));
        assert!(xml.contains("Table 1"));
    }

    #[test]
    fn the_package_is_an_odp() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("x");
        let out = write(&doc).unwrap();
        assert_eq!(&out.bytes[30..38], b"mimetype");
        assert!(
            String::from_utf8_lossy(&out.bytes)
                .contains("application/vnd.oasis.opendocument.presentation")
        );
    }
}
