//! Lists in ODT: the flat, levelled item sequence rebuilt as nested
//! `text:list` elements, and the list styles that say which levels are
//! numbered.
//!
//! The reader decides numbered or bullet per level from the list style
//! named on the `text:list` element, looks the nested list's own
//! `style-name` up for the nested level, takes the start value from the
//! level's style, and restarts numbering at every `text:list` that does not
//! continue the previous one. So every list element here names a style, a
//! style is generated per distinct vector of levels, and a new element opens
//! wherever the model says a list begins or the kind changes.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use docling_core::Node;

use super::Writer;
use crate::list::{Count, Item, Level, Style, items, seen_levels, style};

/// ODF's deepest list level.
const LEVELS: usize = 10;

pub(crate) fn style_name(index: usize) -> String {
    format!("L{}", index + 1)
}

/// Where a level's label and text are.
pub(super) fn level_position(depth: usize) -> String {
    let indent = 0.5 * depth as f64;
    format!(
        "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"{indent:.2}in\" fo:text-indent=\"-0.25in\" fo:margin-left=\"{indent:.2}in\"/></style:list-level-properties>"
    )
}

/// The `text:list-style` for a style, with the properties of each level.
pub(crate) fn style_xml(style: &Style, name: &str, position: fn(usize) -> String) -> String {
    let mut out = format!("<text:list-style style:name=\"{name}\">\n");
    // How many numbered levels end at this one.
    let mut numbered = 0;
    for (i, level) in style.levels.iter().enumerate() {
        let depth = i + 1;
        numbered = if level.ordered { numbered + 1 } else { 0 };
        let properties = position(depth);
        if level.ordered {
            let start = if level.start > 1 {
                format!(" text:start-value=\"{}\"", level.start)
            } else {
                String::new()
            };
            // Writer shows the enclosing numbers too (`1.1.`), as far out as
            // there are no bullets; the reader reads only the prefix and
            // suffix, so the marker returns as `1.`.
            out.push_str(&format!(
                "<text:list-level-style-number text:level=\"{depth}\" style:num-suffix=\".\" style:num-format=\"1\" text:display-levels=\"{numbered}\"{start}>{properties}</text:list-level-style-number>\n"
            ));
        } else {
            let bullet = ["•", "◦", "▪"][i % 3];
            out.push_str(&format!(
                "<text:list-level-style-bullet text:level=\"{depth}\" text:bullet-char=\"{bullet}\">{properties}</text:list-level-style-bullet>\n"
            ));
        }
    }
    out.push_str("</text:list-style>\n");
    out
}

/// The levels of an application's list as `text:list` elements.
pub(crate) enum Step<'a> {
    OpenList(Style),
    /// An item with its text, left open for the lists nested in it.
    Item(&'a Item),
    CloseItem,
    CloseList,
}

/// An open `text:list` element.
struct Open {
    level: Level,
    count: Count,
}

/// The items nested. Every list has an item, open until the next one.
pub(crate) fn steps(items: &[Item]) -> Vec<Step<'_>> {
    let seen = seen_levels(items, LEVELS);
    let mut stack: Vec<Open> = Vec::new();
    let mut steps = Vec::new();
    for item in items {
        // A level deeper than one below the current one has no parent
        // item to nest under, and the reader would flatten it anyway.
        let depth = item.level.min(stack.len()).min(LEVELS - 1);
        let restart = stack.get(depth).is_some_and(|list| {
            item.first_in_list || list.level.ordered != item.ordered || list.count.broken_by(item)
        });
        let kept = if restart { depth } else { depth + 1 };
        while stack.len() > kept {
            stack.pop();
            steps.extend([Step::CloseItem, Step::CloseList]);
        }
        if stack.len() == depth + 1 {
            steps.push(Step::CloseItem);
        } else {
            let level = item.level_style();
            let chain: Vec<Level> = stack.iter().map(|list| list.level).chain([level]).collect();
            steps.push(Step::OpenList(style(&chain, &seen)));
            stack.push(Open {
                level,
                count: Count::default(),
            });
        }
        steps.push(Step::Item(item));
        stack[depth].count.add(item);
    }
    for _ in stack {
        steps.extend([Step::CloseItem, Step::CloseList]);
    }
    steps
}

impl Writer {
    /// A run of consecutive list items.
    pub(super) fn list(&mut self, nodes: &[&Node]) {
        let items = items(nodes.iter().copied(), &self.formulas, &mut self.warnings);
        for step in steps(&items) {
            match step {
                Step::OpenList(style) => {
                    let name = named(&mut self.lists, style);
                    self.body
                        .push_str(&format!("<text:list text:style-name=\"{name}\">\n"));
                }
                Step::Item(item) => {
                    self.body
                        .push_str("<text:list-item><text:p text:style-name=\"List_20_Paragraph\">");
                    for id in &item.anchors {
                        self.bookmark(id);
                    }
                    self.runs(&item.runs);
                    self.body.push_str("</text:p>\n");
                }
                Step::CloseItem => self.body.push_str("</text:list-item>\n"),
                Step::CloseList => self.body.push_str("</text:list>\n"),
            }
        }
    }
}

/// The name of a style, added to `styles` when it is new.
pub(crate) fn named(styles: &mut Vec<Style>, style: Style) -> String {
    let index = styles.iter().position(|s| *s == style).unwrap_or_else(|| {
        styles.push(style);
        styles.len() - 1
    });
    style_name(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(ordered: bool, number: u64, first: bool, level: u8, text: &str) -> Node {
        Node::ListItem {
            anchors: Vec::new(),
            ordered,
            number,
            first_in_list: first,
            text: text.into(),
            level,
            marker: None,
            split: None,
            location: None,
            dclx: None,
            href: None,
            layer: None,
        }
    }

    fn body_of(nodes: Vec<Node>) -> (String, Vec<Style>) {
        let mut writer = Writer::default();
        writer.nodes(&nodes);
        (writer.body, writer.lists)
    }

    #[test]
    fn nesting_is_rebuilt_from_levels() {
        let (body, styles) = body_of(vec![
            item(false, 0, true, 0, "a"),
            item(false, 0, false, 1, "a.1"),
            item(false, 0, false, 1, "a.2"),
            item(false, 0, false, 0, "b"),
        ]);
        let expected = "<text:list text:style-name=\"L1\">\n\
<text:list-item><text:p text:style-name=\"List_20_Paragraph\">a</text:p>\n\
<text:list text:style-name=\"L1\">\n\
<text:list-item><text:p text:style-name=\"List_20_Paragraph\">a.1</text:p>\n\
</text:list-item>\n\
<text:list-item><text:p text:style-name=\"List_20_Paragraph\">a.2</text:p>\n\
</text:list-item>\n\
</text:list>\n\
</text:list-item>\n\
<text:list-item><text:p text:style-name=\"List_20_Paragraph\">b</text:p>\n\
</text:list-item>\n\
</text:list>\n";
        assert_eq!(body, expected);
        assert_eq!(styles.len(), 1);
        assert!(styles[0].levels.iter().all(|l| !l.ordered));
    }

    #[test]
    fn a_new_list_or_a_kind_change_opens_a_new_element() {
        let (body, styles) = body_of(vec![
            item(true, 3, true, 0, "three"),
            item(true, 4, false, 0, "four"),
            item(false, 0, false, 0, "bullet"),
            item(true, 1, true, 0, "one again"),
        ]);
        assert_eq!(body.matches("<text:list ").count(), 3);
        assert_eq!(styles.len(), 3);
        assert_eq!(
            styles[0].levels[0],
            Level {
                ordered: true,
                start: 3
            }
        );
        assert!(style_xml(&styles[0], "L1", level_position).contains("text:start-value=\"3\""));
        assert!(!styles[1].levels[0].ordered);
        assert_eq!(
            styles[2].levels[0],
            Level {
                ordered: true,
                start: 1
            }
        );
    }

    #[test]
    fn a_level_jump_nests_one_deeper_only() {
        let (body, _) = body_of(vec![
            item(false, 0, true, 0, "a"),
            item(false, 0, false, 3, "deep"),
        ]);
        assert_eq!(body.matches("<text:list ").count(), 2);
    }

    #[test]
    fn a_mixed_nesting_shares_one_style_whose_levels_say_which_is_which() {
        let (body, styles) = body_of(vec![
            item(true, 1, true, 0, "one"),
            item(false, 0, false, 1, "bullet under one"),
        ]);
        assert_eq!(body.matches("text:style-name=\"L1\"").count(), 2);
        assert_eq!(styles.len(), 1);
        assert!(styles[0].levels[0].ordered && !styles[0].levels[1].ordered);
    }
}
