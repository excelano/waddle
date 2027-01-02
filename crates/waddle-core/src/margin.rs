//! What stands beside the body: the page header and footer and the reviewer
//! comments.
//!
//! The node list has their text and not what they are: a header and a footer
//! are both a furniture paragraph, and a comment does not name the paragraph
//! it is about. docling's item tree has both, so this reads them there.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::collections::{BTreeMap, HashMap, HashSet};

use docling_core::tree::{ItemTree, TreeItem, TreeKind};
use docling_core::{ContentLayer, DoclingDocument, InlineRun, Node};

use crate::inline::Run;
use crate::report::{Reason, Warning};

/// A reviewer comment, taken apart from docling's one line,
/// `[author: Name (initials), time: date]: text`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comment {
    pub author: Option<String>,
    pub initials: Option<String>,
    /// ISO 8601, with `Z` for UTC.
    pub date: Option<String>,
    pub text: String,
    /// The letters of docling's line, by which its node is recognized.
    key: String,
}

/// The comments that start and end at one paragraph. A number counts the
/// comments in the order they start, from 0.
#[derive(Debug, Default)]
pub struct Marks {
    pub starts: Vec<(usize, Comment)>,
    pub ends: Vec<usize>,
}

/// A comment on the body, and how far the walk is through its paragraphs.
#[derive(Debug)]
struct Placed {
    comment: Comment,
    paragraphs_left: usize,
    number: Option<usize>,
}

/// The margins of one document, and what the walk has written of them.
#[derive(Debug, Default)]
pub struct Margin {
    pub header: Vec<Node>,
    pub footer: Vec<Node>,
    /// The comments of a paragraph, as keys of `placed`, by its letters and
    /// which of the paragraphs with those letters it is.
    comments: HashMap<(String, usize), Vec<usize>>,
    /// The comments on paragraphs, by their item in docling's tree.
    placed: BTreeMap<usize, Placed>,
    /// How many comments have started.
    started: usize,
    /// Every comment, in document order.
    all: Vec<Comment>,
    /// How many paragraphs with these letters have been written.
    seen: HashMap<String, usize>,
    written: HashSet<String>,
    left_out: Vec<(Vec<String>, Warning)>,
}

impl Margin {
    pub fn of(doc: &DoclingDocument) -> Margin {
        let beside: Vec<&Node> = doc
            .nodes()
            .iter()
            .filter(|node| {
                matches!(
                    node,
                    Node::Furniture { .. }
                        | Node::CommentSection { .. }
                        | Node::Group { layer: Some(_), .. }
                )
            })
            .flat_map(leaves)
            .collect();
        doc.item_tree()
            .map_or_else(Margin::default, |tree| Margin::from_tree(&tree, beside))
    }

    fn from_tree(tree: &ItemTree, mut beside: Vec<&Node>) -> Margin {
        let mut margin = Margin::default();
        let mut paragraphs = HashMap::new();
        let listed: HashSet<String> = beside.iter().map(|n| node_key(n)).collect();
        for &id in &tree.body {
            let item = &tree.items[id];
            if let TreeKind::Group { name, .. } = &item.kind
                && item.layer == Some(ContentLayer::Furniture)
            {
                let (part, kind) = match name.as_str() {
                    "page header" => (&mut margin.header, "page_header"),
                    "page footer" => (&mut margin.footer, "page_footer"),
                    _ => continue,
                };
                let keys = part_items(tree, item)
                    .into_iter()
                    .map(|item| node_key(&item_node(tree, item)));
                margin.left_out.extend(unlisted(keys, &listed, kind));
                // A document has one of each here: the first, which is the
                // first page's where the source has several.
                if part.is_empty() {
                    for item in part_items(tree, item) {
                        // The node has the Markdown, with the spacing between
                        // runs. docling's JSON has no node for a header.
                        let own = item_node(tree, item);
                        let key = node_key(&own);
                        let found = beside.iter().position(|n| node_key(n) == key);
                        part.push(found.map_or(own, |at| on_the_body(beside.remove(at))));
                        margin.written.insert(key);
                    }
                }
            } else {
                margin.body_item(tree, id, &mut paragraphs);
            }
        }
        let sections = tree.items.iter().filter(|item| {
            !item.deleted
                && matches!(&item.kind, TreeKind::Group { label, .. } if label == "comment_section")
        });
        margin.all = sections
            .flat_map(|section| &section.children)
            .filter_map(|&c| item_text(&tree.items[c]))
            .map(Comment::parse)
            .collect();
        margin
    }

    /// Count a body item's paragraphs as the writers will meet them, and
    /// note the comments on each.
    fn body_item(&mut self, tree: &ItemTree, id: usize, paragraphs: &mut HashMap<String, usize>) {
        let item = &tree.items[id];
        if item.deleted || item.layer.is_some() {
            return;
        }
        let mut paragraph = |text: &str| {
            let key = key(text);
            let nth = paragraphs.entry(key.clone()).or_default();
            *nth += 1;
            (key, *nth - 1)
        };
        match &item.kind {
            // The text of an item with formatting is in the runs under it.
            TreeKind::Text { text, .. }
                if text.is_empty()
                    && let Some((runs, rest)) = item.children.split_first()
                    && is_inline(&tree.items[*runs]) =>
            {
                let runs = &tree.items[*runs];
                let at = paragraph(&runs_text(tree, runs));
                let comments = with_runs_comments(tree, &item.comments, runs);
                self.comments_at(tree, at, &comments);
                for &child in rest {
                    self.body_item(tree, child, paragraphs);
                }
                return;
            }
            TreeKind::Text { text, .. } => {
                let at = paragraph(text);
                self.comments_at(tree, at, &item.comments);
            }
            TreeKind::Group { .. } if is_inline(item) => {
                let at = paragraph(&runs_text(tree, item));
                let comments = with_runs_comments(tree, &[], item);
                self.comments_at(tree, at, &comments);
                return;
            }
            TreeKind::Table {
                table, rich_cells, ..
            } => {
                for cell in table.derive_cells() {
                    let rich = |&(r, c, _): &(usize, usize, usize)| {
                        (r, c) == (cell.start_row, cell.start_col)
                    };
                    if !rich_cells.iter().any(rich) {
                        paragraph(&cell.text);
                    }
                }
            }
            _ => {}
        }
        for &child in &item.children {
            self.body_item(tree, child, paragraphs);
        }
    }

    fn comments_at(&mut self, tree: &ItemTree, at: (String, usize), comments: &[usize]) {
        // An item with no text is a thread: the comment, then its replies.
        let lines = comments.iter().flat_map(|id| {
            let item = &tree.items[*id];
            match item_text(item) {
                Some(_) => std::slice::from_ref(id),
                None => &item.children,
            }
        });
        let mut found = Vec::new();
        for &id in lines {
            let Some(text) = item_text(&tree.items[id]).filter(|_| !found.contains(&id)) else {
                continue;
            };
            let placed = self.placed.entry(id).or_insert_with(|| Placed {
                comment: Comment::parse(text),
                paragraphs_left: 0,
                number: None,
            });
            placed.paragraphs_left += 1;
            found.push(id);
        }
        if !found.is_empty() {
            self.comments.insert(at, found);
        }
    }

    /// The comments that start or end at the paragraph about to be written.
    pub fn comments_on(&mut self, runs: &[Run]) -> Marks {
        let mut marks = Marks::default();
        if self.comments.is_empty() {
            return marks;
        }
        let key = key(&runs.iter().map(|r| r.text.as_str()).collect::<String>());
        let nth = self.seen.entry(key.clone()).or_default();
        let found = self.comments.remove(&(key, *nth)).unwrap_or_default();
        *nth += 1;
        for id in found {
            let placed = self.placed.get_mut(&id).expect("placed with its paragraph");
            let number = *placed.number.get_or_insert_with(|| {
                let number = self.started;
                self.started += 1;
                self.written.insert(placed.comment.key.clone());
                marks.starts.push((number, placed.comment.clone()));
                number
            });
            placed.paragraphs_left -= 1;
            if placed.paragraphs_left == 0 {
                marks.ends.push(number);
            }
        }
        marks
    }

    /// The comments no written paragraph took, on a table or a picture or on
    /// nothing docling could name, and the end of any whose last paragraph
    /// was not written.
    pub fn comments_left(&mut self) -> Option<Marks> {
        let left: Vec<Comment> = std::mem::take(&mut self.all)
            .into_iter()
            .filter(|c| !self.written.contains(&c.key))
            .collect();
        self.written.extend(left.iter().map(|c| c.key.clone()));
        let open = self.placed.values().filter(|p| p.paragraphs_left > 0);
        let mut ends: Vec<usize> = open.filter_map(|p| p.number).collect();
        ends.extend(self.started..self.started + left.len());
        let starts = (self.started..).zip(left).collect();
        (!ends.is_empty()).then_some(Marks { starts, ends })
    }

    /// A node off the body, reported at the end unless it was written here.
    pub fn off_body(&mut self, node: &Node, warning: Warning) {
        let keys = leaves(node).into_iter().map(node_key).collect();
        self.left_out.push((keys, warning));
    }

    /// What a target with no place beside the body drops without meeting it in
    /// the node list.
    pub fn unlisted(doc: &DoclingDocument) -> impl Iterator<Item = Warning> {
        let margin = Margin {
            written: HashSet::new(),
            ..Margin::of(doc)
        };
        margin.into_warnings()
    }

    pub fn into_warnings(self) -> impl Iterator<Item = Warning> {
        let written = self.written;
        self.left_out
            .into_iter()
            .filter(move |(keys, _)| !keys.iter().all(|key| written.contains(key)))
            .map(|(_, warning)| warning)
    }
}

impl Comment {
    fn parse(line: &str) -> Comment {
        let whole = Comment {
            text: line.to_string(),
            key: key(line),
            ..Comment::default()
        };
        let Some((head, text)) = line.strip_prefix('[').and_then(|rest| {
            rest.split_once("]: ")
                .or_else(|| Some((rest.strip_suffix(']')?, "")))
        }) else {
            return whole;
        };
        let (author, date) = match head.strip_prefix("author: ") {
            Some(rest) => match rest.rsplit_once(", time: ") {
                Some((author, date)) => (author, date),
                None => (rest, ""),
            },
            None => match head.strip_prefix("time: ") {
                Some(date) => ("", date),
                None => return whole,
            },
        };
        let (author, initials) = author
            .strip_suffix(')')
            .and_then(|a| a.rsplit_once(" ("))
            .map_or((author, ""), |(name, initials)| (name, initials));
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let date = match date.strip_suffix("+00:00") {
            Some(utc) => format!("{}Z", utc.trim_end_matches(".000")),
            None => date.to_string(),
        };
        Comment {
            author: some(author),
            initials: some(initials),
            date: some(&date),
            text: text.to_string(),
            ..whole
        }
    }
}

/// The warning for what is in docling's item tree alone, by its keys.
fn unlisted(
    keys: impl Iterator<Item = String>,
    listed: &HashSet<String>,
    node: &'static str,
) -> Option<(Vec<String>, Warning)> {
    let keys: Vec<String> = keys.filter(|key| !listed.contains(key)).collect();
    let reason = Reason::Layer(ContentLayer::Furniture.value());
    (!keys.is_empty()).then_some((keys, Warning { node, reason }))
}

/// The paragraphs and tables under a header or footer.
fn part_items<'a>(tree: &'a ItemTree, part: &TreeItem) -> Vec<&'a TreeItem> {
    let mut items = Vec::new();
    for item in part.children.iter().map(|&c| &tree.items[c]) {
        match &item.kind {
            TreeKind::Table { .. } => items.push(item),
            TreeKind::Group { label, .. } if label == "inline" => items.push(item),
            TreeKind::Text { text, .. } if !text.trim().is_empty() => items.push(item),
            _ => items.extend(part_items(tree, item)),
        }
    }
    items
}

/// The node of a paragraph or a table, from the tree alone.
fn item_node(tree: &ItemTree, item: &TreeItem) -> Node {
    if let TreeKind::Table { table, .. } = &item.kind {
        return Node::Table((**table).clone());
    }
    let parts = if item.children.is_empty() {
        vec![item]
    } else {
        item.children.iter().map(|&c| &tree.items[c]).collect()
    };
    let mut runs: Vec<InlineRun> = Vec::new();
    for part in parts {
        if let TreeKind::Text {
            text,
            formatting,
            hyperlink,
            ..
        } = &part.kind
        {
            // docling puts a space between the texts of a paragraph.
            if !runs.is_empty() {
                runs.push(InlineRun {
                    text: " ".into(),
                    ..InlineRun::default()
                });
            }
            let format = formatting.unwrap_or_default();
            runs.push(InlineRun {
                text: text.clone(),
                bold: format.bold,
                italic: format.italic,
                underline: format.underline,
                strike: format.strikethrough,
                script: format.script,
                hyperlink: hyperlink.clone(),
                ..InlineRun::default()
            });
        }
    }
    Node::InlineGroup {
        unwrapped: false,
        runs,
        md_text: String::new(),
    }
}

fn is_inline(item: &TreeItem) -> bool {
    matches!(&item.kind, TreeKind::Group { label, .. } if label == "inline")
}

/// The text of an inline group, from the runs in it.
fn runs_text(tree: &ItemTree, group: &TreeItem) -> String {
    let runs = group.children.iter().map(|&run| &tree.items[run]);
    runs.filter_map(item_text).collect()
}

/// The comments on a paragraph, with those on its inline group and its runs.
fn with_runs_comments(tree: &ItemTree, own: &[usize], group: &TreeItem) -> Vec<usize> {
    let runs = group.children.iter().map(|&run| &tree.items[run]);
    let on_runs = runs.flat_map(|run| &run.comments);
    let mut comments = own.to_vec();
    for comment in group.comments.iter().chain(on_runs) {
        if !comments.contains(comment) {
            comments.push(*comment);
        }
    }
    comments
}

fn item_text(item: &TreeItem) -> Option<&str> {
    match &item.kind {
        TreeKind::Text { text, .. } => Some(text),
        _ => None,
    }
}

/// The paragraphs and tables a node off the body holds.
fn leaves(node: &Node) -> Vec<&Node> {
    match node {
        Node::Furniture { inner, .. } | Node::Located { inner, .. } | Node::Prov { inner, .. } => {
            leaves(inner)
        }
        Node::Group { children, .. } => children.iter().flat_map(leaves).collect(),
        _ => vec![node],
    }
}

/// A header's node as the writers take it: the reader marks the blocks of a
/// table's cells as furniture too, and the writers would leave them out.
fn on_the_body(node: &Node) -> Node {
    let mut node = node.clone();
    if let Node::Table(table) = &mut node {
        for block in table.cell_blocks.iter_mut().flatten().flatten().flatten() {
            if let Node::Furniture { inner, .. } = block {
                *block = on_the_body(inner);
            }
        }
    }
    node
}

/// A text's letters and digits, which the node list's Markdown and the tree's
/// plain text have in common.
fn key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn node_key(node: &Node) -> String {
    let text = |runs: Vec<Run>| runs.into_iter().map(|r| r.text).collect::<String>();
    match node {
        Node::Paragraph { text: markdown } => key(&text(crate::inline::from_markdown(markdown))),
        Node::InlineGroup { runs, .. } => key(&text(crate::inline::from_inline_runs(runs))),
        Node::LabeledText { text, .. } | Node::CommentSection { text, .. } => key(text),
        Node::Table(table) => key(&table.rows.concat().concat()),
        // Never a key of something written.
        _ => String::from("\0"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_line_comes_apart() {
        let c = Comment::parse(
            "[author: Ann B. (AB), time: 2026-01-15T12:00:00.000+00:00]: Why? [sic]: so",
        );
        assert_eq!(c.author.as_deref(), Some("Ann B."));
        assert_eq!(c.initials.as_deref(), Some("AB"));
        assert_eq!(c.date.as_deref(), Some("2026-01-15T12:00:00Z"));
        assert_eq!(c.text, "Why? [sic]: so");
        let c = Comment::parse("[time: 2026-01-15T12:00:00]: x");
        assert_eq!((c.author, c.text.as_str()), (None, "x"));
        for text in ["plain", "[1]: a reference", "[x]"] {
            let c = Comment::parse(text);
            assert_eq!((c.author, c.date, c.text.as_str()), (None, None, text));
        }
    }
}
