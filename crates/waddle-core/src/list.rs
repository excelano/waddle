//! What both targets share about lists: the levels a list style declares,
//! and the items as the writers need them.
//!
//! The model's list is a flat sequence of items with a level. Both readers
//! decide numbered or bullet per level from a style, take the start of
//! numbering from that style, and restart numbering at every list they see
//! begin. So a style is a vector of levels, one is generated per distinct
//! vector, and the writers open a new list where the model says one begins
//! or where the kind changes.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use docling_core::Node;

use crate::inline::{self, Formulas, Run, collapse_spaces, is_blank};
use crate::report::{Reason, Warning};

/// One level of a list style: numbered or bullet, and where numbering
/// starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub ordered: bool,
    pub start: u64,
}

/// A generated list style: one per distinct vector of levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub levels: Vec<Level>,
}

/// One item as the writers need it.
pub struct Item {
    pub ordered: bool,
    /// Its number, where docling gives one: every item with a letter or a
    /// roman numeral for a marker has the number 1.
    pub number: Option<u64>,
    marker: Option<String>,
    pub first_in_list: bool,
    pub level: usize,
    /// What links in the document lead to here.
    pub anchors: Vec<String>,
    pub runs: Vec<Run>,
}

impl Item {
    /// The level this item opens, when it opens one.
    pub fn level_style(&self) -> Level {
        Level {
            ordered: self.ordered,
            start: match self.number {
                Some(number) if self.ordered => number.max(1),
                _ => 1,
            },
        }
    }
}

/// How far a list has counted.
#[derive(Debug, Default)]
pub struct Count {
    last: Option<u64>,
    first_marker: Option<String>,
}

impl Count {
    /// Whether an item breaks the count, which is a new list where docling
    /// marks none: its number does not follow, or without numbers its marker
    /// is the one the list started with.
    pub fn broken_by(&self, item: &Item) -> bool {
        item.ordered
            && match (self.last, item.number) {
                (Some(last), Some(number)) => number != last + 1,
                (None, None) => item.marker.is_some() && item.marker == self.first_marker,
                _ => false,
            }
    }

    pub fn add(&mut self, item: &Item) {
        self.last = item.number.filter(|_| item.ordered);
        if self.first_marker.is_none() {
            self.first_marker = item.marker.clone();
        }
    }
}

/// The number in a marker of digits and punctuation, its last: 4 in `2.4.`.
fn number_in(marker: &str) -> Option<u64> {
    if marker
        .chars()
        .any(|c| c.is_alphanumeric() && !c.is_ascii_digit())
    {
        return None;
    }
    let digits = marker.split(|c: char| !c.is_ascii_digit());
    digits.rev().find(|d| !d.is_empty())?.parse().ok()
}

/// How many of the nodes from the first item on are its list: the items, and
/// between them what stands beside the body, such as a comment on an item.
pub fn extent(nodes: &[Node]) -> usize {
    let beside = |node: &Node| {
        matches!(
            node,
            Node::Furniture { .. }
                | Node::CommentSection { .. }
                | Node::Group { layer: Some(_), .. }
        )
    };
    let mut extent = 0;
    for (i, node) in nodes.iter().enumerate() {
        if matches!(node, Node::ListItem { .. }) {
            extent = i + 1;
        } else if !beside(node) {
            break;
        }
    }
    extent
}

/// The items of a run of list-item nodes, off-layer and blank ones left out
/// with a warning for the former.
pub fn items<'a>(
    nodes: impl IntoIterator<Item = &'a Node>,
    formulas: &Formulas,
    warnings: &mut Vec<Warning>,
) -> Vec<Item> {
    let item = |node| item(node, formulas, warnings);
    nodes.into_iter().filter_map(item).collect()
}

fn item(node: &Node, formulas: &Formulas, warnings: &mut Vec<Warning>) -> Option<Item> {
    let Node::ListItem {
        ordered: flat_ordered,
        number,
        first_in_list,
        text,
        level,
        dclx,
        href,
        layer,
        marker,
        split: _,
        location: _,
        anchors,
    } = node
    else {
        return None;
    };
    if let Some(layer) = layer {
        warnings.push(Warning {
            node: "list_item",
            reason: Reason::Layer(layer.value()),
        });
        return None;
    }
    // The DocLang-only form has the clean text and the runs where the flat
    // text carries a marker prefix or formatting Markdown cannot.
    let (ordered, mut runs) = match dclx {
        Some(d) if !d.runs.is_empty() => (d.ordered, inline::from_group(&d.text, &d.runs)),
        Some(d) => (d.ordered, formulas.markdown(&d.text)),
        None => (*flat_ordered, formulas.markdown(text)),
    };
    // The item's own target applies when its text carries no link of its
    // own; the HTML reader sets both, and the text's markup wins.
    if let Some(href) = href
        && runs.iter().all(|r| r.href.is_none())
    {
        for run in &mut runs {
            run.href = Some(href.clone());
        }
    }
    let runs = collapse_spaces(runs);
    if is_blank(&runs) {
        return None;
    }
    // Where docling did not count, the item has its marker, on the
    // DocLang-only form when the flat text has it too.
    let marker = match dclx {
        Some(d) if d.ordered && !flat_ordered => d.marker.clone(),
        _ => marker.clone().filter(|_| ordered),
    };
    let number = match &marker {
        Some(marker) => number_in(marker),
        None => Some(*number),
    };
    Some(Item {
        ordered,
        number,
        marker,
        first_in_list: *first_in_list,
        level: *level as usize,
        anchors: anchors.clone(),
        runs,
    })
}

/// The kind each depth was first seen with in a run of items, so the
/// outermost style, which is the one an application renders every level
/// from, matches the common case.
pub fn seen_levels(items: &[Item], depth: usize) -> Vec<Option<Level>> {
    let mut seen: Vec<Option<Level>> = vec![None; depth];
    for item in items {
        let slot = &mut seen[item.level.min(depth - 1)];
        if slot.is_none() {
            *slot = Some(item.level_style());
        }
    }
    seen
}

/// A style whose first levels are `chain` and whose deeper levels are
/// what was seen at that depth, else the last known kind starting at 1.
pub fn style(chain: &[Level], seen: &[Option<Level>]) -> Style {
    let mut levels = chain.to_vec();
    for slot in seen.iter().skip(levels.len()) {
        let last = *levels.last().expect("at least one level");
        levels.push(slot.unwrap_or(Level { start: 1, ..last }));
    }
    Style { levels }
}
