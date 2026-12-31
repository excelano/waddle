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
//! **The slide rule**, which `DESIGN.md` §7 states: a level 1 heading
//! starts a slide and becomes its title, a `PageBreak` starts a slide with no
//! title, and a document with neither is one slide. Level 1 is the document
//! title everywhere else in this crate, which is the same rule seen from the
//! other side — a deck read in gives one level 1 heading per slide, and
//! writing it back puts each of them on a slide of its own.
//!
//! `layout` decides where the frames go.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

mod layout;

use std::borrow::Cow;
use std::mem;

use docling_core::{ContentLayer, DoclingDocument, Node, PictureImage, Table};

use crate::Error;
use crate::inline::{self, Formulas, Run};
use crate::list::{Style as ListStyle, items};
use crate::margin::Margin;
use crate::media::{self, PLACEHOLDER_PNG, PLACEHOLDER_SIZE_IN};
use crate::node::track_lead;
use crate::odt::list::{self, Step};
use crate::odt::span::{self, Span};
use crate::package::{self, Part};
use crate::report::{Output, Reason, Warning};
use crate::target::Target;
use crate::xml;
use layout::{CELL_EDGE, CELL_SIDE, Content, Line, Place};

const STYLES: &str = include_str!("styles.xml");

/// Write `doc` as an ODP package.
pub fn write(doc: &DoclingDocument) -> Result<Output, Error> {
    let mut writer = Writer {
        formulas: Formulas::of(doc),
        ..Writer::default()
    };
    writer.document(doc.nodes());
    let content = writer.content();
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
            bytes: STYLES.as_bytes(),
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
    let mut warnings = writer.warnings;
    warnings.extend(Margin::unlisted(doc));
    Ok(Output { bytes, warnings })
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

/// A frame's inside and what the layout needs to know of it.
struct Frame {
    xml: String,
    content: Content,
}

#[derive(Default)]
struct Writer {
    pages: String,
    styles: String,
    /// The number of the slide being written.
    slide: usize,
    /// The slide's frames under its title.
    frames: Vec<Frame>,
    /// The inside of the frame being written, and its paragraphs.
    body: String,
    lines: Vec<Line>,
    /// How many column styles are written.
    columns: usize,
    warnings: Vec<Warning>,
    pictures: Vec<Picture>,
    lists: Vec<ListStyle>,
    spans: Vec<Span>,
    formulas: Formulas,
}

/// One slide: the heading that opened it, and the nodes that followed.
#[derive(Default)]
struct Slide<'a> {
    title: Option<&'a str>,
    body: Vec<&'a Node>,
}

impl Writer {
    fn document(&mut self, nodes: &[Node]) {
        let mut flat = Vec::new();
        self.flatten(nodes, &mut flat);
        flat.truncate(crate::node::content_end(&flat));
        for (index, slide) in split(&flat).iter().enumerate() {
            self.slide(index + 1, slide);
        }
    }

    /// The transparent nodes resolved away, so the slide rule sees the
    /// document's own order. A dropped layer is reported here rather than
    /// reaching the split and becoming a slide boundary.
    fn flatten<'a>(&mut self, nodes: &'a [Node], out: &mut Vec<Cow<'a, Node>>) {
        for node in nodes {
            match node {
                Node::Group {
                    layer: None,
                    children,
                    ..
                } => self.flatten(children, out),
                Node::TrackItem {
                    caption,
                    cover,
                    audio,
                    video,
                    children,
                } => {
                    if audio.is_some() || video.is_some() {
                        self.warn(node, Reason::Recording);
                    }
                    let lead = track_lead(caption.as_deref(), cover.as_ref());
                    out.extend(lead.into_iter().map(Cow::Owned));
                    self.flatten(children, out);
                }
                // Resolved here because one with a level is a heading, and a
                // level 1 heading is a slide boundary.
                Node::LabeledText { .. } => out.push(node.labeled_as_paragraph()),
                Node::Located { inner, .. }
                | Node::Prov { inner, .. }
                | Node::Commented { inner, .. }
                | Node::Track { inner, .. }
                | Node::DoclangOnly(inner) => self.flatten(std::slice::from_ref(inner), out),
                Node::Furniture { layer, .. } => self.warn(node, Reason::Layer(layer.value())),
                Node::FurnitureText { .. } => {
                    self.warn(node, Reason::Layer(ContentLayer::Furniture.value()))
                }
                Node::Group { layer, .. } => self.warn(
                    node,
                    Reason::Layer(layer.as_ref().map_or("furniture", |l| l.value())),
                ),
                // Page geometry has no content to carry and is not worth a
                // warning: every DocLang input and every deck read in has it.
                Node::Anchor { .. }
                | Node::PictureChildren(_)
                | Node::ProvContinuation { .. }
                | Node::PageInfo { .. } => {}
                Node::CommentSection { .. }
                | Node::KeyValueGraph { .. }
                | Node::PageFurniture { .. } => self.warn(node, Reason::Unsupported),
                Node::Heading { .. }
                | Node::Paragraph { .. }
                | Node::ListText { .. }
                | Node::CheckboxItem { .. }
                | Node::ListItem { .. }
                | Node::Code { .. }
                | Node::Formula { .. }
                | Node::Caption { .. }
                | Node::FieldRegion { .. }
                | Node::InlineGroup { .. }
                | Node::ScriptText { .. }
                | Node::TextDump(_)
                | Node::PageBreak
                | Node::Table(_)
                | Node::Picture { .. }
                | Node::Chart { .. } => out.push(Cow::Borrowed(node)),
                _ => self.warn(node, Reason::Unsupported),
            }
        }
    }

    fn warn(&mut self, node: &Node, reason: Reason) {
        self.warnings.push(Warning {
            node: crate::node::kind(node),
            reason,
        });
    }

    fn slide(&mut self, number: usize, slide: &Slide<'_>) {
        self.slide = number;
        if let Some(title) = slide.title {
            self.paragraph_as(Style::Title, 0.0, &self.formulas.markdown(title));
        }
        let title_xml = mem::take(&mut self.body);
        let title_lines = mem::take(&mut self.lines);
        // Text accumulates into one frame; a table or a picture closes it and
        // takes a frame of its own, because the reader reads those from the
        // frame's descendants rather than from the text box.
        for nodes in lists_together(&slide.body) {
            if takes_own_frame(nodes[0]) {
                self.close_text_box();
                self.block_frame(nodes[0]);
            } else {
                self.text_nodes(nodes);
            }
        }
        self.close_text_box();

        let (xml, contents): (Vec<String>, Vec<Content>) = mem::take(&mut self.frames)
            .into_iter()
            .map(|frame| (frame.xml, frame.content))
            .unzip();
        let layout = layout::layout(&title_lines, &contents);
        self.slide_styles(layout.title_size, layout.text_size);
        self.pages.push_str(&format!(
            "<draw:page draw:name=\"{}\" draw:master-page-name=\"Default\">\n",
            xml::attr(&format!("Slide {number}"))
        ));
        // A title frame is what the reader reads as the slide's title; a slide
        // without one is given a heading made from `draw:name` instead, which
        // is content this document did not have. §6.
        if slide.title.is_some() {
            let title = format!("<draw:text-box>\n{title_xml}</draw:text-box>");
            self.frame(" presentation:class=\"title\"", layout.title, &title);
        }
        for (xml, place) in xml.iter().zip(&layout.frames) {
            self.frame("", *place, xml);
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

    /// What was written since the last frame, in a text box of its own.
    fn close_text_box(&mut self) {
        let text = mem::take(&mut self.body);
        let lines = mem::take(&mut self.lines);
        if !text.is_empty() {
            self.frames.push(Frame {
                xml: format!("<draw:text-box>\n{text}</draw:text-box>"),
                content: Content::Text(lines),
            });
        }
    }

    /// A block nested inside a table cell that cannot have a frame of its
    /// own there. A `draw:frame` reads its tables and images out of its
    /// *descendants*, so a real nested table would be hoisted out and counted
    /// twice; its text goes in as paragraphs instead and the nested node
    /// itself does not come back. §6.
    fn flattened(&mut self, node: &Node) {
        match node {
            Node::Table(table) | Node::Chart { table, .. } => {
                self.caption_frame_text(table.caption.as_deref());
                for row in &table.rows {
                    let line = row.join(" ");
                    self.paragraph(&self.formulas.markdown(&line));
                }
                for note in &table.footnotes {
                    self.paragraph(&self.formulas.markdown(note));
                }
            }
            Node::Picture { caption, .. } => {
                self.caption_frame_text(caption.as_deref());
                self.warn(node, Reason::Unsupported);
            }
            Node::FieldRegion { items } => {
                for item in items {
                    let line = format!(
                        "{} {}",
                        item.key.clone().unwrap_or_default(),
                        item.value.clone().unwrap_or_default()
                    );
                    self.paragraph(&self.formulas.markdown(&line));
                }
            }
            _ => {}
        }
    }

    /// A caption written as a plain paragraph, for use where a frame of its
    /// own is not available: inside a table cell.
    fn caption_frame_text(&mut self, caption: Option<&str>) {
        if let Some(caption) = caption {
            self.paragraph(&self.formulas.markdown(caption));
        }
    }

    /// A caption in a text box of its own, before the frame it belongs to,
    /// which is where docling's Markdown puts it. A slide's text lives in a
    /// `draw:text-box` and a table or image in the frame's descendants, so the
    /// caption cannot share the frame it captions.
    fn caption_frame(&mut self, caption: Option<&str>, href: Option<&str>) {
        let Some(caption) = caption else { return };
        let runs = inline::caption_runs(caption, href);
        if inline::is_blank(&runs) {
            return;
        }
        self.paragraph(&runs);
        self.close_text_box();
    }

    /// A table's footnotes in a text box of their own, after its frame,
    /// which is where docling's Markdown puts them.
    fn footnote_frame(&mut self, footnotes: &[String]) {
        let runs: Vec<Vec<Run>> = footnotes
            .iter()
            .map(|n| self.formulas.markdown(n))
            .collect();
        if runs.iter().all(|r| inline::is_blank(r)) {
            return;
        }
        for note in &runs {
            self.paragraph(note);
        }
        self.close_text_box();
    }

    /// A table, a chart or a picture in its own frame. The text
    /// nodes never reach here, because `takes_own_frame` sent them elsewhere.
    fn block_frame(&mut self, node: &Node) {
        match node {
            Node::Table(table) => {
                self.caption_frame(table.caption.as_deref(), None);
                self.table_frame(table);
                self.footnote_frame(&table.footnotes);
            }
            Node::Chart { table, caption, .. } if !table.rows.is_empty() => {
                self.caption_frame(caption.as_deref(), None);
                self.table_frame(table);
            }
            Node::Chart { caption, .. } => {
                self.caption_frame(caption.as_deref(), None);
                self.picture_frame(None);
            }
            Node::Picture {
                caption,
                caption_href,
                image,
                ..
            } => {
                self.caption_frame(caption.as_deref(), caption_href.as_deref());
                self.picture_frame(image.as_ref());
            }
            // A table of keys and values in every other target, and the thing
            // the corpus counts as a table, so it is one here too.
            Node::FieldRegion { items } => {
                let rows = items
                    .iter()
                    .map(|item| {
                        vec![
                            item.key.clone().unwrap_or_default(),
                            item.value.clone().unwrap_or_default(),
                        ]
                    })
                    .collect();
                self.table_frame(&Table {
                    rows,
                    ..Table::default()
                });
            }
            _ => {}
        }
    }

    /// One node, or the consecutive items of a list.
    fn text_nodes(&mut self, nodes: &[&Node]) {
        if !matches!(nodes[0], Node::ListItem { .. }) {
            self.text_node(nodes[0]);
            return;
        }
        let nodes = nodes.iter().copied();
        let items = items(nodes, &self.formulas, &mut self.warnings);
        let mut depth = 0;
        // LibreOffice counts on from the list before on the same slide unless
        // the item says where to start, and adds that to the start in the
        // style, which is the one the reader takes: 1 is the style's own.
        let mut restart = "";
        for step in list::steps(&items) {
            match step {
                Step::OpenList(style) => {
                    restart = if style.levels[depth].ordered {
                        " text:start-value=\"1\""
                    } else {
                        ""
                    };
                    let name = list::named(&mut self.lists, style);
                    self.body
                        .push_str(&format!("<text:list text:style-name=\"{name}\">"));
                    depth += 1;
                }
                Step::Item(item) => {
                    let restart = mem::take(&mut restart);
                    self.body.push_str(&format!("<text:list-item{restart}>"));
                    let indent = layout::LIST_INDENT * depth as f64;
                    self.paragraph_as(Style::Text, indent, &item.runs);
                }
                Step::CloseItem => self.body.push_str("</text:list-item>"),
                Step::CloseList => {
                    self.body.push_str("</text:list>\n");
                    depth -= 1;
                }
            }
        }
    }

    /// The nodes a slide's text box can hold. The variants the
    /// caller handles never reach here.
    fn text_node(&mut self, node: &Node) {
        match node {
            // Level 1 opened this slide and is its title, so a heading
            // reaching here is level 2 or deeper: ODF outline level is one
            // shallower, the inverse of what the reader does. §5.
            Node::Heading { level, text } => {
                let outline = level.saturating_sub(1).max(1);
                self.body.push_str(&format!(
                    "<text:h text:style-name=\"{}\" text:outline-level=\"{outline}\">",
                    self.style_name(Style::Heading)
                ));
                let runs = self.formulas.markdown(text);
                self.runs(&runs);
                self.body.push_str("</text:h>\n");
                self.measure(Style::Heading, 0.0, &runs);
            }
            Node::Paragraph { text } | Node::ListText { text, .. } => {
                self.paragraph(&self.formulas.markdown(text))
            }
            Node::InlineGroup { runs, md_text, .. } => {
                self.paragraph(&inline::from_group(md_text, runs))
            }
            Node::ScriptText { runs, .. } => self.paragraph(&inline::from_script_runs(runs)),
            Node::CheckboxItem { checked, text } => {
                let mark = if *checked { "[x] " } else { "[ ] " };
                let mut runs = vec![inline::plain(mark)];
                runs.extend(self.formulas.markdown(text));
                self.paragraph(&runs);
            }
            Node::Code { text, pretty, .. } => {
                let code = pretty.as_deref().unwrap_or(text);
                for line in code.lines() {
                    self.paragraph(&[inline::plain(line)]);
                }
            }
            Node::Formula { latex, orig, .. } => {
                let source = if latex.is_empty() { orig } else { latex };
                self.paragraph(&[inline::plain(source)]);
            }
            Node::LabeledText { .. } => self.text_node(&node.labeled_as_paragraph()),
            Node::Caption { text, href } => {
                self.paragraph(&inline::caption_runs(text, href.as_deref()));
            }
            Node::TextDump(text) => {
                for block in text.split("\n\n") {
                    self.paragraph(&self.formulas.markdown(block));
                }
            }
            // A page break is the slide boundary itself and never reaches a
            // text box; the rest are resolved or reported before the split.
            _ => {}
        }
    }

    fn paragraph(&mut self, runs: &[Run]) {
        self.paragraph_as(Style::Text, 0.0, runs);
    }

    fn paragraph_as(&mut self, style: Style, indent: f64, runs: &[Run]) {
        if inline::is_blank(runs) {
            return;
        }
        self.body.push_str(&format!(
            "<text:p text:style-name=\"{}\">",
            self.style_name(style)
        ));
        self.runs(runs);
        self.body.push_str("</text:p>\n");
        self.measure(style, indent, runs);
    }

    fn measure(&mut self, style: Style, indent: f64, runs: &[Run]) {
        self.lines.push(Line {
            text: runs.iter().map(|run| run.text.as_str()).collect(),
            bold: if style == Style::Text {
                bold_share(runs)
            } else {
                1.0
            },
            scale: if style == Style::Heading {
                layout::HEADING_SCALE
            } else {
                1.0
            },
            indent,
        });
    }

    fn runs(&mut self, runs: &[Run]) {
        span::write_on_slide(&mut self.body, &mut self.spans, runs);
    }

    /// A table in its own frame: the reader takes `table:table` from a
    /// frame's descendants. Presentation tables are plain text cells.
    fn table_frame(&mut self, table: &Table) {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let header_rows = crate::sheet::header_rows(table);
        let mut rows = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            let (cell_style, text_style) = if r < header_rows {
                ("HeaderCell", Style::TableHeader)
            } else {
                ("Cell", Style::Text)
            };
            let mut cells = Vec::new();
            self.body.push_str("<table:table-row>");
            for c in 0..columns {
                self.body.push_str(&format!(
                    "<table:table-cell table:style-name=\"{cell_style}{}\">",
                    self.slide
                ));
                // A rich cell keeps its blocks. Flattening them to the cell's
                // text would hand the reader Markdown to parse again, and the
                // second trip would not land where the first one did.
                let blocks = table
                    .cell_blocks
                    .as_ref()
                    .and_then(|b| b.get(r))
                    .and_then(|row| row.get(c))
                    .filter(|blocks| !blocks.is_empty());
                match blocks {
                    Some(blocks) => {
                        let mut flat = Vec::new();
                        self.flatten(blocks, &mut flat);
                        let flat: Vec<&Node> = flat.iter().map(Cow::as_ref).collect();
                        for nodes in lists_together(&flat) {
                            if takes_own_frame(nodes[0]) {
                                self.flattened(nodes[0]);
                            } else {
                                self.text_nodes(nodes);
                            }
                        }
                    }
                    None => {
                        let text = row.get(c).map_or("", String::as_str);
                        self.paragraph_as(text_style, 0.0, &self.formulas.markdown(text));
                    }
                }
                let lines = mem::take(&mut self.lines);
                // LibreOffice gives an empty cell the height of its own
                // default size, whatever its style says. The reader trims the
                // space away.
                if lines.is_empty() {
                    let style = self.style_name(text_style);
                    self.body.push_str(&format!(
                        "<text:p text:style-name=\"{style}\"><text:s/></text:p>"
                    ));
                }
                cells.push(lines);
                self.body.push_str("</table:table-cell>");
            }
            rows.push(cells);
            self.body.push_str("</table:table-row>\n");
        }
        let columns = layout::columns(&rows);
        let mut xml = String::from("<table:table>\n");
        for width in &columns {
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
        self.frames.push(Frame {
            xml,
            content: Content::Table { columns, rows },
        });
    }

    fn picture_frame(&mut self, image: Option<&PictureImage>) {
        let (media_type, bytes, width_in, height_in) = match image {
            Some(image) => {
                let (w, h) = media::size(image);
                (image.mimetype.as_str(), image.data.as_slice(), w, h)
            }
            None => {
                self.warnings.push(Warning {
                    node: "picture",
                    reason: Reason::Placeholder,
                });
                let (w, h) = PLACEHOLDER_SIZE_IN;
                ("image/png", PLACEHOLDER_PNG, w, h)
            }
        };
        let index = self.pictures.len() + 1;
        let name = format!("Pictures/image{index}.{}", media::extension(media_type));
        self.frames.push(Frame {
            xml: format!(
                "<draw:image xlink:href=\"{}\" draw:mime-type=\"{}\"/>",
                xml::attr(&name),
                xml::attr(media_type)
            ),
            content: Content::picture(width_in * 2.54, height_in * 2.54),
        });
        self.pictures.push(Picture {
            name,
            media_type: media_type.to_string(),
            bytes: bytes.to_vec(),
        });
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

/// How much of a text is bold, from 0 to 1.
fn bold_share(runs: &[Run]) -> f64 {
    let letters = |run: &Run| run.text.chars().count();
    let bold: usize = runs.iter().filter(|run| run.bold).map(letters).sum();
    let all: usize = runs.iter().map(letters).sum();
    bold as f64 / all.max(1) as f64
}

/// The slide rule. A level 1 heading starts a slide and titles it, a page
/// break starts an untitled one, and content before either opens the first
/// slide. A document with no split point at all is one slide.
fn split<'a>(nodes: &'a [Cow<'a, Node>]) -> Vec<Slide<'a>> {
    let mut slides: Vec<Slide<'a>> = Vec::new();
    for node in nodes {
        let node = node.as_ref();
        match node {
            Node::Heading { level: 1, text } => slides.push(Slide {
                title: Some(text),
                body: Vec::new(),
            }),
            Node::PageBreak => slides.push(Slide::default()),
            // Everything else belongs to the slide that is open, and opens
            // the first one if none is.
            _ => {
                if slides.is_empty() {
                    slides.push(Slide::default());
                }
                slides.last_mut().expect("a slide is open").body.push(node);
            }
        }
    }
    slides
}

/// The nodes one by one, except that consecutive list items are together.
fn lists_together<'a, 'b>(nodes: &'a [&'b Node]) -> impl Iterator<Item = &'a [&'b Node]> {
    let is_item = |node: &Node| matches!(node, Node::ListItem { .. });
    nodes.chunk_by(move |a, b| is_item(a) && is_item(b))
}

/// Where a level's label and text are on a slide.
fn list_position(depth: usize) -> String {
    let width = layout::LIST_INDENT;
    let before = width * (depth - 1) as f64;
    format!(
        "<style:list-level-properties text:space-before=\"{before:.2}cm\" text:min-label-width=\"{width}cm\"/><style:text-properties fo:font-family=\"'Liberation Sans'\" fo:font-size=\"100%\"/>"
    )
}

/// Whether a node takes a frame of its own rather than going in the slide's
/// text box: the reader reads a table and an image from a frame's descendants
/// and text from a `draw:text-box`, so the two cannot share one frame.
fn takes_own_frame(node: &Node) -> bool {
    matches!(
        node,
        Node::Table(_) | Node::Picture { .. } | Node::Chart { .. } | Node::FieldRegion { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use docling_core::CaptionParent;

    fn content_of(doc: &DoclingDocument) -> String {
        let mut writer = Writer::default();
        writer.document(doc.nodes());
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
