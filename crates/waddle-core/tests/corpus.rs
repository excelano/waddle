//! The corpus round trip: every document docling.rs's own test corpus holds
//! in the formats waddle cares about, read by docling, written as ODT, read
//! back, and checked for three properties. `DESIGN.md` §6.
//!
//! The corpus is the clone at `~/clones/docling.rs`, or `WADDLE_CORPUS`
//! pointing at its `crates/docling/tests/data`. Without it the test skips
//! and says so; `cargo test` does not imply a checkout.
//!
//! The properties are chosen to survive the diffs the reader cannot close,
//! so they hold across the corpus rather than on a curated subset: every
//! piece of body text in the source, with a space wherever it has one, is
//! somewhere in the result, tables and
//! pictures are as many as they were, and a second trip is a fixed point.
//!
//! A second test converts every package in LibreOffice and looks at the
//! pages: each word of the package is on them, a list has the same numbers
//! in each format, and nothing on a slide overlaps or runs off it unreported.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use docling::{DocumentConverter, InputFormat, SourceDocument};
use docling_core::tree::{ItemTree, TreeKind};
use docling_core::{ContentLayer, DoclingDocument, Node};
use waddle_core::{Output, Reason, Target, docx, odp, ods, odt, pptx, xlsx};

const FORMATS: &[&str] = &["md", "doc", "docx", "odf", "html", "pptx", "xlsx"];

const TARGETS: [Target; 6] = [
    Target::Odt,
    Target::Docx,
    Target::Ods,
    Target::Odp,
    Target::Xlsx,
    Target::Pptx,
];

const SLIDES: [Target; 2] = [Target::Odp, Target::Pptx];

/// How many documents, or LibreOffice instances, are worked on at a time.
const WORKERS: usize = 4;

/// The height of an ODP's slides in centimeters.
const ODP_HEIGHT: f64 = 15.75;
const EMU_PER_CM: f64 = 360_000.0;

/// The crate's own data directory, and the repository-root mirror beside it.
/// docling.rs 1.50 moved most sources out of the crate into a mirror at the
/// repository root, leaving a `mirror.txt` manifest in their place, so a
/// format's sources are now in either directory or both.
fn corpus() -> Option<(PathBuf, PathBuf)> {
    let dir = match std::env::var_os("WADDLE_CORPUS") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?)
            .join("clones/docling.rs/crates/docling/tests/data"),
    };
    if !dir.is_dir() {
        return None;
    }
    // <root>/crates/docling/tests/data upwards four is <root>.
    let mirror = dir
        .ancestors()
        .nth(4)
        .map_or_else(PathBuf::new, |root| root.join("tests").join("data"));
    Some((dir, mirror))
}

/// Every source a format has: the files the crate still carries itself, plus
/// the ones its `mirror.txt` names in the repository-root mirror. The
/// manifest is the authority rather than the mirror's directory listing,
/// because the mirror keeps a rendered `.pdf` beside each source and those
/// are not this suite's to read.
fn sources((dir, mirror): &(PathBuf, PathBuf), format: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join(format).join("sources"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    if let Ok(manifest) = std::fs::read_to_string(dir.join(format).join("mirror.txt")) {
        for name in manifest.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let path = mirror.join(format).join("sources").join(name);
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}

fn write(target: Target, doc: &DoclingDocument) -> Result<Output, String> {
    match target {
        Target::Odt => odt::write(doc),
        Target::Docx => docx::write(doc),
        Target::Ods => ods::write(doc),
        Target::Odp => odp::write(doc),
        Target::Xlsx => xlsx::write(doc),
        Target::Pptx => pptx::write(doc),
    }
    .map_err(|e| e.to_string())
}

fn read_back(target: Target, name: &str, bytes: Vec<u8>) -> Result<DoclingDocument, String> {
    let format = match target {
        Target::Odt => InputFormat::Odt,
        Target::Docx => InputFormat::Docx,
        Target::Ods => InputFormat::Ods,
        Target::Odp => InputFormat::Odp,
        Target::Xlsx => InputFormat::Xlsx,
        Target::Pptx => InputFormat::Pptx,
    };
    let source = SourceDocument::from_bytes(name, format, bytes);
    DocumentConverter::new()
        .convert(source)
        .map(|r| r.document)
        .map_err(|e| format!("reader refused the package: {e}"))
}

/// The letters and digits of a text, with docling's HTML entities decoded
/// first: what survives a trip is the words, not the markers, spacing or
/// escaping around them.
fn words(s: &str) -> String {
    spaced_words(s).replace(' ', "")
}

/// [`words`] with one space wherever the text has any.
fn spaced_words(s: &str) -> String {
    let kept: String = s
        .replace("[x]", "")
        .replace("[ ]", "")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A piece of body text, and whether a heading holds it: the DOCX reader
/// returns a heading as plain text.
struct Piece {
    text: String,
    heading: bool,
}

impl From<String> for Piece {
    fn from(text: String) -> Self {
        Piece {
            text,
            heading: false,
        }
    }
}

/// The body text pieces a reader must give back: everything a person reads.
/// The body's text pieces into `out`, and the ids of its anchors into
/// `anchors`.
fn body_text(nodes: &[Node], out: &mut Vec<Piece>, anchors: &mut HashSet<String>) {
    for node in nodes {
        match node {
            Node::Heading { text, .. } => {
                waddle_core::heading_identifier(text, anchors);
                out.push(Piece {
                    text: text.clone(),
                    heading: true,
                })
            }
            Node::Paragraph { text }
            | Node::ListText { text, .. }
            | Node::CheckboxItem { text, .. } => out.push(text.clone().into()),
            // The Markdown has the runs' text and the links the runs lack.
            Node::InlineGroup { md_text, .. } => out.push(md_text.clone().into()),
            // The DocLang-only form is what the writer takes when present.
            Node::ListItem {
                text,
                dclx,
                layer: None,
                ..
            } => out.push(
                dclx.as_ref()
                    .map_or(text.clone(), |d| d.text.clone())
                    .into(),
            ),
            Node::Code { text, .. } => out.push(text.clone().into()),
            // A cell's blocks in place of its flat text, in the order a
            // reader that nests rather than flattens would give them. A
            // merged cell's blocks live on its anchor, the position it starts
            // at, and every position it covers reads them there.
            Node::Table(table) | Node::Chart { table, .. } => {
                let span_anchors = table.span_anchors();
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, text) in row.iter().enumerate() {
                        let (ar, ac) = span_anchors[r][c];
                        match table
                            .cell_blocks
                            .as_ref()
                            .and_then(|b| b.get(ar))
                            .and_then(|row| row.get(ac))
                            .filter(|blocks| !blocks.is_empty())
                        {
                            Some(blocks) => body_text(blocks, out, anchors),
                            None => out.push(text.clone().into()),
                        }
                    }
                }
                if let Some(caption) = &table.caption {
                    out.push(caption.clone().into());
                }
                out.extend(table.footnotes.iter().cloned().map(Piece::from));
            }
            Node::Picture { caption, .. } => out.extend(caption.clone().map(Piece::from)),
            // A standalone caption is a paragraph of its own, so its text
            // comes back like any other paragraph's.
            Node::Caption { text, .. } => out.push(text.clone().into()),
            // Its link and level are beside its text, as an inline group's
            // link is in its Markdown.
            Node::LabeledText { .. } => body_text(
                std::slice::from_ref(node.labeled_as_paragraph().as_ref()),
                out,
                anchors,
            ),
            Node::Group {
                layer: None,
                children,
                ..
            } => body_text(children, out, anchors),
            Node::TrackItem {
                caption, children, ..
            } => {
                out.extend(caption.clone().map(Piece::from));
                body_text(children, out, anchors);
            }
            Node::Located { inner, .. }
            | Node::Prov { inner, .. }
            | Node::Commented { inner, .. }
            | Node::Track { inner, .. }
            | Node::ScriptText { inner, .. }
            | Node::DoclangOnly(inner) => body_text(std::slice::from_ref(inner), out, anchors),
            // Written, but not as text this comparison can follow: a
            // formula becomes its source in a code paragraph, a field
            // region a table of its items, a text dump a run of paragraphs.
            Node::Formula { .. } | Node::FieldRegion { .. } | Node::TextDump(_) => {}
            // Dropped by the writer, by layer or by kind, so none of their
            // text is expected on the way back. DESIGN.md §5.
            Node::ListItem { .. }
            | Node::Group { .. }
            | Node::Furniture { .. }
            | Node::FurnitureText { .. }
            | Node::PageFurniture { .. }
            | Node::CommentSection { .. }
            | Node::KeyValueGraph { .. }
            | Node::PictureChildren(_)
            | Node::PageInfo { .. }
            | Node::ProvContinuation { .. } => {}
            // No text of its own.
            Node::Anchor { id } => {
                anchors.insert(id.clone());
            }
            Node::PageBreak => {}
            other => panic!("a node to decide: {other:?}"),
        }
    }
}

/// The corpus documents whose tables cannot survive a sheet, listed by name
/// rather than tolerated in general. The ODS reader rebuilds a table by
/// flood-filling the non-empty cells of a sheet, so a table whose filled cells
/// are not 4-connected returns as several tables, and one with no filled cells
/// at all does not return: `odf_presentation_02.odp` and
/// `lists_and_forms.fodt` have a 1x1 table holding an empty string, and a
/// spreadsheet has no way to say that a table was there. The rest hold merged or sparse tables whose blank interiors are
/// the gaps the flood fill parts on. DESIGN.md §6.
const SPARSE_IN_A_SHEET: &[&str] = &[
    "doc_huge_papx_table.doc",
    "word2_heading_styles.doc",
    "lists_and_forms.fodt",
    "odf_presentation_01.odp",
    "odf_presentation_02.odp",
    "powerpoint_sample.pptx",
    "word_tables.docx",
];

/// Whether this document's tables are among the ones a sheet cannot hold.
fn sparse_in_a_sheet(target: Target, name: &str) -> bool {
    target == Target::Ods && SPARSE_IN_A_SHEET.contains(&name)
}

/// The corpus documents whose DOCX second trip loses the empty DocLang-only
/// texts the reader leaves after a table, one for each multi-run paragraph in
/// its cells. The first trip's reader splits those paragraphs into one cell
/// block per run, the writer writes the blocks as they came, and the second
/// trip's reader finds no multi-run paragraph to leave a text for. Every cell
/// is the same on both trips. DESIGN.md §6.
const ORPHAN_TEXTS_IN_DOCX: &[&str] = &["html_inline_group_in_table_cell.html"];

fn orphan_texts_in_docx(target: Target, name: &str) -> bool {
    target == Target::Docx && ORPHAN_TEXTS_IN_DOCX.contains(&name)
}

/// A source piece as the target's reader can return it. The marker docling's
/// Markdown has in a picture's place is not text, and is not written. The DOCX reader
/// returns a heading as plain text, so every link in one comes back as its
/// text alone, and it resolves a link to a bare fragment only through a
/// bookmark, which the writer writes for each of the document's anchors, so
/// an internal link to anything else comes back as its text. It writes
/// each `&` of a link destination as `&amp;amp;`, escaping it twice where the
/// ODF reader writes it as it is. DESIGN.md §6.
fn as_the_reader_returns(target: Target, piece: &Piece, anchors: &HashSet<String>) -> String {
    let text = piece.text.replace("<!-- image -->", "");
    match target {
        Target::Docx => {}
        Target::Pptx => return without_destinations(&text),
        _ => return text,
    }
    let opener = if piece.heading { "](" } else { "](#" };
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(opener) {
        let Some(end) = destination_end(&rest[at + 2..]) else {
            out.push_str(&rest[..=at]);
            return out;
        };
        let destination = &rest[at + 2..at + 2 + end];
        let bookmarked = !piece.heading
            && destination
                .strip_prefix('#')
                .is_some_and(|id| anchors.contains(id));
        if bookmarked {
            out.push_str(&rest[..at + 2 + end + 1]);
        } else {
            out.push_str(&rest[..=at]);
        }
        rest = &rest[at + 2 + end + 1..];
    }
    out.push_str(rest);
    escaped_twice_in_destinations(&out)
}

/// `text` with no link destination in it: the PPTX reader returns the text of
/// a link alone. DESIGN.md §6.
fn without_destinations(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        out.push_str(&rest[..=at]);
        rest = &rest[at + 2..];
        let Some(end) = destination_end(rest) else {
            break;
        };
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `text` with every `&` inside a link destination written `&amp;amp;`. The
/// writer decodes an entity there once, so an `&amp;` counts as one `&`.
fn escaped_twice_in_destinations(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        out.push_str(&rest[..at + 2]);
        rest = &rest[at + 2..];
        let Some(end) = destination_end(rest) else {
            break;
        };
        let written = rest[..end].replace("&amp;", "&");
        out.push_str(&written.replace('&', "&amp;amp;"));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The corpus documents whose DOCX second trip is not a fixed point because
/// a link destination has an `&` in it: the reader escapes it twice, so each
/// trip adds an `amp;`. DESIGN.md §6.
const AMPERSAND_LINKS_IN_DOCX: &[&str] = &["docx_ampersand_targets.docx", "wiki_duck.html"];

fn ampersand_links_in_docx(target: Target, name: &str) -> bool {
    target == Target::Docx && AMPERSAND_LINKS_IN_DOCX.contains(&name)
}

/// The corpus documents whose DOCX second trip raises a list item: the DOCX
/// reader returns a second-level item with no first-level item before it at the
/// first level, and the next trip writes it there. DESIGN.md §6.
const NESTED_ITEM_ALONE_IN_DOCX: &[&str] = &["lists_and_forms.fodt"];

fn nested_item_alone_in_docx(target: Target, name: &str) -> bool {
    target == Target::Docx && NESTED_ITEM_ALONE_IN_DOCX.contains(&name)
}

/// The corpus documents whose comments change place on an ODT trip: the ODF
/// reader records none on a paragraph with more than one format, so the next
/// trip writes it after the content, and records one on a paragraph whose only
/// other format was a formula, which returns as text. DESIGN.md §6.
const COMMENTS_ON_FORMATS_IN_ODT: &[&str] = &["pandoc_comment_ranges.docx"];

fn comments_on_formats_in_odt(target: Target, name: &str) -> bool {
    target == Target::Odt && COMMENTS_ON_FORMATS_IN_ODT.contains(&name)
}

/// The corpus documents with alt text on a picture, which the ODF reader also
/// returns as text of the paragraph the picture is in, so the next trip writes
/// it as text. DESIGN.md §6.
const ALT_TEXT_IN_ODT: &[&str] = &[
    "docx_grouped_images.docx",
    "docx_rich_cells.docx",
    "pandoc_images.docx",
    "pandoc_picture_alt_dim.docx",
    "pandoc_picture_alt_dim.odt",
    "powerpoint_with_image.pptx",
    "test_emf_docx.docx",
    "text_document_03.odt",
    "word_sample.docx",
    "xlsx_08_one_cell_anchor.xlsx",
    "xlsx_emf.xlsx",
];

fn alt_text_in_odt(target: Target, name: &str) -> bool {
    target == Target::Odt && ALT_TEXT_IN_ODT.contains(&name)
}

/// Whether every picture with data returns with data: in DOCX, only when the
/// writer draws a PNG for each SVG.
fn svg_comes_back(target: Target) -> bool {
    target != Target::Docx || cfg!(feature = "svg-fallback")
}

/// The corpus documents with an entity shown as text in a cell, which the PPTX
/// reader returns without escaping it, so the next trip writes the character.
/// DESIGN.md §6.
const ENTITY_IN_A_CELL_IN_PPTX: &[&str] = &["html_blocks.md"];

fn entity_in_a_cell_in_pptx(target: Target, name: &str) -> bool {
    target == Target::Pptx && ENTITY_IN_A_CELL_IN_PPTX.contains(&name)
}

/// Whether the target's reader can return this picture as a picture at all.
/// The ODF reader, following docling's `_odf_image_can_be_bitmap`, takes no
/// `image/svg+xml` frame as a picture, and docling 2.53 and later render a
/// DOCX's DrawingML shapes and text boxes as SVG. DESIGN.md §6.
fn read_as_a_picture(target: Target, image: Option<&docling_core::PictureImage>) -> bool {
    let svg = image.is_some_and(|i| i.mimetype == "image/svg+xml");
    !(svg && matches!(target, Target::Odt | Target::Odp))
}

/// The placeholder as the DOCX reader returns it. That reader cannot measure
/// an SVG, so built without `svg-fallback`, which puts a PNG in front of one,
/// it returns an SVG picture as a picture without data; the writer writes a
/// picture without data as the placeholder, so the second trip returns the
/// placeholder where the first returned nothing. The comparison reads the
/// placeholder as no data, on both trips. DESIGN.md §6.
fn docx_placeholder() -> &'static str {
    static PLACEHOLDER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PLACEHOLDER.get_or_init(|| {
        let mut doc = DoclingDocument::new("placeholder");
        doc.push(Node::Picture {
            caption: None,
            caption_href: None,
            image: None,
            classification: None,
            description: None,
            caption_parent: Default::default(),
            caption_location: None,
        });
        let back = read_back(
            Target::Docx,
            "placeholder.docx",
            write(Target::Docx, &doc).unwrap().bytes,
        )
        .unwrap();
        let image = back.nodes().iter().find_map(|n| {
            if let Node::Picture { image, .. } = n {
                image.clone()
            } else {
                None
            }
        });
        format!(
            "image: Some({:?})",
            image.expect("the placeholder reads back as a picture")
        )
    })
}

/// A node as it is compared after a slide trip. A picture is as large as the
/// rest of the slide leaves room for. The PPTX reader returns every place, and
/// text whose formatting it does not return is smaller on the second trip.
fn without_places(shape: &str) -> String {
    [
        "display_size: Some([",
        "bbox: [",
        "charspan: [",
        "location: Some([",
        "location: [",
    ]
    .iter()
    .fold(shape.to_string(), |shape, field| {
        let mut parts = shape.split(field);
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            out.push_str(part.split_once(']').map_or(part, |(_, rest)| rest));
        }
        out
    })
}

/// The index of the `)` that closes a link destination, parentheses inside it
/// balanced: `Taxonomy_(biology))` closes at the second.
fn destination_end(dest: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in dest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// ODS is a spreadsheet: it writes the tabular nodes and reports every other
/// one as dropped (DESIGN.md §7), so the properties about body text and about
/// pictures are not its to satisfy. The table count and the fixed point are.
fn keeps_prose(target: Target) -> bool {
    match target {
        Target::Odt | Target::Docx | Target::Odp | Target::Pptx => true,
        Target::Ods | Target::Xlsx => false,
    }
}

/// What a trip counts: the nodes the writer turns into a table, the nodes
/// it turns into a picture, and the pictures that carry data.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Tables,
    Pictures,
    PicturesWithData,
}

/// The DOCX reader unwraps a one-cell table into its content by design
/// (DESIGN.md §6), so one is not counted for that target.
fn keeps_margins(target: Target) -> bool {
    matches!(target, Target::Odt | Target::Docx)
}

fn one_cell(target: Target, table: &docling_core::Table) -> bool {
    target == Target::Docx && table.rows.len() == 1 && table.rows[0].len() == 1
}

/// The PPTX reader returns no table without text, and a picture in a cell is
/// not written on a slide. DESIGN.md §6.
fn without_text(target: Target, table: &docling_core::Table) -> bool {
    let text = |cell: &String| words(&cell.replace("<!-- image -->", ""));
    target == Target::Pptx && table.rows.iter().flatten().all(|c| text(c).is_empty())
}

/// Every variant is spelled out and an unknown one panics: a wildcard once
/// counted a provenance-wrapped table as no table at all, and the corpus
/// reported it as a round-trip diff.
fn count(nodes: &[Node], want: Want, target: Target) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            Node::Group {
                layer: None,
                children,
                ..
            } => count(children, want, target),
            // A cover is written as a picture ahead of the cues.
            Node::TrackItem {
                cover, children, ..
            } => {
                let cover = cover.is_some()
                    && want != Want::Tables
                    && read_as_a_picture(target, cover.as_ref());
                usize::from(cover) + count(children, want, target)
            }
            Node::Located { inner, .. }
            | Node::Prov { inner, .. }
            | Node::Commented { inner, .. }
            | Node::Track { inner, .. }
            | Node::ScriptText { inner, .. }
            | Node::DoclangOnly(inner) => count(std::slice::from_ref(inner), want, target),
            // A one-cell table the DOCX reader unwraps returns as its
            // cell's content, so that content counts in its place.
            Node::Table(table) if one_cell(target, table) => table
                .cell_blocks
                .iter()
                .flatten()
                .flatten()
                .map(|blocks| count(blocks, want, target))
                .sum(),
            Node::Table(table) => usize::from(want == Want::Tables && !without_text(target, table)),
            // A field region is written as a table of its keys and values.
            Node::FieldRegion { .. } => usize::from(want == Want::Tables),
            // A chart with data is written as a table, one without as a
            // picture.
            Node::Chart { table, .. } => usize::from(match want {
                Want::Tables => !table.rows.is_empty() && !one_cell(target, table),
                Want::Pictures => table.rows.is_empty(),
                Want::PicturesWithData => false,
            }),
            Node::Picture { image, .. } => usize::from(match want {
                Want::Tables => false,
                Want::Pictures => read_as_a_picture(target, image.as_ref()),
                Want::PicturesWithData => {
                    image.is_some() && read_as_a_picture(target, image.as_ref())
                }
            }),
            // Neither a table nor a picture, in either target: written as
            // something else, or dropped by layer or by kind.
            Node::Heading { .. }
            | Node::Paragraph { .. }
            | Node::ListText { .. }
            | Node::CheckboxItem { .. }
            | Node::ListItem { .. }
            | Node::Code { .. }
            | Node::Formula { .. }
            | Node::Caption { .. }
            | Node::LabeledText { .. }
            | Node::Group { .. }
            | Node::InlineGroup { .. }
            | Node::Furniture { .. }
            | Node::FurnitureText { .. }
            | Node::CommentSection { .. }
            | Node::PageFurniture { .. }
            | Node::PageBreak
            | Node::PageInfo { .. }
            | Node::ProvContinuation { .. }
            | Node::Anchor { .. }
            | Node::KeyValueGraph { .. }
            | Node::PictureChildren(_)
            | Node::TextDump(_) => 0,
            other => panic!("a node to decide: {other:?}"),
        })
        .sum()
}

/// A node with every run of whitespace in it made one space. The reader
/// returns headings, list items and rich cells as flat Markdown, in which
/// underline, sub and superscript have no marker; on the second trip such a
/// run merges into its neighbour, and the reader's spacing around a run
/// depends on whether it was one. Everything but that count is compared.
fn shape(node: &Node) -> String {
    shape_of(&format!("{node:?}"))
}

fn shape_of(debug: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for c in debug.chars() {
        if c.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// The words of an item, or of what is under one with none of its own.
fn item_words(tree: &ItemTree, id: usize) -> String {
    let item = &tree.items[id];
    match &item.kind {
        TreeKind::Text { text, .. } if !text.is_empty() => words(text),
        TreeKind::Table { table, .. } => words(&table.rows.concat().join(" ")),
        _ => item
            .children
            .iter()
            .filter(|&&c| item.layer.is_some() || tree.items[c].layer.is_none())
            .map(|&c| item_words(tree, c))
            .collect(),
    }
}

/// A comment's words, with the time to the second: the readers write the
/// rest of it differently.
fn comment_words(text: &str) -> String {
    match text.split_once("time: ") {
        Some((author, rest)) => {
            let (time, text) = rest.split_once(']').unwrap_or((rest, ""));
            words(&format!("{author}{}{text}", &time[..time.len().min(19)]))
        }
        None => words(text),
    }
}

/// What stands beside the body: the first header and the first footer, the
/// comments, and the words each comment on a paragraph is on.
#[derive(Debug, PartialEq)]
struct Beside {
    parts: Vec<String>,
    comments: Vec<String>,
    anchored: Vec<String>,
}

fn beside(target: Target, doc: &DoclingDocument) -> Beside {
    let mut found = Beside {
        parts: Vec::new(),
        comments: Vec::new(),
        anchored: Vec::new(),
    };
    let Some(tree) = doc.item_tree() else {
        return found;
    };
    for name in ["page header", "page footer"] {
        let part = tree.body.iter().find(|&&id| {
            tree.items[id].layer == Some(ContentLayer::Furniture)
                && matches!(&tree.items[id].kind, TreeKind::Group { name: n, .. } if n == name)
                && !item_words(&tree, id).is_empty()
        });
        found
            .parts
            .extend(part.map(|&id| format!("{name}: {}", item_words(&tree, id))));
    }
    let text = |id: usize| match &tree.items[id].kind {
        TreeKind::Text { text, .. } => comment_words(text),
        _ => String::new(),
    };
    let inline = |id: usize| matches!(&tree.items[id].kind, TreeKind::Group { label, .. } if label == "inline");
    let mut started = HashSet::new();
    for (id, item) in tree.items.iter().enumerate() {
        if let TreeKind::Group { label, .. } = &item.kind
            && label == "comment_section"
        {
            found
                .comments
                .extend(item.children.iter().map(|&c| text(c)));
        }
        // The DOCX reader records no comment on a list item, and one on a
        // table or on nothing is written in a paragraph of its own.
        let unplaced = match &item.kind {
            TreeKind::Table { .. } => true,
            TreeKind::Text { label, .. } => {
                label == "list_item" && target == Target::Docx || item_words(&tree, id).is_empty()
            }
            _ => false,
        };
        if unplaced {
            continue;
        }
        // A comment is on a paragraph, whichever of its runs docling names.
        let paragraph = item.parent.filter(|&p| inline(p)).unwrap_or(id);
        for &comment in &item.comments {
            // The ODF reader records a comment where it starts, and there only
            // on a paragraph of one format.
            if target == Target::Odt && (!started.insert(comment) || inline(paragraph)) {
                continue;
            }
            let of = std::iter::once(comment).chain(tree.items[comment].children.iter().copied());
            for line in of.map(text).filter(|t| !t.is_empty()) {
                found
                    .anchored
                    .push(format!("{line} on {}", item_words(&tree, paragraph)));
            }
        }
    }
    found.comments.sort();
    found.anchored.sort();
    found.anchored.dedup();
    found
}

fn check(target: Target, path: &std::path::Path) -> Result<(), String> {
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let source = SourceDocument::from_file(path).map_err(|e| format!("docling: {e}"))?;
    let doc = match DocumentConverter::new().convert(source) {
        Ok(r) => r.document,
        Err(e) => {
            eprintln!("skipping {name}: docling cannot read it: {e}");
            return Ok(());
        }
    };
    let bytes = write(target, &doc)?.bytes;
    if let Some(dir) = std::env::var_os("WADDLE_DUMP") {
        std::fs::write(PathBuf::from(dir).join(format!("{name}.{target}")), &bytes).unwrap();
    }
    let back = read_back(target, &name, bytes)?;

    let mut pieces = Vec::new();
    let mut anchors = HashSet::new();
    body_text(doc.nodes(), &mut pieces, &mut anchors);
    let mut back_pieces = Vec::new();
    body_text(back.nodes(), &mut back_pieces, &mut HashSet::new());
    let haystack = spaced_words(
        &back_pieces
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    );
    let missing: Vec<&Piece> = pieces
        .iter()
        .filter(|p| {
            let w = spaced_words(&as_the_reader_returns(target, p, &anchors));
            !w.is_empty() && !haystack.contains(&w)
        })
        .collect();
    let mut problems = Vec::new();
    if !missing.is_empty() && keeps_prose(target) {
        problems.push(format!(
            "{} of {} text pieces missing after the trip, first: {:?}",
            missing.len(),
            pieces.len(),
            missing
                .iter()
                .take(3)
                .map(|p| p.text.chars().take(60).collect::<String>())
                .collect::<Vec<_>>()
        ));
    }
    let (tables, tables_back) = (
        count(doc.nodes(), Want::Tables, target),
        count(back.nodes(), Want::Tables, target),
    );
    if tables != tables_back && !sparse_in_a_sheet(target, &name) {
        problems.push(format!("{tables} tables in, {tables_back} out"));
    }
    let (pictures, pictures_back) = (
        count(doc.nodes(), Want::Pictures, target),
        count(back.nodes(), Want::Pictures, target),
    );
    if pictures != pictures_back && keeps_prose(target) {
        problems.push(format!("{pictures} pictures in, {pictures_back} out"));
    }
    // Every picture is written with bytes, its own or the placeholder's, so
    // every picture comes back with data; an SVG does from DOCX only through
    // the PNG the writer puts in front of it.
    let with_data_back = count(back.nodes(), Want::PicturesWithData, target);
    if with_data_back != pictures_back && keeps_prose(target) && svg_comes_back(target) {
        problems.push(format!(
            "{} of {pictures_back} pictures came back without data",
            pictures_back - with_data_back
        ));
    }
    if keeps_margins(target) {
        let (mut beside, mut beside_back) = (beside(target, &doc), beside(target, &back));
        if comments_on_formats_in_odt(target, &name) {
            beside.anchored.clear();
            beside_back.anchored.clear();
        }
        if beside != beside_back {
            problems.push(format!("beside the body {beside:?} became {beside_back:?}"));
        }
    }
    let again = read_back(target, &name, write(target, &back)?.bytes)?;
    let second = |node: &Node| {
        let seen = shape(node);
        if target == Target::Docx {
            seen.replace(&shape_of(docx_placeholder()), "image: None")
        } else if matches!(target, Target::Odp | Target::Pptx) {
            without_places(&seen)
        } else {
            seen
        }
    };
    let same = again.nodes().len() == back.nodes().len()
        && again
            .nodes()
            .iter()
            .zip(back.nodes())
            .all(|(a, b)| second(a) == second(b));
    if !same
        && !sparse_in_a_sheet(target, &name)
        && !orphan_texts_in_docx(target, &name)
        && !ampersand_links_in_docx(target, &name)
        && !nested_item_alone_in_docx(target, &name)
        && !comments_on_formats_in_odt(target, &name)
        && !alt_text_in_odt(target, &name)
        && !entity_in_a_cell_in_pptx(target, &name)
    {
        let first = again
            .nodes()
            .iter()
            .zip(back.nodes())
            .position(|(a, b)| second(a) != second(b))
            .map_or(String::from("node count differs"), |i| {
                let (before, after) = (second(&back.nodes()[i]), second(&again.nodes()[i]));
                let same = before
                    .chars()
                    .zip(after.chars())
                    .take_while(|(a, b)| a == b);
                let start = same.count().saturating_sub(40);
                let part = |s: &str| s.chars().skip(start).take(140).collect::<String>();
                format!(
                    "first at node {i}: {} became {}",
                    part(&before),
                    part(&after)
                )
            });
        problems.push(format!("second trip is not a fixed point, {first}"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Each job's result, in no order, with [`WORKERS`] jobs at a time.
fn in_parallel<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let take = || {
        std::iter::from_fn(|| jobs.get(next.fetch_add(1, Ordering::Relaxed)))
            .map(&work)
            .collect::<Vec<R>>()
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(take)).collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a check panicked"))
            .collect()
    })
}

#[test]
fn corpus_round_trips() {
    let Some(dirs) = corpus() else {
        eprintln!("no docling.rs corpus; skipping (WADDLE_CORPUS or ~/clones/docling.rs)");
        return;
    };
    let mut failures = Vec::new();
    let mut trips = Vec::new();
    for format in FORMATS {
        let paths = sources(&dirs, format);
        // A format that contributes nothing is a failure, not a quiet skip.
        // Upstream moved its sources once already and the suite went from 228
        // trips to 22 without saying so.
        if paths.is_empty() {
            failures.push(format!(
                "{format}: no sources, in the crate directory or the mirror"
            ));
            continue;
        }
        for path in paths {
            for target in TARGETS {
                trips.push((format, path.clone(), target));
            }
        }
    }
    failures.extend(
        in_parallel(&trips, |(format, path, target)| {
            check(*target, path).err().map(|problem| {
                format!(
                    "{format}/{} to {target}: {problem}",
                    path.file_name().unwrap().to_string_lossy()
                )
            })
        })
        .into_iter()
        .flatten(),
    );
    eprintln!(
        "{} corpus trips, {} with problems",
        trips.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// A source written to every target in a directory, as `<name>.<target>`.
struct Written {
    name: String,
    /// The slides reported as too full, counted from 1.
    too_full: Vec<(Target, usize)>,
}

impl Written {
    fn too_full(&self, target: Target) -> Vec<usize> {
        let full = self.too_full.iter().filter(|(t, _)| *t == target);
        full.map(|(_, slide)| *slide).collect()
    }
}

fn write_all(dir: &Path, format: &str, path: &Path) -> Option<Written> {
    let name = format!("{format}-{}", path.file_name()?.to_string_lossy());
    let source = SourceDocument::from_file(path).ok()?;
    let doc = DocumentConverter::new().convert(source).ok()?.document;
    let mut too_full = Vec::new();
    for target in TARGETS {
        let out = write(target, &doc).expect("the package is written");
        std::fs::write(dir.join(format!("{name}.{target}")), &out.bytes).expect("temp package");
        too_full.extend(out.warnings.iter().filter_map(|w| match w.reason {
            Reason::TooFull(slide) => Some((target, slide)),
            _ => None,
        }));
    }
    Some(Written { name, too_full })
}

/// Packages of one target converted by one LibreOffice instance into
/// `<dir>/<target>-<extension>`.
struct Conversion {
    target: Target,
    extension: &'static str,
    part: usize,
    names: Vec<String>,
}

fn convert(dir: &Path, job: &Conversion) {
    let Conversion {
        target,
        extension,
        part,
        names,
    } = job;
    let profile = dir.join(format!("profile-{target}-{extension}-{part}"));
    let result = Command::new("soffice")
        .arg("--headless")
        .arg(format!(
            "-env:UserInstallation=file://{}",
            profile.display()
        ))
        .args(["--convert-to", extension, "--outdir"])
        .arg(dir.join(format!("{target}-{extension}")))
        .args(names.iter().map(|n| dir.join(format!("{n}.{target}"))))
        .output()
        .expect("soffice runs");
    assert!(
        result.status.success(),
        "LibreOffice failed on {target}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn pdf_text(path: &Path, mode: &str) -> String {
    let out = Command::new("pdftotext")
        .arg(mode)
        .arg(path)
        .arg("-")
        .output()
        .expect("pdftotext runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn part(package: &Path, name: &str) -> Option<String> {
    let file = std::fs::File::open(package).expect("the package");
    let mut archive = zip::ZipArchive::new(file).expect("a ZIP package");
    let mut xml = String::new();
    let mut part = archive.by_name(name).ok()?;
    part.read_to_string(&mut xml).expect("UTF-8");
    Some(xml)
}

/// The text a package has for its pages: no comment, no description of a
/// picture and no speaker notes.
fn text_of(target: Target, package: &Path) -> String {
    let xml = match target {
        Target::Docx => part(package, "word/document.xml").expect("the document"),
        Target::Pptx => (1..)
            .map_while(|n| part(package, &format!("ppt/slides/slide{n}.xml")))
            .collect(),
        _ => part(package, "content.xml").expect("the content"),
    };
    let mut text = String::new();
    let mut unseen: Option<&str> = None;
    for piece in xml.split('<').skip(1) {
        let (tag, after) = piece.split_once('>').unwrap_or((piece, ""));
        let name = tag.split([' ', '/']).find(|n| !n.is_empty()).unwrap_or("");
        if let Some(outer) = unseen {
            if tag.starts_with('/') && name == outer {
                unseen = None;
                text.push_str(after);
            }
            continue;
        }
        let hidden = [
            "office:annotation",
            "svg:title",
            "svg:desc",
            "presentation:notes",
            "w:instrText",
        ];
        if hidden.contains(&name) && !tag.starts_with('/') && !tag.ends_with('/') {
            unseen = Some(name);
            continue;
        }
        let within_a_word = [
            "text:span",
            "text:a",
            "text:bookmark",
            "w:r",
            "w:t",
            "w:rPr",
        ];
        if name.starts_with("text:") && !within_a_word.contains(&name)
            || ["w:p", "w:br", "w:tab", "a:p", "a:br"].contains(&name)
        {
            text.push(' ');
        }
        text.push_str(after);
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Words that are on the page, with letters `pdftotext` returns in another
/// order than they are written in.
const REORDERED_IN_A_PDF: &[&str] = &["ماز\u{650}رونی", "کٲش\u{64f}ر", "မြနမာဘာသာ"];

/// The words of a package that its pages show less often than it has them. The
/// parts of a hyphenated one count alone, since a page can end between them.
fn unseen_words(target: Target, package: &Path, pdf: &Path) -> Vec<String> {
    let shown = words(&pdf_text(pdf, "-raw"));
    let text = spaced_words(&text_of(target, package).replace('-', " "));
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for word in text
        .split(' ')
        .filter(|w| w.chars().count() > 2 && !REORDERED_IN_A_PDF.contains(w))
    {
        *counts.entry(word).or_default() += 1;
    }
    let mut unseen: Vec<String> = counts
        .into_iter()
        .filter(|(word, count)| shown.matches(word).count() < *count)
        .map(|(word, _)| word.to_string())
        .collect();
    unseen.sort();
    unseen
}

/// The numbered lines of a PDF: the last part of the number, and the start of
/// the text, as much as every page is wide enough for.
fn numbered_lines(pdf: &Path) -> Vec<(String, String)> {
    pdf_text(pdf, "-layout")
        .lines()
        .filter_map(|line| {
            let (number, text) = line.trim().split_once(' ')?;
            let digits = number.strip_suffix('.')?;
            let last = digits.rsplit('.').next()?;
            let numeric = digits.chars().all(|c| c.is_ascii_digit() || c == '.');
            let start: String = words(text).chars().take(14).collect();
            (numeric && !start.is_empty()).then(|| (last.to_string(), start))
        })
        .collect()
}

/// An attribute of a tag in centimeters.
fn centimeters(tag: &str, name: &str) -> f64 {
    tag.split_once(&format!(" {name}=\""))
        .and_then(|(_, rest)| rest.split_once("cm\""))
        .and_then(|(value, _)| value.parse().ok())
        .unwrap_or_else(|| panic!("no {name} in centimeters: {tag}"))
}

/// What is wrong with the slides as LibreOffice laid them out: frames that
/// overlap, and an end off the slide that no warning names, or the reverse.
fn slide_problems(fodp: &str, height: f64, too_full: &[usize]) -> Vec<String> {
    let mut problems = Vec::new();
    for (i, page) in fodp.split("<draw:page ").skip(1).enumerate() {
        let slide = i + 1;
        let page = page.split("<presentation:notes").next().unwrap_or(page);
        let mut end = 0.0_f64;
        for shape in page.split("<draw:").skip(1) {
            let tag = shape.split('>').next().unwrap_or(shape);
            if !tag.starts_with("frame ") && !tag.starts_with("custom-shape ") {
                continue;
            }
            let top = centimeters(tag, "svg:y");
            if top < end.min(height) - 0.05 {
                problems.push(format!("slide {slide}: overlap at {top} cm"));
            }
            end = end.max(top + centimeters(tag, "svg:height"));
        }
        if (end > height) != too_full.contains(&slide) {
            problems.push(format!(
                "slide {slide}: ends at {end:.1} cm, reported as too full: {}",
                too_full.contains(&slide)
            ));
        }
    }
    problems
}

fn page_problems(dir: &Path, doc: &Written) -> Vec<String> {
    let name = &doc.name;
    let file = |target: Target, extension: &str| {
        dir.join(format!("{target}-{extension}"))
            .join(format!("{name}.{extension}"))
    };
    let mut problems: Vec<String> = TARGETS
        .iter()
        .filter(|&&target| !file(target, "pdf").is_file())
        .map(|target| format!("{name} to {target}: LibreOffice did not convert it"))
        .collect();
    if !problems.is_empty() {
        return problems;
    }
    for target in [Target::Odt, Target::Docx, Target::Odp, Target::Pptx] {
        // What runs off a slide is not shown, and is reported.
        if !doc.too_full(target).is_empty() {
            continue;
        }
        let package = dir.join(format!("{name}.{target}"));
        let unseen = unseen_words(target, &package, &file(target, "pdf"));
        if !unseen.is_empty() {
            problems.push(format!(
                "{name} to {target}: {} words not shown: {:?}",
                unseen.len(),
                &unseen[..unseen.len().min(5)]
            ));
        }
    }
    let odt = numbered_lines(&file(Target::Odt, "pdf"));
    let docx = numbered_lines(&file(Target::Docx, "pdf"));
    if odt != docx {
        let at = odt.iter().zip(&docx).take_while(|(a, b)| a == b).count();
        problems.push(format!(
            "{name}: list numbers differ, odt {:?}, docx {:?}",
            odt.get(at),
            docx.get(at)
        ));
    }
    for target in SLIDES {
        for line in numbered_lines(&file(target, "pdf")) {
            if odt.iter().any(|(_, text)| *text == line.1) && !odt.contains(&line) {
                problems.push(format!(
                    "{name} to {target}: number on a slide not in the odt {line:?}"
                ));
            }
        }
        let fodp = std::fs::read_to_string(dir.join(format!("{target}-fodp/{name}.fodp")))
            .expect("the flat ODP");
        let package = dir.join(format!("{name}.{target}"));
        let height = match target {
            Target::Pptx => {
                let presentation = part(&package, "ppt/presentation.xml").expect("the deck");
                let (_, size) = presentation.split_once("<p:sldSz ").expect("a size");
                let (_, height) = size.split_once("cy=\"").expect("a height");
                let height: f64 = height.split('"').next().unwrap().parse().expect("a number");
                height / EMU_PER_CM
            }
            _ => ODP_HEIGHT,
        };
        problems.extend(
            slide_problems(&fodp, height, &doc.too_full(target))
                .into_iter()
                .map(|problem| format!("{name} to {target}: {problem}")),
        );
    }
    problems
}

#[test]
fn corpus_pages_show_everything() {
    let Some(dirs) = corpus() else {
        eprintln!("no docling.rs corpus; skipping (WADDLE_CORPUS or ~/clones/docling.rs)");
        return;
    };
    for (program, argument) in [("soffice", "--version"), ("pdftotext", "-v")] {
        if Command::new(program).arg(argument).output().is_err() {
            eprintln!("{program} not installed; skipping the pages of the corpus");
            return;
        }
    }
    let dir = std::env::temp_dir().join(format!("waddle-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let paths: Vec<(&str, PathBuf)> = FORMATS
        .iter()
        .flat_map(|&format| sources(&dirs, format).into_iter().map(move |p| (format, p)))
        .collect();
    let docs: Vec<Written> = in_parallel(&paths, |(format, path)| write_all(&dir, format, path))
        .into_iter()
        .flatten()
        .collect();
    let mut jobs = Vec::new();
    for (target, extension) in TARGETS
        .map(|target| (target, "pdf"))
        .into_iter()
        .chain(SLIDES.map(|target| (target, "fodp")))
    {
        for part in 0..2 {
            let names = docs.iter().skip(part).step_by(2).map(|d| d.name.clone());
            jobs.push(Conversion {
                target,
                extension,
                part,
                names: names.collect(),
            });
        }
    }
    in_parallel(&jobs, |job| convert(&dir, job));
    let mut problems = in_parallel(&docs, |doc| page_problems(&dir, doc)).concat();
    problems.sort();
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "{} documents on pages, {} problems",
        docs.len(),
        problems.len()
    );
    assert!(!docs.is_empty(), "docling read none of the corpus");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
