//! Office Open XML WordprocessingML.
//!
//! An OPC package: `[Content_Types].xml`, the package relationships,
//! `word/document.xml` with its relationships, the stock `word/styles.xml`,
//! `word/numbering.xml`, and the media. The constructs are the ones
//! docling.rs's DOCX reader keys on, so that reading the package back
//! yields the nodes it was written from; `DESIGN.md` §5 is the mapping and
//! §6 the diffs the reader cannot close.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use docling_core::{ContentLayer, DoclingDocument, Node, PictureImage, Table};
use std::borrow::Cow;

use crate::inline::{
    self, Formulas, Position, Run, caption_runs, collapse_spaces, is_blank, merge_adjacent,
    outside_links, plain,
};
use crate::list::Style as ListStyle;
use crate::margin::{Comment, Margin, Marks};
use crate::measure::{TEXT_EM_IN, column_needs, column_widths};
use crate::media::{self, PLACEHOLDER_PNG, TEXT_WIDTH_IN};
use crate::node::{kind, track_lead};
use crate::package::{self, Part};
use crate::report::{Output, Reason, Warning};
use crate::xml;
use crate::{Error, Language};

mod list;

const STYLES: &str = include_str!("styles.xml");
/// The end of the default run properties in it.
const DEFAULT_RUN_END: &str = "</w:rPr></w:rPrDefault>";

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>
"#;

/// The XML declaration, and the namespaces of every part with paragraphs.
macro_rules! part_head {
    ($root:literal) => {
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<",
            $root,
            r#" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14">
"#
        )
    };
}

const DOCUMENT_HEAD: &str = concat!(part_head!("w:document"), "<w:body>\n");

/// Letter, one-inch margins, in twentieths of a point.
const PAGE: &str = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#;

/// OOXML's highest heading.
const MAX_HEADING: u8 = 9;

/// English Metric Units per inch.
const EMU_PER_INCH: f64 = 914_400.0;

/// Write the document as a DOCX package.
pub fn write(doc: &DoclingDocument) -> Result<Output, Error> {
    write_in(doc, None)
}

/// The same, with the language the document is in where the caller knows it.
pub fn write_in(doc: &DoclingDocument, language: Option<&Language>) -> Result<Output, Error> {
    let mut writer = Writer {
        margin: Margin::of(doc),
        formulas: Formulas::of(doc),
        ..Writer::default()
    };
    writer.nodes(&doc.nodes()[..crate::node::content_end(doc.nodes())]);
    if let Some(left) = writer.margin.comments_left() {
        writer.body.push_str("<w:p>");
        writer.runs_under(&[], left);
        writer.body.push_str("</w:p>\n");
    }
    let styles = language.map_or_else(
        || STYLES.to_string(),
        |language| {
            let declared = format!(
                "<w:lang w:val=\"{language}\" w:eastAsia=\"{language}\" w:bidi=\"{language}\"/>{DEFAULT_RUN_END}"
            );
            STYLES.replacen(DEFAULT_RUN_END, &declared, 1)
        },
    );
    let edges = writer.edges();
    let comments = writer.comments_xml();
    let document = writer.document();
    let rels = writer.rels(DOCUMENT_RELS);
    let numbering = list::numbering_xml(&writer.numbering, &writer.nums);
    let content_types = writer.content_types();
    let mut parts = vec![
        Part {
            name: "[Content_Types].xml",
            bytes: content_types.as_bytes(),
            stored: false,
        },
        Part {
            name: "_rels/.rels",
            bytes: ROOT_RELS.as_bytes(),
            stored: false,
        },
        Part {
            name: "word/document.xml",
            bytes: document.as_bytes(),
            stored: false,
        },
        Part {
            name: "word/_rels/document.xml.rels",
            bytes: rels.as_bytes(),
            stored: false,
        },
        Part {
            name: "word/styles.xml",
            bytes: styles.as_bytes(),
            stored: false,
        },
        Part {
            name: "word/numbering.xml",
            bytes: numbering.as_bytes(),
            stored: false,
        },
    ];
    if !writer.comments.is_empty() {
        parts.push(Part {
            name: "word/comments.xml",
            bytes: comments.as_bytes(),
            stored: false,
        });
    }
    for edge in &edges {
        for (name, text) in [(&edge.part, &edge.xml), (&edge.rels_part, &edge.rels)] {
            parts.push(Part {
                name,
                bytes: text.as_bytes(),
                stored: false,
            });
        }
    }
    for media in &writer.media {
        parts.push(Part {
            name: &media.part,
            bytes: &media.bytes,
            stored: false,
        });
    }
    let bytes = package::zip(&parts)?;
    let mut warnings = writer.warnings;
    warnings.extend(writer.margin.into_warnings());
    Ok(Output { bytes, warnings })
}

/// The page header or footer, a part of its own with its own relationships.
struct Edge {
    part: String,
    xml: String,
    rels_part: String,
    rels: String,
}

/// The two relationships every document part has; its own are numbered after
/// them.
const DOCUMENT_RELS: &str = r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
"#;

/// One relationship of the document part beyond the two fixed ones.
enum Rel {
    Hyperlink(String),
    Image(String),
    /// A part the document names once: its relationship type and target.
    Part(&'static str, &'static str),
}

/// One image part of the package.
struct Media {
    /// The package path, `word/media/image1.png`.
    part: String,
    extension: &'static str,
    media_type: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Writer {
    body: String,
    rels: Vec<Rel>,
    media: Vec<Media>,
    numbering: Vec<ListStyle>,
    /// Each `w:num`, as the index of its definition.
    nums: Vec<list::Num>,
    /// The width in inches inside the table cell being written, if one is.
    cell_width: Option<f64>,
    /// Link destinations waiting for the next paragraph with text, which is
    /// where the reader looks for a bookmark and where docling's JSON
    /// builder hands an anchor.
    bookmarks: Vec<String>,
    bookmark_names: std::collections::HashSet<String>,
    /// Bookmarks written, for each one's `w:id`.
    bookmarks_written: usize,
    margin: Margin,
    formulas: Formulas,
    /// The comments written, each one's `w:id` its place here, which is its
    /// number in [`Marks`].
    comments: Vec<Comment>,
    /// The header and footer references of the section.
    section: String,
    warnings: Vec<Warning>,
}

impl Writer {
    fn document(&self) -> String {
        let mut out = String::from(DOCUMENT_HEAD);
        out.push_str(&self.body);
        // Word wants the body to end in a paragraph.
        if self.body.ends_with("</w:tbl>\n") {
            out.push_str("<w:p/>\n");
        }
        out.push_str(&format!(
            "<w:sectPr>{}{PAGE}</w:sectPr>\n</w:body>\n</w:document>\n",
            self.section
        ));
        out
    }

    /// The header and footer parts, each written by a writer of its own and
    /// named in the section.
    fn edges(&mut self) -> Vec<Edge> {
        let header = std::mem::take(&mut self.margin.header);
        let footer = std::mem::take(&mut self.margin.footer);
        let mut edges = Vec::new();
        for (nodes, kind, target, head, tail) in [
            (
                header,
                "header",
                "header1.xml",
                part_head!("w:hdr"),
                "</w:hdr>\n",
            ),
            (
                footer,
                "footer",
                "footer1.xml",
                part_head!("w:ftr"),
                "</w:ftr>\n",
            ),
        ] {
            if nodes.is_empty() {
                continue;
            }
            let mut writer = Writer::default();
            writer.nodes(&nodes);
            // A part ends in a paragraph, as the body does.
            if writer.body.ends_with("</w:tbl>\n") {
                writer.body.push_str("<w:p/>\n");
            }
            self.rels.push(Rel::Part(kind, target));
            self.section.push_str(&format!(
                "<w:{kind}Reference w:type=\"default\" r:id=\"{}\"/>",
                rel_id(self.rels.len() - 1)
            ));
            edges.push(Edge {
                part: format!("word/{target}"),
                xml: format!("{head}{}{tail}", writer.body),
                rels_part: format!("word/_rels/{target}.rels"),
                rels: writer.rels(""),
            });
        }
        edges
    }

    fn comments_xml(&mut self) -> String {
        if !self.comments.is_empty() {
            self.rels.push(Rel::Part("comments", "comments.xml"));
        }
        let mut out = String::from(part_head!("w:comments"));
        for (id, comment) in self.comments.iter().enumerate() {
            let mut attrs = format!(
                " w:author=\"{}\"",
                xml::attr(comment.author.as_deref().unwrap_or_default())
            );
            for (name, value) in [("initials", &comment.initials), ("date", &comment.date)] {
                if let Some(value) = value {
                    attrs.push_str(&format!(" w:{name}=\"{}\"", xml::attr(value)));
                }
            }
            let mut writer = Writer::default();
            writer.run(&plain(&comment.text));
            out.push_str(&format!(
                "<w:comment w:id=\"{id}\"{attrs}><w:p>{}</w:p></w:comment>\n",
                writer.body
            ));
        }
        out.push_str("</w:comments>\n");
        out
    }

    /// A part's relationships: the fixed ones, then its own.
    fn rels(&self, fixed: &str) -> String {
        let mut out = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
"#,
        );
        out.push_str(fixed);
        for (i, rel) in self.rels.iter().enumerate() {
            let id = rel_id(i);
            match rel {
                Rel::Hyperlink(target) => out.push_str(&format!(
                    "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>\n",
                    xml::attr(target)
                )),
                Rel::Image(part) => out.push_str(&format!(
                    "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{}\"/>\n",
                    xml::attr(part.trim_start_matches("word/"))
                )),
                Rel::Part(kind, target) => out.push_str(&format!(
                    "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{target}\"/>\n"
                )),
            }
        }
        out.push_str("</Relationships>\n");
        out
    }

    fn content_types(&self) -> String {
        let mut out = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
"#,
        );
        let mut seen: Vec<&str> = Vec::new();
        for media in &self.media {
            if !seen.contains(&media.extension) {
                seen.push(media.extension);
                out.push_str(&format!(
                    "<Default Extension=\"{}\" ContentType=\"{}\"/>\n",
                    media.extension,
                    xml::attr(&media.media_type)
                ));
            }
        }
        out.push_str(
            r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
"#,
        );
        for rel in &self.rels {
            if let Rel::Part(kind, target) = rel {
                out.push_str(&format!(
                    "<Override PartName=\"/word/{target}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>\n"
                ));
            }
        }
        out.push_str("</Types>\n");
        out
    }

    fn warn(&mut self, node: &Node, reason: Reason) {
        self.warnings.push(Warning {
            node: kind(node),
            reason,
        });
    }

    /// A node beside the body, reported unless the margin has it written.
    fn off_body(&mut self, node: &Node, reason: Reason) {
        self.margin.off_body(
            node,
            Warning {
                node: kind(node),
                reason,
            },
        );
    }

    /// A sequence of nodes. Consecutive list items form one list.
    pub(super) fn nodes(&mut self, nodes: &[Node]) {
        let mut i = 0;
        while i < nodes.len() {
            if matches!(nodes[i], Node::ListItem { .. }) {
                let end = i + crate::list::extent(&nodes[i..]);
                let (items, beside): (Vec<&Node>, Vec<&Node>) = nodes[i..end]
                    .iter()
                    .partition(|n| matches!(n, Node::ListItem { .. }));
                for node in beside {
                    self.node(node);
                }
                self.list(&items);
                i = end;
            } else {
                self.node(&nodes[i]);
                i += 1;
            }
        }
    }

    /// One node. Exhaustive on purpose; see the crate documentation.
    fn node(&mut self, node: &Node) {
        match node {
            Node::Heading { level, text } => {
                self.heading(*level, &collapse_spaces(self.formulas.markdown(text)))
            }
            // The reader returns a blank paragraph as an empty text node, so
            // one is written for one; it is how Word keeps a blank line.
            Node::Paragraph { text } | Node::ListText { text, .. } => {
                self.paragraph(None, &self.formulas.markdown(text), true)
            }
            Node::InlineGroup { runs, md_text, .. } => {
                self.paragraph(None, &inline::from_group(md_text, runs), true)
            }
            Node::ScriptText { runs, .. } => {
                self.paragraph(None, &inline::from_script_runs(runs), true)
            }
            Node::CheckboxItem { checked, text } => self.checkbox(*checked, text),
            Node::ListItem { .. } => self.list(&[node]),
            Node::Code { text, pretty, .. } => {
                let code = pretty.as_deref().unwrap_or(text);
                for line in code.lines() {
                    self.paragraph(Some("SourceCode"), &[plain(line)], true);
                }
            }
            Node::Table(table) => self.table(table, table.caption.as_deref()),
            Node::Picture {
                caption,
                caption_href,
                image,
                description,
                ..
            } => self.picture(
                caption.as_deref(),
                caption_href.as_deref(),
                image.as_ref(),
                media::alt_text(description.as_ref()),
            ),
            Node::Formula { latex, orig, .. } => {
                let source = if latex.is_empty() { orig } else { latex };
                self.paragraph(Some("SourceCode"), &[plain(source)], false);
            }
            // A standalone caption: one no picture or table claimed, which
            // the HTML backend emits for a figure that produced neither. The
            // Caption style is the one this writer already gives a table's or
            // picture's caption; the hyperlink annotation covers the whole
            // text, as it does in docling's Markdown.
            // The paragraph docling's own serializers render it as; the label does not
            // survive, since neither reader produces one.
            Node::LabeledText { .. } => self.node(&node.labeled_as_paragraph()),
            Node::Caption { text, href } => {
                self.paragraph(Some("Caption"), &caption_runs(text, href.as_deref()), false);
            }
            Node::Chart { table, caption, .. } if !table.rows.is_empty() => {
                self.table(table, caption.as_deref())
            }
            Node::Chart { caption, .. } => self.picture(caption.as_deref(), None, None, None),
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
                self.table(
                    &Table {
                        rows,
                        ..Table::default()
                    },
                    None,
                );
            }
            Node::TextDump(text) => {
                for block in text.split("\n\n") {
                    self.paragraph(None, &[plain(block)], false);
                }
            }
            Node::Group {
                layer: Some(layer), ..
            }
            | Node::Furniture { layer, .. } => self.off_body(node, Reason::Layer(layer.value())),
            Node::Group {
                layer: None,
                children,
                ..
            } => self.nodes(children),
            // The empty text the reader leaves after a table for each
            // multi-run paragraph in its cells, and makes again from the
            // table; written, it would come back as a blank paragraph.
            Node::DoclangOnly(inner) if matches!(inner.as_ref(), Node::Paragraph { text } if text.is_empty()) =>
                {}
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
                self.nodes(&track_lead(caption.as_deref(), cover.as_ref()));
                self.nodes(children);
            }
            Node::Located { inner, .. }
            | Node::Prov { inner, .. }
            | Node::Commented { inner, .. }
            | Node::Track { inner, .. }
            | Node::DoclangOnly(inner) => self.node(inner),
            Node::FurnitureText { .. } => {
                self.warn(node, Reason::Layer(ContentLayer::Furniture.value()))
            }
            Node::PageBreak => self
                .body
                .push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>\n"),
            Node::Anchor { id } => self.bookmark(id),
            // Page geometry has no content to carry and is not worth a warning,
            // and the text inside a picture is JSON-only in every other
            // serializer.
            Node::PageInfo { .. } | Node::PictureChildren(_) | Node::ProvContinuation { .. } => {}
            Node::CommentSection { .. } => self.off_body(node, Reason::Unsupported),
            Node::KeyValueGraph { .. } | Node::PageFurniture { .. } => {
                self.warn(node, Reason::Unsupported)
            }
            _ => self.warn(node, Reason::Unsupported),
        }
    }

    /// Level 1 is the document title; every other level is the target's
    /// heading one below it. `DESIGN.md` §5.
    fn heading(&mut self, level: u8, runs: &[Run]) {
        if is_blank(runs) {
            return;
        }
        inline::add_heading_bookmark(runs, &mut self.bookmark_names, &mut self.bookmarks);
        if level <= 1 {
            self.paragraph(Some("Title"), runs, false);
            return;
        }
        let n = (level - 1).min(MAX_HEADING);
        self.paragraph(Some(&format!("Heading{n}")), runs, false);
    }

    /// A paragraph in a style, or in the default one. A blank one is written
    /// empty when `keep_blank`, else not at all.
    fn paragraph(&mut self, style: Option<&str>, runs: &[Run], keep_blank: bool) {
        if is_blank(runs) {
            if keep_blank {
                match style {
                    Some(style) => self.body.push_str(&format!(
                        "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr></w:p>\n"
                    )),
                    None => self.body.push_str("<w:p/>\n"),
                }
            }
            return;
        }
        self.body.push_str("<w:p>");
        if let Some(style) = style {
            self.body
                .push_str(&format!("<w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>"));
        }
        self.runs(runs);
        self.body.push_str("</w:p>\n");
    }

    /// A checkbox content control, which is what the reader detects,
    /// followed by the text.
    fn checkbox(&mut self, checked: bool, text: &str) {
        let (state, glyph) = if checked { ("1", "☑") } else { ("0", "☐") };
        self.body.push_str(&format!(
            "<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val=\"{state}\"/><w14:checkedState w14:val=\"2612\" w14:font=\"MS Gothic\"/><w14:uncheckedState w14:val=\"2610\" w14:font=\"MS Gothic\"/></w14:checkbox></w:sdtPr><w:sdtContent><w:r><w:rPr><w:rFonts w:ascii=\"MS Gothic\" w:hAnsi=\"MS Gothic\" w:eastAsia=\"MS Gothic\"/></w:rPr><w:t>{glyph}</w:t></w:r></w:sdtContent></w:sdt>"
        ));
        let mut runs = vec![plain(" ")];
        runs.extend(self.formulas.markdown(text));
        self.runs(&runs);
        self.body.push_str("</w:p>\n");
    }

    /// The caption, the table, then its footnotes, which is the order
    /// docling's Markdown renders them in.
    fn table(&mut self, table: &Table, caption: Option<&str>) {
        if let Some(caption) = caption {
            self.paragraph(Some("Caption"), &self.formulas.markdown(caption), false);
        }
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        // Two tables back to back get the paragraph between them that keeps
        // Word from joining them into one; judged on what was written, since
        // the tables may sit in different groups or wrappers.
        if self.body.ends_with("</w:tbl>\n") {
            self.body.push_str("<w:p/>\n");
        }
        let cells = table.derive_cells();
        // Which anchor covers each grid position.
        let mut covered = vec![vec![None; columns]; table.rows.len()];
        for (index, cell) in cells.iter().enumerate() {
            for row in covered
                .iter_mut()
                .take(cell.start_row + cell.row_span)
                .skip(cell.start_row)
            {
                for slot in row
                    .iter_mut()
                    .take(cell.start_col + cell.col_span)
                    .skip(cell.start_col)
                {
                    *slot = Some(index);
                }
            }
        }
        let is_header = |r: usize| {
            cells
                .iter()
                .filter(|c| c.start_row == r)
                .all(|c| c.column_header)
        };
        let header_rows = (0..table.rows.len()).take_while(|&r| is_header(r)).count();
        let around = self.cell_width;
        let widths = column_widths(
            &column_needs(table, &self.formulas),
            around.unwrap_or(TEXT_WIDTH_IN),
            TEXT_EM_IN,
            CELL_SIDES_IN,
        );
        let twips = |inches: f64| (inches * TWIPS_PER_INCH) as usize;
        self.body.push_str(
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblLook w:val=\"04A0\"/></w:tblPr><w:tblGrid>",
        );
        for &width in &widths {
            self.body
                .push_str(&format!("<w:gridCol w:w=\"{}\"/>", twips(width)));
        }
        self.body.push_str("</w:tblGrid>\n");
        for (r, row) in covered.iter().enumerate() {
            self.body.push_str("<w:tr>");
            if r < header_rows {
                self.body.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            for (c, slot) in row.iter().enumerate() {
                let Some(index) = *slot else {
                    self.body.push_str(&format!(
                        "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>",
                        twips(widths[c])
                    ));
                    continue;
                };
                let cell = &cells[index];
                if cell.start_col != c {
                    continue; // inside a horizontal span: no cell of its own
                }
                let width: f64 = widths.iter().skip(c).take(cell.col_span).sum();
                let mut props = format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", twips(width));
                if cell.col_span > 1 {
                    props.push_str(&format!("<w:gridSpan w:val=\"{}\"/>", cell.col_span));
                }
                if cell.start_row != r {
                    // A vertical continuation: a cell that says so and nothing else.
                    props.push_str("<w:vMerge/>");
                    self.body
                        .push_str(&format!("<w:tc><w:tcPr>{props}</w:tcPr><w:p/></w:tc>"));
                    continue;
                }
                if cell.row_span > 1 {
                    props.push_str("<w:vMerge w:val=\"restart\"/>");
                }
                self.body
                    .push_str(&format!("<w:tc><w:tcPr>{props}</w:tcPr>"));
                self.cell_width = Some(width - CELL_SIDES_IN);
                let start = self.body.len();
                let blocks = table
                    .cell_blocks
                    .as_ref()
                    .and_then(|b| b.get(r))
                    .and_then(|row| row.get(c))
                    .filter(|blocks| !blocks.is_empty());
                for (_, _, id) in table.cell_anchors.iter().filter(|a| (a.0, a.1) == (r, c)) {
                    self.bookmark(id);
                }
                match blocks {
                    Some(blocks) => self.nodes(blocks),
                    None => {
                        let style = if r < header_rows {
                            "TableHead"
                        } else {
                            "TableText"
                        };
                        let runs = self.formulas.markdown(&cell.text);
                        if is_blank(&runs) {
                            self.body.push_str("<w:p/>");
                        } else {
                            self.paragraph(Some(style), &runs, false);
                        }
                    }
                }
                self.cell_width = around;
                // A cell ends in a paragraph, or Word calls the file corrupt.
                if self.body.len() == start || self.body.ends_with("</w:tbl>\n") {
                    self.body.push_str("<w:p/>");
                }
                self.body.push_str("</w:tc>");
            }
            self.body.push_str("</w:tr>\n");
        }
        self.body.push_str("</w:tbl>\n");
        for note in &table.footnotes {
            self.paragraph(None, &self.formulas.markdown(note), false);
        }
    }

    /// The caption, then the picture in its own paragraph. A picture without
    /// bytes is written as the grey placeholder and reported.
    fn picture(
        &mut self,
        caption: Option<&str>,
        caption_href: Option<&str>,
        image: Option<&PictureImage>,
        alt: Option<&str>,
    ) {
        if let Some(caption) = caption {
            self.paragraph(Some("Caption"), &caption_runs(caption, caption_href), false);
        }
        let size = media::fit(image, self.cell_width.unwrap_or(TEXT_WIDTH_IN));
        let (width_in, height_in) = size;
        let (media_type, bytes) = match image {
            Some(image) => (image.mimetype.as_str(), image.data.as_slice()),
            None => {
                self.warnings.push(Warning {
                    node: "picture",
                    reason: Reason::Placeholder,
                });
                ("image/png", PLACEHOLDER_PNG)
            }
        };
        let (rid, index, extension, svg) = match media::fallback_png(media_type, bytes, size) {
            Some(png) => {
                let (rid, index, extension) = self.media_part("image/png", &png);
                let (svg_rid, ..) = self.media_part(media_type, bytes);
                (rid, index, extension, Some(svg_rid))
            }
            None => {
                let (rid, index, extension) = self.media_part(media_type, bytes);
                (rid, index, extension, None)
            }
        };
        // Word's own form for a vector picture: the PNG is the blip every
        // reader draws, and Word 2016 and later draw the SVG it carries.
        let blip = match svg {
            Some(svg_rid) => format!(
                "<a:blip r:embed=\"{rid}\"><a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{svg_rid}\"/></a:ext></a:extLst></a:blip>"
            ),
            None => format!("<a:blip r:embed=\"{rid}\"/>"),
        };
        let cx = (width_in * EMU_PER_INCH).round() as u64;
        let cy = (height_in * EMU_PER_INCH).round() as u64;
        let descr = alt.map_or(String::new(), |a| format!(" descr=\"{}\"", xml::attr(a)));
        self.body.push_str(&format!(
            "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{index}\" name=\"Picture {index}\"{descr}/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{index}\" name=\"image{index}.{extension}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>\n"
        ));
    }

    /// A media part with its relationship: the relationship id, the part's
    /// number and its extension.
    fn media_part(&mut self, media_type: &str, bytes: &[u8]) -> (String, usize, &'static str) {
        let index = self.media.len() + 1;
        let extension = media::extension(media_type);
        let part = format!("word/media/image{index}.{extension}");
        self.media.push(Media {
            part: part.clone(),
            extension,
            media_type: media_type.to_string(),
            bytes: bytes.to_vec(),
        });
        self.rels.push(Rel::Image(part));
        (rel_id(self.rels.len() - 1), index, extension)
    }

    /// A bookmark for the next paragraph with text.
    fn bookmark(&mut self, id: &str) {
        self.bookmark_names.insert(id.to_string());
        self.bookmarks.push(id.to_string());
    }

    /// The runs of one paragraph, after the bookmarks waiting for it.
    /// Consecutive runs with the same link share one `w:hyperlink`.
    pub(super) fn runs(&mut self, runs: &[Run]) {
        for name in std::mem::take(&mut self.bookmarks) {
            let id = self.bookmarks_written;
            self.bookmarks_written += 1;
            self.body.push_str(&format!(
                "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/><w:bookmarkEnd w:id=\"{id}\"/>",
                xml::attr(&bookmark_name(&name))
            ));
        }
        let comments = self.margin.comments_on(runs);
        self.runs_under(runs, comments);
    }

    /// The runs of one paragraph, between the comments that start before them
    /// and the ones that end after.
    fn runs_under(&mut self, runs: &[Run], comments: Marks) {
        for (id, comment) in comments.starts {
            self.body
                .push_str(&format!("<w:commentRangeStart w:id=\"{id}\"/>"));
            self.comments.push(comment);
        }
        let runs = merge_adjacent(outside_links(runs));
        let mut open_href: Option<&str> = None;
        for run in &runs {
            if run.href.as_deref() != open_href {
                if open_href.is_some() {
                    self.body.push_str("</w:hyperlink>");
                }
                open_href = run.href.as_deref();
                if let Some(href) = open_href {
                    // In a cell, an empty underlined run before the link: the
                    // reader keeps a cell's links only when it finds run
                    // formatting, and it looks at the paragraph's direct runs,
                    // never inside a hyperlink. The run shows nothing.
                    if self.cell_width.is_some() {
                        self.body
                            .push_str("<w:r><w:rPr><w:u w:val=\"single\"/></w:rPr></w:r>");
                    }
                    // A link into the document names its bookmark; the
                    // reader resolves `w:anchor` and drops a relationship
                    // whose target starts with `#`.
                    match href.strip_prefix('#').filter(|id| !id.is_empty()) {
                        Some(id) => self.body.push_str(&format!(
                            "<w:hyperlink w:anchor=\"{}\">",
                            xml::attr(&bookmark_name(id))
                        )),
                        None => {
                            let rid = self.hyperlink(href);
                            self.body.push_str(&format!("<w:hyperlink r:id=\"{rid}\">"));
                        }
                    }
                }
            }
            self.run(run);
        }
        if open_href.is_some() {
            self.body.push_str("</w:hyperlink>");
        }
        for id in comments.ends {
            self.body.push_str(&format!(
                "<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>"
            ));
        }
    }

    /// The relationship for a link target, one per distinct target.
    fn hyperlink(&mut self, target: &str) -> String {
        let index = match self
            .rels
            .iter()
            .position(|r| matches!(r, Rel::Hyperlink(t) if t == target))
        {
            Some(i) => i,
            None => {
                self.rels.push(Rel::Hyperlink(target.to_string()));
                self.rels.len() - 1
            }
        };
        rel_id(index)
    }

    /// One `w:r`: its properties, then its text with breaks as elements.
    fn run(&mut self, run: &Run) {
        let mut props = String::new();
        if run.href.is_some() {
            props.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
        }
        if run.code {
            props.push_str(
                "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>",
            );
        }
        if run.bold {
            props.push_str("<w:b/><w:bCs/>");
        }
        if run.italic {
            props.push_str("<w:i/><w:iCs/>");
        }
        if run.strike {
            props.push_str("<w:strike/>");
        }
        if run.underline {
            props.push_str("<w:u w:val=\"single\"/>");
        }
        match run.script {
            Position::Baseline => {}
            Position::Sub => props.push_str("<w:vertAlign w:val=\"subscript\"/>"),
            Position::Super => props.push_str("<w:vertAlign w:val=\"superscript\"/>"),
        }
        self.body.push_str("<w:r>");
        if !props.is_empty() {
            self.body.push_str(&format!("<w:rPr>{props}</w:rPr>"));
        }
        for (i, line) in run.text.split('\n').enumerate() {
            if i > 0 {
                self.body.push_str("<w:br/>");
            }
            if !line.is_empty() {
                self.body.push_str(&format!(
                    "<w:t xml:space=\"preserve\">{}</w:t>",
                    xml::text(line)
                ));
            }
        }
        self.body.push_str("</w:r>");
    }
}

/// The id of the n-th relationship beyond the two fixed ones.
const TWIPS_PER_INCH: f64 = 1440.0;
/// The margins at the two sides of a cell, 108 twips each in `styles.xml`.
const CELL_SIDES_IN: f64 = 2.0 * 108.0 / TWIPS_PER_INCH;

/// The longest bookmark name Word keeps; it cuts a longer one when it opens
/// the document, and the links to it break.
const MAX_BOOKMARK: usize = 40;

/// A bookmark's name for an identifier: the identifier itself, or its start
/// and a hash of all of it when it is too long.
fn bookmark_name(id: &str) -> Cow<'_, str> {
    if id.encode_utf16().count() <= MAX_BOOKMARK {
        return Cow::Borrowed(id);
    }
    // FNV-1a: the name must be the same in every run and every build.
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let suffix = format!("-{hash:08x}");
    let mut room = MAX_BOOKMARK - suffix.len();
    let start = id.chars().take_while(|c| {
        let fits = c.len_utf16() <= room;
        room = room.saturating_sub(c.len_utf16());
        fits
    });
    Cow::Owned(start.chain(suffix.chars()).collect())
}

fn rel_id(index: usize) -> String {
    format!("rId{}", index + 3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use docling_core::CaptionParent;

    fn body_of(doc: &DoclingDocument) -> String {
        let mut writer = Writer::default();
        writer.nodes(doc.nodes());
        writer.body
    }

    #[test]
    fn a_standalone_caption_is_a_caption_paragraph_under_its_link() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Caption {
            text: "Figure 2: **the** rig".into(),
            href: Some("https://a.org/rig".into()),
        });
        doc.push(Node::Caption {
            text: String::new(),
            href: None,
        });
        let mut writer = Writer::default();
        writer.nodes(doc.nodes());
        let body = &writer.body;
        assert!(body.contains(r#"<w:pStyle w:val="Caption"/>"#));
        assert!(body.contains(
            "<w:rStyle w:val=\"Hyperlink\"/><w:b/><w:bCs/></w:rPr><w:t xml:space=\"preserve\">the</w:t>"
        ));
        // The annotation covers the whole caption, so the bold run is linked
        // along with the plain ones, and one relationship serves them all.
        assert_eq!(body.matches("<w:hyperlink r:id=\"rId3\">").count(), 3);
        assert_eq!(writer.rels.len(), 1);
        // An empty caption is no paragraph, as it is no line in Markdown.
        assert_eq!(body.matches(r#"<w:pStyle w:val="Caption"/>"#).count(), 1);
    }

    #[test]
    fn a_picture_caption_keeps_its_link() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Picture {
            caption: Some("Figure 1: the **rig**".into()),
            caption_href: Some("https://a.org/rig".into()),
            image: None,
            classification: None,
            description: None,
            caption_parent: CaptionParent::Body,
            caption_location: None,
        });
        let mut writer = Writer::default();
        writer.nodes(doc.nodes());
        assert!(writer.body.contains(r#"<w:pStyle w:val="Caption"/>"#));
        // The annotation covers the whole caption, the bold run with it,
        // and one relationship serves both runs; the other is the image part.
        assert_eq!(writer.body.matches("<w:hyperlink r:id=").count(), 2);
        assert_eq!(
            writer
                .rels
                .iter()
                .filter(|r| matches!(r, Rel::Hyperlink(_)))
                .count(),
            1
        );
    }

    #[test]
    fn a_provenance_wrapper_is_written_as_what_it_wraps() {
        let mut doc = DoclingDocument::new("t");
        let mut inner = DoclingDocument::new("i");
        inner.add_heading(2, "Wrapped");
        let heading = inner.nodes_mut().remove(0);
        doc.push(Node::Prov {
            inner: Box::new(heading),
            page_no: 1,
            bbox: [0.0, 0.0, 1.0, 1.0],
            bottom_left: false,
            charspan: [0, 0],
            seq: None,
        });
        let body = body_of(&doc);
        assert!(body.contains(r#"<w:pStyle w:val="Heading1"/>"#));
        assert!(body.contains("Wrapped"));
    }

    #[test]
    fn title_and_headings_follow_the_reader_convention() {
        let mut doc = DoclingDocument::new("t");
        doc.add_heading(1, "Report");
        doc.add_heading(2, "Intro");
        doc.add_heading(12, "Deep");
        let body = body_of(&doc);
        assert!(body.contains(
            r#"<w:pStyle w:val="Title"/></w:pPr><w:bookmarkStart w:id="0" w:name="report"/><w:bookmarkEnd w:id="0"/><w:r><w:t xml:space="preserve">Report</w:t>"#
        ));
        assert!(body.contains(
            r#"<w:pStyle w:val="Heading1"/></w:pPr><w:bookmarkStart w:id="1" w:name="intro"/><w:bookmarkEnd w:id="1"/><w:r><w:t xml:space="preserve">Intro</w:t>"#
        ));
        assert!(body.contains(r#"<w:pStyle w:val="Heading9"/>"#));
    }

    #[test]
    fn runs_carry_their_properties_and_links_share_a_relationship() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("**b** [x](https://a.org/) and [y](https://a.org/)\nnext");
        let mut writer = Writer::default();
        writer.nodes(doc.nodes());
        assert!(
            writer
                .body
                .contains("<w:rPr><w:b/><w:bCs/></w:rPr><w:t xml:space=\"preserve\">b</w:t>")
        );
        assert_eq!(
            writer.body.matches("<w:hyperlink r:id=\"rId3\">").count(),
            2
        );
        assert_eq!(writer.rels.len(), 1);
        assert!(
            writer
                .body
                .contains("<w:br/><w:t xml:space=\"preserve\">next</w:t>")
        );
        assert!(
            writer
                .rels(DOCUMENT_RELS)
                .contains("Target=\"https://a.org/\" TargetMode=\"External\"")
        );
    }

    #[test]
    fn blank_paragraphs_are_kept_and_code_is_one_paragraph_per_line() {
        let mut doc = DoclingDocument::new("t");
        doc.add_paragraph("");
        doc.push(Node::Code {
            language: None,
            text: "a\n\nb".into(),
            orig: None,
            pretty: None,
        });
        let body = body_of(&doc);
        assert!(body.starts_with("<w:p/>\n"));
        assert_eq!(body.matches("<w:pStyle w:val=\"SourceCode\"/>").count(), 3);
    }

    #[test]
    fn tables_span_with_grid_span_and_vmerge() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Table(Table {
            cell_anchors: Vec::new(),
            rows: vec![
                vec!["A".into(), "B".into(), "C".into()],
                vec!["wide".into(), "wide".into(), "tall".into()],
                vec!["x".into(), "y".into(), "tall".into()],
            ],
            location: None,
            structure: Some(docling_core::TableStructure {
                header_row: vec![true, false, false],
                col_continuation: vec![vec![false; 3], vec![false, true, false], vec![false; 3]],
                row_continuation: vec![vec![false; 3], vec![false; 3], vec![false, false, true]],
                row_header: Vec::new(),
                col_header: Vec::new(),
            }),
            cell_blocks: None,
            caption: None,
            caption_parent: CaptionParent::Body,
            caption_location: None,
            cells: None,
            footnotes: Vec::new(),
            document_index: false,
            footnotes_as_runs: false,
            exact_cell_boxes: None,
        }));
        let body = body_of(&doc);
        assert_eq!(body.matches("<w:tblHeader/>").count(), 1);
        assert!(body.contains("<w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:pPr><w:pStyle w:val=\"TableText\"/></w:pPr><w:r><w:t xml:space=\"preserve\">wide</w:t></w:r></w:p>\n</w:tc>"));
        assert!(body.contains("<w:vMerge w:val=\"restart\"/>"));
        assert!(body.contains("<w:vMerge/></w:tcPr><w:p/></w:tc>"));
        assert_eq!(
            body.matches("<w:tc>").count(),
            8,
            "no cell for the spanned-over position"
        );
    }

    #[test]
    fn a_marked_pdf_item_writes_its_runs_at_their_script_positions() {
        use docling_core::{Script, ScriptRun};
        let run = |text: &str, script| ScriptRun {
            text: text.into(),
            script,
            prov: Vec::new(),
            hyperlink: None,
        };
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::ScriptText {
            inner: Box::new(Node::Paragraph { text: "H2O".into() }),
            runs: vec![
                run("H", Script::Baseline),
                run("2", Script::Sub),
                run("O", Script::Baseline),
            ],
        });
        let body = body_of(&doc);
        assert!(body.contains(
            "<w:r><w:rPr><w:vertAlign w:val=\"subscript\"/></w:rPr><w:t xml:space=\"preserve\">2</w:t></w:r>"
        ));
        assert_eq!(body.matches("<w:p>").count(), 1);
    }

    #[test]
    fn a_tables_footnotes_follow_it() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Table(Table {
            rows: vec![vec!["a".into(), "b".into()]],
            footnotes: vec!["* estimated".into()],
            ..Table::default()
        }));
        let body = body_of(&doc);
        let table_end = body.find("</w:tbl>").expect("a table");
        let note = body.find("estimated").expect("the footnote");
        assert!(note > table_end);
    }

    #[test]
    fn a_picture_is_a_media_part_with_a_relationship_and_a_content_type() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::Picture {
            caption: None,
            caption_href: None,
            image: None,
            classification: None,
            description: None,
            caption_parent: CaptionParent::Body,
            caption_location: None,
        });
        let mut writer = Writer::default();
        writer.nodes(doc.nodes());
        assert_eq!(writer.media[0].part, "word/media/image1.png");
        assert!(writer.body.contains("<a:blip r:embed=\"rId3\"/>"));
        assert!(
            writer
                .rels(DOCUMENT_RELS)
                .contains("Target=\"media/image1.png\"")
        );
        assert!(
            writer
                .content_types()
                .contains("<Default Extension=\"png\" ContentType=\"image/png\"/>")
        );
        assert_eq!(writer.warnings[0].reason, Reason::Placeholder);
    }

    #[test]
    fn a_checkbox_is_a_content_control() {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::CheckboxItem {
            checked: true,
            text: "done".into(),
        });
        let body = body_of(&doc);
        assert!(body.contains("<w14:checked w14:val=\"1\"/>"));
        assert!(body.contains("<w:t>☑</w:t>"));
        assert!(body.contains("<w:t xml:space=\"preserve\"> done</w:t>"));
    }
}
