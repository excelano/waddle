//! A document as slides, for ODP and PPTX: which slide each node is on, and
//! the frames a slide has.
//!
//! **The slide rule**, which `DESIGN.md` §5 states: in a deck that docling
//! read, each slide is a slide again. Everywhere
//! else a level 1 heading starts a slide and becomes its title, a `PageBreak`
//! starts a slide with no title, and a document with neither is one slide.
//!
//! `layout` decides where the frames go.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

pub mod layout;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::mem;

use docling_core::tree::{ItemTree, TreeKind};
use docling_core::{ContentLayer, DoclingDocument, Node, PictureImage, Table};

use crate::inline::{self, Formulas, Run};
use crate::list::{Item, items};
use crate::margin::Margin;
use crate::media::{self, PLACEHOLDER_SIZE_IN};
use crate::node::{content_end, kind, track_lead};
use crate::report::{Reason, Warning};
use layout::{Content, Layout, Line};

/// A slide's width and height in English Metric Units, of which there are
/// 914,400 to the inch.
pub type Size = (f64, f64);

/// The smallest and the largest side a presentation can have.
const SIDES: std::ops::RangeInclusive<f64> = 914_400.0..=51_206_400.0;
/// The heights against the width that leave room for a title and text.
const SHAPES: std::ops::RangeInclusive<f64> = 0.25..=4.0;

#[derive(Default)]
pub struct Deck {
    pub slides: Vec<Slide>,
    /// The size of the slides docling read, where it read a deck.
    pub size: Option<Size>,
    pub warnings: Vec<Warning>,
}

#[derive(Default)]
pub struct Slide {
    pub title: Option<Vec<Run>>,
    /// What is under the title, from the top.
    pub frames: Vec<Frame>,
}

/// Text accumulates into one frame. A table or a picture has a frame of its
/// own, because the readers read those from the frame.
pub enum Frame {
    Text(Vec<Block>),
    Table(Grid),
    Picture {
        image: Option<PictureImage>,
        /// The author's description of it.
        alt: Option<String>,
    },
}

pub enum Block {
    Heading { level: u8, runs: Vec<Run> },
    Paragraph(Vec<Run>),
    List(Vec<Item>),
}

pub struct Grid {
    pub header_rows: usize,
    pub rows: Vec<Vec<Cell>>,
}

pub struct Cell {
    pub blocks: Vec<Block>,
    /// How many rows and columns it covers from this one on.
    pub rows: usize,
    pub columns: usize,
    /// Whether a cell above it, and one before it, covers it.
    pub under: bool,
    pub after: bool,
}

impl Deck {
    pub fn of(doc: &DoclingDocument) -> Self {
        let mut walk = Walk {
            formulas: Formulas::of(doc),
            ..Walk::default()
        };
        match hidden_slides(doc) {
            Some(hidden) => walk.deck(doc, &hidden),
            None => walk.document(&doc.nodes().iter().collect::<Vec<_>>()),
        }
        let mut deck = walk.deck;
        deck.warnings.extend(Margin::unlisted(doc));
        deck
    }
}

#[derive(Default)]
struct Walk {
    deck: Deck,
    /// The slide's frames so far.
    frames: Vec<Frame>,
    /// The text since the last frame.
    text: Vec<Block>,
    formulas: Formulas,
}

/// The nodes of one slide: the heading that is its title, and the others.
#[derive(Default)]
struct Nodes<'a> {
    title: Option<&'a str>,
    body: Vec<&'a Node>,
}

impl Walk {
    /// A deck, each node on the slide docling read it from. The page breaks
    /// are docling's own, one after each slide but the first.
    fn deck(&mut self, doc: &DoclingDocument, hidden: &HashSet<usize>) {
        let (before, slides) = by_slide(doc);
        self.document(&before);
        for (number, (size, nodes)) in slides {
            let mut flat = Vec::new();
            self.flatten(nodes, &mut flat);
            if hidden.contains(&number) {
                continue;
            }
            self.deck.size = self.deck.size.or(size.filter(is_slide_size));
            let mut slide = Nodes::default();
            for node in flat.iter().map(Cow::as_ref) {
                match node {
                    Node::PageBreak => {}
                    Node::Heading { level: 1, text } if slide.title.is_none() => {
                        slide.title = Some(text)
                    }
                    node => slide.body.push(node),
                }
            }
            self.slide(&slide);
        }
    }

    fn document(&mut self, nodes: &[&Node]) {
        let mut flat = Vec::new();
        self.flatten(nodes.iter().copied(), &mut flat);
        flat.truncate(content_end(&flat));
        for slide in split(&flat) {
            self.slide(&slide);
        }
    }

    /// The transparent nodes resolved away, so the slide rule sees the
    /// document's own order. A dropped layer is reported here rather than
    /// reaching the split and becoming a slide boundary.
    fn flatten<'a>(
        &mut self,
        nodes: impl IntoIterator<Item = &'a Node>,
        out: &mut Vec<Cow<'a, Node>>,
    ) {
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
                | Node::DoclangOnly(inner) => self.flatten(std::iter::once(&**inner), out),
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
        self.deck.warnings.push(Warning {
            node: kind(node),
            reason,
        });
    }

    fn slide(&mut self, nodes: &Nodes<'_>) {
        for nodes in lists_together(&nodes.body) {
            if takes_own_frame(nodes[0]) {
                self.close_text();
                self.block_frame(nodes[0]);
            } else {
                self.text_nodes(nodes);
            }
        }
        self.close_text();
        self.deck.slides.push(Slide {
            title: nodes.title.map(|title| self.formulas.markdown(title)),
            frames: mem::take(&mut self.frames),
        });
    }

    /// What was written since the last frame, in a frame of its own.
    fn close_text(&mut self) {
        let text = mem::take(&mut self.text);
        if !text.is_empty() {
            self.frames.push(Frame::Text(text));
        }
    }

    /// A table, a chart, a key-value region or a picture in its own frame.
    fn block_frame(&mut self, node: &Node) {
        match node {
            Node::Table(table) => {
                self.caption(table.caption.as_deref(), None);
                self.table(table);
                self.footnotes(&table.footnotes);
            }
            Node::Chart { table, caption, .. } if !table.rows.is_empty() => {
                self.caption(caption.as_deref(), None);
                self.table(table);
            }
            Node::Chart { caption, .. } => {
                self.caption(caption.as_deref(), None);
                self.picture(None, None);
            }
            Node::Picture {
                caption,
                caption_href,
                image,
                description,
                ..
            } => {
                self.caption(caption.as_deref(), caption_href.as_deref());
                let alt = media::alt_text(description.as_ref()).map(str::to_string);
                self.picture(image.clone(), alt);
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
                self.table(&Table {
                    rows,
                    ..Table::default()
                });
            }
            _ => {}
        }
    }

    /// A caption in a frame of its own, before the one it belongs to, which
    /// is where docling's Markdown puts it.
    fn caption(&mut self, caption: Option<&str>, href: Option<&str>) {
        if let Some(caption) = caption {
            self.paragraph(inline::caption_runs(caption, href));
            self.close_text();
        }
    }

    /// A table's footnotes in a frame of their own, after its frame, which is
    /// where docling's Markdown puts them.
    fn footnotes(&mut self, footnotes: &[String]) {
        for note in footnotes {
            self.paragraph(self.formulas.markdown(note));
        }
        self.close_text();
    }

    fn picture(&mut self, image: Option<PictureImage>, alt: Option<String>) {
        if image.is_none() {
            self.deck.warnings.push(Warning {
                node: "picture",
                reason: Reason::Placeholder,
            });
        }
        self.frames.push(Frame::Picture { image, alt });
    }

    fn table(&mut self, table: &Table) {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        for (r, texts) in table.rows.iter().enumerate() {
            let text = |c: usize| texts.get(c).map_or("", String::as_str);
            let cells = (0..columns).map(|c| Cell {
                blocks: self.cell_blocks(table, (r, c), text(c)),
                rows: 1,
                columns: 1,
                under: false,
                after: false,
            });
            rows.push(cells.collect());
        }
        for anchor in table.derive_cells() {
            let (top, left) = (anchor.start_row, anchor.start_col);
            for (r, row) in rows.iter_mut().enumerate().skip(top).take(anchor.row_span) {
                for (c, cell) in row.iter_mut().enumerate().skip(left).take(anchor.col_span) {
                    cell.under = r > top;
                    cell.after = c > left;
                }
            }
            if let Some(cell) = rows.get_mut(top).and_then(|row| row.get_mut(left)) {
                cell.rows = anchor.row_span.max(1);
                cell.columns = anchor.col_span.max(1);
            }
        }
        self.frames.push(Frame::Table(Grid {
            header_rows: crate::sheet::header_rows(table),
            rows,
        }));
    }

    /// What a cell holds. A rich one keeps its blocks: flattening them to the
    /// cell's text would hand the reader Markdown to parse again, and the
    /// second trip would not land where the first one did.
    fn cell_blocks(&mut self, table: &Table, (r, c): (usize, usize), text: &str) -> Vec<Block> {
        let around = mem::take(&mut self.text);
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
            // The PPTX reader has a cell's paragraphs as the lines of its text.
            None => text.lines().for_each(|line| self.markdown(line)),
        }
        mem::replace(&mut self.text, around)
    }

    /// A block nested inside a table cell, which cannot have a frame of its
    /// own there. The ODP reader takes a frame's tables and images from its
    /// *descendants*, so a real nested table would be hoisted out and counted
    /// twice; its text goes in as paragraphs instead and the nested node
    /// itself does not come back. §6.
    fn flattened(&mut self, node: &Node) {
        match node {
            Node::Table(table) | Node::Chart { table, .. } => {
                self.markdown(table.caption.as_deref().unwrap_or_default());
                for row in &table.rows {
                    self.markdown(&row.join(" "));
                }
                for note in &table.footnotes {
                    self.markdown(note);
                }
            }
            Node::Picture { caption, .. } => {
                self.markdown(caption.as_deref().unwrap_or_default());
                self.warn(node, Reason::Unsupported);
            }
            Node::FieldRegion { items } => {
                for item in items {
                    let key = item.key.as_deref().unwrap_or_default();
                    let value = item.value.as_deref().unwrap_or_default();
                    self.markdown(&format!("{key} {value}"));
                }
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
        let items = items(nodes, &self.formulas, &mut self.deck.warnings);
        if !items.is_empty() {
            self.text.push(Block::List(items));
        }
    }

    /// The nodes that are text on a slide. The others never reach here: they
    /// have a frame of their own, or are resolved or reported before.
    fn text_node(&mut self, node: &Node) {
        match node {
            Node::Heading { level, text } => {
                let runs = self.formulas.markdown(text);
                if !inline::is_blank(&runs) {
                    let level = *level;
                    self.text.push(Block::Heading { level, runs });
                }
            }
            Node::Paragraph { text } | Node::ListText { text, .. } => self.markdown(text),
            Node::InlineGroup { runs, md_text, .. } => {
                self.paragraph(inline::from_group(md_text, runs))
            }
            Node::ScriptText { runs, .. } => self.paragraph(inline::from_script_runs(runs)),
            Node::CheckboxItem { checked, text } => {
                let mark = if *checked { "[x] " } else { "[ ] " };
                let mut runs = vec![inline::plain(mark)];
                runs.extend(self.formulas.markdown(text));
                self.paragraph(runs);
            }
            Node::Code { text, pretty, .. } => {
                let code = pretty.as_deref().unwrap_or(text);
                for line in code.lines() {
                    self.paragraph(vec![inline::plain(line)]);
                }
            }
            Node::Formula { latex, orig, .. } => {
                let source = if latex.is_empty() { orig } else { latex };
                self.paragraph(vec![inline::plain(source)]);
            }
            Node::LabeledText { .. } => self.text_node(&node.labeled_as_paragraph()),
            Node::Caption { text, href } => {
                self.paragraph(inline::caption_runs(text, href.as_deref()));
            }
            Node::TextDump(text) => {
                for block in text.split("\n\n") {
                    self.markdown(block);
                }
            }
            _ => {}
        }
    }

    fn markdown(&mut self, text: &str) {
        self.paragraph(self.formulas.markdown(text));
    }

    fn paragraph(&mut self, runs: Vec<Run>) {
        if !inline::is_blank(&runs) {
            self.text.push(Block::Paragraph(runs));
        }
    }
}

/// The slides of a deck by number, each with its size and its nodes, after
/// the nodes before the first slide. A `PageInfo` starts a slide, but docling
/// puts it at the first node with a place on the slide, and a paragraph of
/// several formats has none: the item tree says which slide that one is on.
#[allow(clippy::type_complexity)]
fn by_slide(doc: &DoclingDocument) -> (Vec<&Node>, BTreeMap<usize, (Option<Size>, Vec<&Node>)>) {
    let is_inline = |node: &&Node| matches!(node, Node::InlineGroup { .. });
    let mut inline = doc
        .item_tree()
        .map(|t| inline_slides(&t))
        .unwrap_or_default();
    if inline.len() != doc.nodes().iter().filter(is_inline).count() {
        inline.clear();
    }
    let mut inline = inline.into_iter();
    let mut before = Vec::new();
    let mut slides: BTreeMap<usize, (Option<Size>, Vec<&Node>)> = BTreeMap::new();
    let mut current = None;
    for node in doc.nodes() {
        if let Node::PageInfo {
            page_no,
            width,
            height,
        } = node
        {
            current = Some(*page_no);
            let size = (f64::from(*width), f64::from(*height));
            slides.entry(*page_no).or_default().0 = Some(size);
            continue;
        }
        if is_inline(&node) {
            current = inline.next().or(current);
        }
        match current {
            Some(number) => slides.entry(number).or_default().1.push(node),
            None => before.push(node),
        }
    }
    (before, slides)
}

/// The slide of each paragraph of several formats, in the document's order.
fn inline_slides(tree: &ItemTree) -> Vec<usize> {
    let mut slides = Vec::new();
    for (number, id) in chapters(tree) {
        let children = tree.items[id].children.iter().map(|&c| &tree.items[c]);
        let inline = children.filter(|item| {
            item.layer.is_none()
                && matches!(&item.kind, TreeKind::Group { label, .. } if label == "inline")
        });
        slides.extend(inline.map(|_| number));
    }
    slides
}

/// The slides of a deck in the item tree: the number of each, and its group.
fn chapters(tree: &ItemTree) -> Vec<(usize, usize)> {
    let chapter = |&id: &usize| match &tree.items[id].kind {
        TreeKind::Group { label, name } if label == "chapter" => {
            let index: usize = name.strip_prefix("slide-")?.parse().ok()?;
            Some((index + 1, id))
        }
        _ => None,
    };
    tree.body.iter().filter_map(chapter).collect()
}

/// Whether docling read the document from a presentation.
pub fn is_deck(doc: &DoclingDocument) -> bool {
    hidden_slides(doc).is_some()
}

/// The slides PowerPoint does not show, by number, in a deck that docling
/// read; `None` for any other document.
fn hidden_slides(doc: &DoclingDocument) -> Option<HashSet<usize>> {
    let nodes = doc.nodes();
    if !nodes.iter().any(|n| matches!(n, Node::PageInfo { .. })) {
        return None;
    }
    let tree = doc.item_tree()?;
    let slides = chapters(&tree);
    let hidden = slides
        .iter()
        .filter(|(_, id)| tree.items[*id].layer.is_some());
    (!slides.is_empty()).then(|| hidden.map(|(number, _)| *number).collect())
}

fn is_slide_size((width, height): &Size) -> bool {
    SIDES.contains(width) && SIDES.contains(height) && SHAPES.contains(&(height / width))
}

/// The slide rule for a document that is not a deck. Content before the first
/// heading or page break is on a slide of its own, and a heading right after
/// a page break is the title of the slide the break starts.
fn split<'a>(nodes: &'a [Cow<'a, Node>]) -> Vec<Nodes<'a>> {
    let mut slides: Vec<Nodes<'a>> = Vec::new();
    for node in nodes {
        match node.as_ref() {
            Node::Heading { level: 1, text } => {
                let started = slides
                    .last()
                    .is_some_and(|slide| slide.title.is_none() && slide.body.is_empty());
                if !started {
                    slides.push(Nodes::default());
                }
                slides.last_mut().expect("a slide is open").title = Some(text);
            }
            Node::PageBreak => slides.push(Nodes::default()),
            node => {
                if slides.is_empty() {
                    slides.push(Nodes::default());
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

/// Whether a node takes a frame of its own rather than going in with the text
/// around it.
fn takes_own_frame(node: &Node) -> bool {
    matches!(
        node,
        Node::Table(_) | Node::Picture { .. } | Node::Chart { .. } | Node::FieldRegion { .. }
    )
}

impl Slide {
    /// Where the slide's title and frames go on a page of a height, for a
    /// writer whose slides are `unit` times as large as the layout's.
    pub fn layout(&self, page_height: f64, unit: f64) -> (Layout, Vec<Content>) {
        let content = |frame: &Frame| match frame {
            Frame::Text(blocks) => Content::Text(lines(blocks, false)),
            Frame::Table(grid) => {
                let rows: Vec<Vec<Vec<Line>>> = grid
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(r, row)| {
                        let header = r < grid.header_rows;
                        row.iter().map(|cell| lines(&cell.blocks, header)).collect()
                    })
                    .collect();
                Content::Table {
                    columns: layout::columns(&rows),
                    rows,
                }
            }
            Frame::Picture { image, .. } => {
                let (width, height) = image.as_ref().map_or(PLACEHOLDER_SIZE_IN, media::size);
                let scale = CM_PER_INCH / unit;
                Content::picture(width * scale, height * scale, page_height)
            }
        };
        let contents: Vec<Content> = self.frames.iter().map(content).collect();
        let title = self.title.as_deref().unwrap_or_default();
        let title = if inline::is_blank(title) {
            Vec::new()
        } else {
            vec![line(title, true, 1.0, 0.0)]
        };
        (layout::layout(&title, &contents, page_height), contents)
    }
}

const CM_PER_INCH: f64 = 2.54;

fn line(runs: &[Run], bold: bool, scale: f64, indent: f64) -> Line {
    Line {
        text: runs.iter().map(|run| run.text.as_str()).collect(),
        bold: if bold { 1.0 } else { bold_share(runs) },
        scale,
        indent,
    }
}

/// The lines a frame's text has, as the layout sees them.
pub fn lines(blocks: &[Block], bold: bool) -> Vec<Line> {
    let of = |block: &Block| match block {
        Block::Heading { runs, .. } => vec![line(runs, true, layout::HEADING_SCALE, 0.0)],
        Block::Paragraph(runs) => vec![line(runs, bold, 1.0, 0.0)],
        Block::List(items) => items.iter().map(item_line).collect(),
    };
    blocks.iter().flat_map(of).collect()
}

pub fn item_line(item: &Item) -> Line {
    let indent = layout::LIST_INDENT * (item.level + 1) as f64;
    line(&item.runs, false, 1.0, indent)
}

/// How much of a text is bold, from 0 to 1.
fn bold_share(runs: &[Run]) -> f64 {
    let letters = |run: &Run| run.text.chars().count();
    let bold: usize = runs.iter().filter(|run| run.bold).map(letters).sum();
    let all: usize = runs.iter().map(letters).sum();
    bold as f64 / all.max(1) as f64
}
