//! Lists in DOCX: numbering definitions, and the numbering reference each
//! item's paragraph carries.
//!
//! The reader decides numbered or bullet from the level's `numFmt` in
//! `numbering.xml`, which is the only signal it uses; nesting is the
//! paragraph's `ilvl` above the first item's; numbering counts per `numId`,
//! so a new `w:num` is a restart. Word and LibreOffice count per definition,
//! and restart only at a `w:startOverride`. A definition is generated per
//! distinct vector of levels and a `w:num` per list the model says begins,
//! except that a nested list uses the enclosing one's where the levels agree.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use docling_core::Node;

use super::Writer;
use crate::list::{Count, Item, Level, Style, items, seen_levels, style};

/// OOXML's deepest list level.
const LEVELS: usize = 9;

/// The `numbering.xml` part.
pub(super) fn numbering_xml(styles: &[Style], nums: &[Num]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n",
    );
    for (i, style) in styles.iter().enumerate() {
        out.push_str(&format!(
            "<w:abstractNum w:abstractNumId=\"{i}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\n"
        ));
        for (ilvl, level) in style.levels.iter().enumerate() {
            let left = 720 * (ilvl + 1);
            let (format, text) = if level.ordered {
                ("decimal".to_string(), format!("%{}.", ilvl + 1))
            } else {
                ("bullet".to_string(), ["•", "◦", "▪"][ilvl % 3].to_string())
            };
            out.push_str(&format!(
                "<w:lvl w:ilvl=\"{ilvl}\"><w:start w:val=\"{}\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"360\"/></w:pPr></w:lvl>\n",
                level.start
            ));
        }
        out.push_str("</w:abstractNum>\n");
    }
    for (i, num) in nums.iter().enumerate() {
        out.push_str(&format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{}\"/>",
            i + 1,
            num.style
        ));
        for (ilvl, level) in styles[num.style].levels.iter().enumerate() {
            if level.ordered && ilvl >= num.ilvl {
                out.push_str(&format!(
                    "<w:lvlOverride w:ilvl=\"{ilvl}\"><w:startOverride w:val=\"{}\"/></w:lvlOverride>",
                    level.start
                ));
            }
        }
        out.push_str("</w:num>\n");
    }
    out.push_str("</w:numbering>\n");
    out
}

/// A `w:num`: the definition it counts by, and the depth of its first item.
/// It restarts from that depth down and leaves the count of the list it is
/// nested in alone.
#[derive(Debug, Clone, Copy)]
pub(super) struct Num {
    style: usize,
    ilvl: usize,
}

/// The list open at one depth.
struct Open {
    num_id: usize,
    level: Level,
    count: Count,
}

impl Writer {
    /// A run of consecutive list items.
    pub(super) fn list(&mut self, nodes: &[&Node]) {
        let items = items(nodes.iter().copied(), &self.formulas, &mut self.warnings);
        let mut open: [Option<Open>; LEVELS] = Default::default();
        for (i, item) in items.iter().enumerate() {
            let ilvl = item.level.min(LEVELS - 1);
            let level = item.level_style();
            for deeper in &mut open[ilvl + 1..] {
                *deeper = None;
            }
            // The DOCX reader does not mark every first item, and a break in
            // the count is the other sign.
            let before = open[ilvl].take();
            let around = match before {
                Some(_) => None,
                None => self.num_around(&open[..ilvl], ilvl, level),
            };
            let continued = before.filter(|list| {
                !item.first_in_list
                    && list.level.ordered == item.ordered
                    && !list.count.broken_by(item)
            });
            let list = continued.unwrap_or_else(|| Open {
                num_id: around
                    .unwrap_or_else(|| self.new_num(&open[..ilvl], &items[i..], ilvl, level)),
                level,
                count: Count::default(),
            });
            self.body.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{}\"/></w:numPr></w:pPr>",
                list.num_id
            ));
            for id in &item.anchors {
                self.bookmark(id);
            }
            self.runs(&item.runs);
            self.body.push_str("</w:p>\n");
            open[ilvl].insert(list).count.add(item);
        }
    }

    /// The `w:num` of the enclosing list, when its definition has `level` at
    /// `ilvl`.
    fn num_around(&self, around: &[Option<Open>], ilvl: usize, level: Level) -> Option<usize> {
        let num_id = around.iter().rev().flatten().next()?.num_id;
        let num = self.nums[num_id - 1];
        (self.numbering[num.style].levels[ilvl] == level).then_some(num_id)
    }

    /// A `w:num` for the list that starts at the first of `items`.
    fn new_num(
        &mut self,
        around: &[Option<Open>],
        items: &[Item],
        ilvl: usize,
        level: Level,
    ) -> usize {
        let above = around.iter().map(|list| {
            list.as_ref()
                .map_or(Level { start: 1, ..level }, |list| list.level)
        });
        let chain: Vec<Level> = above.chain([level]).collect();
        let next = items[1..]
            .iter()
            .position(|item| item.level < ilvl || item.level == ilvl && item.first_in_list);
        let own = &items[..next.map_or(items.len(), |n| n + 1)];
        let style = style(&chain, &seen_levels(own, LEVELS));
        let index = match self.numbering.iter().position(|s| *s == style) {
            Some(index) => index,
            None => {
                self.numbering.push(style);
                self.numbering.len() - 1
            }
        };
        self.nums.push(Num { style: index, ilvl });
        self.nums.len()
    }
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

    #[test]
    fn levels_are_ilvl_and_a_new_list_is_a_new_num() {
        let mut writer = Writer::default();
        writer.nodes(&[
            item(true, 3, true, 0, "three"),
            item(false, 0, false, 1, "under"),
            item(true, 4, false, 0, "four"),
            item(true, 1, true, 0, "restart"),
        ]);
        assert_eq!(writer.body.matches("<w:numId w:val=\"1\"/>").count(), 3);
        assert_eq!(writer.body.matches("<w:numId w:val=\"2\"/>").count(), 1);
        assert!(writer.body.contains("<w:ilvl w:val=\"1\"/>"));
        assert_eq!(
            writer.numbering.len(),
            2,
            "start 3 and start 1 are different definitions"
        );
        let xml = numbering_xml(&writer.numbering, &writer.nums);
        assert!(xml.contains("<w:start w:val=\"3\"/><w:numFmt w:val=\"decimal\"/>"));
        assert!(xml.contains("<w:numFmt w:val=\"bullet\"/>"));
        assert!(xml.contains("<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/>"));
    }
}
