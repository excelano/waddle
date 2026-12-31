//! How wide text is, by estimate, since nothing here has a font to measure
//! with, and how wide that makes the columns of a table.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use docling_core::{Node, Table};

use crate::inline::{Formulas, Run, from_group, from_script_runs};
use crate::media;

/// How much wider bold text is.
pub const BOLD: f64 = 1.08;

/// The size of the text in a document, 12 points, in inches.
pub const TEXT_EM_IN: f64 = 12.0 / 72.0;

/// The narrowest a word and a text are taken for, and the widest, in ems.
const NARROWEST_WORD: f64 = 1.0;
const NARROWEST_TEXT: f64 = 2.0;
const WIDEST: f64 = 30.0;

/// The least a picture is shrunk to for the text beside it, in ems.
const PICTURE_WORD: f64 = 8.0;
/// A heading's size against the text's, and the indent of a list's level and
/// the sides of a cell in ems.
const HEADING_SCALE: f64 = 1.5;
const LIST_INDENT: f64 = 3.0;
const CELL_SIDES: f64 = 1.0;

/// The kind of font a text is in: a slide's is sans-serif, a document's serif.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Font {
    Sans,
    Serif,
}

/// The room a text wants, in ems: for its longest word, and on one line.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Need {
    pub word: f64,
    pub text: f64,
}

impl Need {
    pub fn of(text: &str, font: Font) -> Need {
        let widest = |width: f64, text: &str| width.max(ems(text, font));
        let words = text.split_whitespace();
        let parts = words.flat_map(|word| word.split_inclusive('-'));
        let word = parts.fold(0.0, widest);
        let text = text.lines().fold(0.0, widest);
        Need { word, text }
    }

    fn of_runs(runs: &[Run]) -> Need {
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        let bold = runs.iter().any(|run| run.bold);
        Need::of(&text, Font::Serif).scaled(if bold { BOLD } else { 1.0 })
    }

    fn of_nodes(nodes: &[Node], formulas: &Formulas) -> Need {
        nodes
            .iter()
            .map(|node| Need::of_node(node, formulas))
            .fold(Need::default(), Need::or)
    }

    /// A node that is not written needs nothing.
    fn of_node(node: &Node, formulas: &Formulas) -> Need {
        let markdown = |text: &str| Need::of_runs(&formulas.markdown(text));
        match node {
            Node::Paragraph { text }
            | Node::ListText { text, .. }
            | Node::CheckboxItem { text, .. }
            | Node::Caption { text, .. } => markdown(text),
            Node::Heading { text, .. } => markdown(text).scaled(HEADING_SCALE),
            Node::ListItem { text, level, .. } => {
                markdown(text).wider(LIST_INDENT * f64::from(*level + 1))
            }
            Node::InlineGroup { runs, md_text, .. } => Need::of_runs(&from_group(md_text, runs)),
            Node::ScriptText { runs, .. } => Need::of_runs(&from_script_runs(runs)),
            Node::Code { text, .. } | Node::TextDump(text) => Need::of(text, Font::Serif),
            Node::Formula { latex, .. } => Need::of(latex, Font::Serif),
            Node::LabeledText { .. } => Need::of_node(&node.labeled_as_paragraph(), formulas),
            Node::Table(table) => Need::of_table(table, formulas),
            Node::Chart { table, .. } if !table.rows.is_empty() => Need::of_table(table, formulas),
            Node::Picture { image, .. } => {
                let (width, _) = media::fit(image.as_ref(), media::TEXT_WIDTH_IN);
                let text = width / TEXT_EM_IN;
                let word = text.min(PICTURE_WORD);
                Need { word, text }
            }
            Node::FieldRegion { items } => {
                let texts = |text: &Option<String>| markdown(text.as_deref().unwrap_or(""));
                let keys = items.iter().map(|item| texts(&item.key));
                let values = items.iter().map(|item| texts(&item.value));
                let keys = keys.fold(Need::default(), Need::or);
                keys.beside(values.fold(Need::default(), Need::or))
            }
            Node::Group {
                layer: None,
                children,
                ..
            }
            | Node::TrackItem { children, .. } => Need::of_nodes(children, formulas),
            Node::Located { inner, .. }
            | Node::Prov { inner, .. }
            | Node::Commented { inner, .. }
            | Node::Track { inner, .. }
            | Node::DoclangOnly(inner) => Need::of_node(inner, formulas),
            _ => Need::default(),
        }
    }

    fn of_table(table: &Table, formulas: &Formulas) -> Need {
        column_needs(table, formulas)
            .into_iter()
            .fold(Need::default(), Need::beside)
    }

    pub fn scaled(self, scale: f64) -> Need {
        Need {
            word: self.word * scale,
            text: self.text * scale,
        }
    }

    fn wider(self, by: f64) -> Need {
        Need {
            word: self.word + by,
            text: self.text + by,
        }
    }

    /// The need of two texts one under the other.
    pub fn or(self, other: Need) -> Need {
        Need {
            word: self.word.max(other.word),
            text: self.text.max(other.text),
        }
    }

    /// The need with one more column.
    fn beside(self, column: Need) -> Need {
        let column = column.wider(CELL_SIDES);
        Need {
            word: self.word + column.word,
            text: self.text + column.text,
        }
    }
}

/// What each column of a table needs. A cell over several columns needs its
/// share of each.
pub fn column_needs(table: &Table, formulas: &Formulas) -> Vec<Need> {
    let count = table.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut needs = vec![Need::default(); count];
    for cell in table.derive_cells() {
        let blocks = table
            .cell_blocks
            .as_ref()
            .and_then(|rows| rows.get(cell.start_row)?.get(cell.start_col))
            .filter(|blocks| !blocks.is_empty());
        let need = match blocks {
            Some(blocks) => Need::of_nodes(blocks, formulas),
            None => Need::of_runs(&formulas.markdown(&cell.text)),
        };
        let bold = if cell.column_header { BOLD } else { 1.0 };
        let need = need.scaled(bold / cell.col_span as f64);
        for column in needs.iter_mut().skip(cell.start_col).take(cell.col_span) {
            *column = column.or(need);
        }
    }
    needs
}

/// The widths of a table's columns: room for the longest word in each, and
/// the rest of the table's width shared by how much more they have to say. In a
/// table too narrow for that the widest columns get less.
/// `em` is the size of the text and `sides` the space beside it in a cell.
pub fn column_widths(needs: &[Need], width: f64, em: f64, sides: f64) -> Vec<f64> {
    let least: Vec<f64> = needs
        .iter()
        .map(|need| need.word.clamp(NARROWEST_WORD, WIDEST) * em + sides)
        .collect();
    let total: f64 = least.iter().sum();
    if total > width {
        let widest = widest_in(&least, width);
        return least.iter().map(|column| column.min(widest)).collect();
    }
    let texts = || {
        needs
            .iter()
            .map(|need| need.text.clamp(NARROWEST_TEXT, WIDEST))
    };
    let all: f64 = texts().sum();
    least
        .iter()
        .zip(texts())
        .map(|(column, text)| column + (width - total) * text / all)
        .collect()
}

/// How wide the widest columns can be for all of them to fit in `width`.
fn widest_in(columns: &[f64], width: f64) -> f64 {
    let mut columns = columns.to_vec();
    columns.sort_by(f64::total_cmp);
    let mut left = width;
    for (i, column) in columns.iter().enumerate() {
        let share = left / (columns.len() - i) as f64;
        if *column > share {
            return share;
        }
        left -= column;
    }
    width
}

/// A text's width in ems of Liberation Sans or Serif, rounded up.
pub fn ems(text: &str, font: Font) -> f64 {
    let letter = match font {
        Font::Sans => 0.57,
        Font::Serif => 0.5,
    };
    text.chars()
        .map(|c| match c {
            _ if is_wide(c) => 1.0,
            'i' | 'j' | 'l' | 't' | 'f' | 'I' | ' ' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => {
                0.3
            }
            'm' | 'M' | 'W' | '@' | '%' => 0.95,
            _ if c.is_uppercase() => 0.72,
            _ => letter,
        })
        .sum()
}

/// East Asian characters and emoji, which are as wide as they are high.
pub fn is_wide(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11FF}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}' | '\u{FF00}'..='\u{FF60}' | '\u{1F000}'..='\u{3FFFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fill_the_width_and_have_room_for_their_words() {
        let needs = [
            Need::of("Overview", Font::Serif),
            Need::of(&"many words ".repeat(30), Font::Serif),
            Need::of("", Font::Serif),
        ];
        let widths = column_widths(&needs, 6.5, TEXT_EM_IN, 0.15);
        assert!((widths.iter().sum::<f64>() - 6.5).abs() < 1e-9);
        assert!(widths[0] >= ems("Overview", Font::Serif) * TEXT_EM_IN + 0.15);
        assert!(widths[1] > widths[0] && widths[0] > widths[2]);
    }

    #[test]
    fn a_table_too_wide_shares_the_width_by_its_words() {
        let needs = [
            Need::of(&"a".repeat(80), Font::Serif),
            Need::of(&"b".repeat(80), Font::Serif),
        ];
        assert_eq!(column_widths(&needs, 6.5, TEXT_EM_IN, 0.15), [3.25, 3.25]);
    }

    #[test]
    fn a_table_too_wide_takes_the_width_from_its_widest_columns() {
        let long = "a".repeat(80);
        let needs = ["ID", "Attached", &long].map(|text| Need::of(text, Font::Serif));
        let widths = column_widths(&needs, 3.0, TEXT_EM_IN, 0.15);
        assert!((widths.iter().sum::<f64>() - 3.0).abs() < 1e-9);
        assert!(widths[1] >= needs[1].word * TEXT_EM_IN + 0.15);
        assert!(widths[0] >= needs[0].word * TEXT_EM_IN + 0.15);
    }

    #[test]
    fn a_word_can_break_after_a_hyphen() {
        let word = |text| Need::of(text, Font::Serif).word;
        assert_eq!(word("Sub-category"), word("category"));
    }

    #[test]
    fn a_nested_table_needs_all_its_columns() {
        let inner = Table {
            rows: vec![vec!["Alpha".into(), "Beta".into()]],
            ..Table::default()
        };
        let outer = Table {
            rows: vec![vec!["Alpha".into(), String::new()]],
            cell_blocks: Some(vec![vec![Vec::new(), vec![Node::Table(inner)]]]),
            ..Table::default()
        };
        let needs = column_needs(&outer, &Formulas::default());
        assert!(needs[1].word > needs[0].word + Need::of("Beta", Font::Serif).word);
    }
}
