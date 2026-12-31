//! Where a slide's frames go and how large its text is.
//!
//! The model has no geometry, so frames are stacked under the title at the
//! full width of the slide. A slide too full for the normal text size gets a
//! smaller one, down to the last of `SIZES`, and smaller pictures. Text is
//! measured by estimate, since nothing here has a font to measure with.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

/// A 16:9 slide, in centimeters as every length here.
pub(super) const PAGE_WIDTH: f64 = 28.0;
pub(super) const PAGE_HEIGHT: f64 = 15.75;
pub(super) const LEFT: f64 = 1.4;
pub(super) const WIDTH: f64 = PAGE_WIDTH - 2.0 * LEFT;
const TOP: f64 = 0.8;
const BOTTOM: f64 = PAGE_HEIGHT - 0.8;
const GAP: f64 = 0.4;

/// The space inside a table cell at the sides, and at the top and bottom.
pub(super) const CELL_SIDE: f64 = 0.25;
pub(super) const CELL_EDGE: f64 = 0.13;
/// The space under a paragraph, in ems.
pub(super) const PARAGRAPH_GAP: f64 = 0.3;
/// A heading's size against the text's.
pub(super) const HEADING_SCALE: f64 = 1.2;
/// How much further in each level of a list is.
pub(super) const LIST_INDENT: f64 = 0.9;

/// The text sizes tried, in points.
const SIZES: [f64; 6] = [18.0, 16.0, 14.0, 12.0, 11.0, 10.0];
const TITLE_SIZES: [f64; 5] = [28.0, 24.0, 20.0, 17.0, 14.0];
const TITLE_LINES: usize = 2;
/// How high a picture stays while there is smaller text to try, and then at
/// the least.
const PICTURE_HEIGHTS: [f64; 2] = [4.0, 2.0];

const PICTURE_STEP: f64 = 0.1;

const CM_PER_POINT: f64 = 2.54 / 72.0;
const LINE_HEIGHT: f64 = 1.17;
/// The height of a line with East Asian text, whose fonts are taller.
const WIDE_LINE_HEIGHT: f64 = 1.48;
/// How much wider bold text is.
const BOLD: f64 = 1.08;

/// A paragraph as the layout sees it.
#[derive(Debug, Clone)]
pub(super) struct Line {
    pub text: String,
    /// How much of it is bold, from 0 to 1.
    pub bold: f64,
    /// Its size against the slide's text size.
    pub scale: f64,
    pub indent: f64,
}

impl Line {
    /// How many lines it takes in a width given in ems.
    fn wrapped(&self, room: f64) -> usize {
        wrapped(&self.text, room / self.widening())
    }

    /// How much wider it is than in regular text.
    fn widening(&self) -> f64 {
        1.0 + (BOLD - 1.0) * self.bold
    }

    fn height(&self, size: f64, width: f64) -> f64 {
        let em = size * CM_PER_POINT;
        let room = (width - self.indent) / (em * self.scale);
        let line = if self.text.chars().any(is_wide) {
            WIDE_LINE_HEIGHT
        } else {
            LINE_HEIGHT
        };
        (self.wrapped(room) as f64 * line + PARAGRAPH_GAP) * em * self.scale
    }
}

fn height_of(lines: &[Line], size: f64, width: f64) -> f64 {
    lines.iter().map(|line| line.height(size, width)).sum()
}

/// What a frame holds.
#[derive(Debug)]
pub(super) enum Content {
    Text(Vec<Line>),
    Table {
        columns: Vec<f64>,
        rows: Vec<Vec<Vec<Line>>>,
    },
    Picture {
        width: f64,
        height: f64,
    },
}

impl Content {
    /// A picture no larger than the slide has room for.
    pub(super) fn picture(width: f64, height: f64) -> Self {
        let scale = (WIDTH / width).min((BOTTOM - TOP) / height).min(1.0);
        Content::Picture {
            width: width * scale,
            height: height * scale,
        }
    }

    /// Its size with text of a size and pictures of a height at the most.
    fn size(&self, text: f64, highest: f64) -> (f64, f64) {
        match self {
            Content::Text(lines) => (WIDTH, height_of(lines, text, WIDTH)),
            Content::Table { columns, rows } => {
                let row_height = |row: &Vec<Vec<Line>>| {
                    let em = text * CM_PER_POINT;
                    // The space under a cell's last paragraph is not shown.
                    let empty = (LINE_HEIGHT + PARAGRAPH_GAP) * em;
                    let cells = row
                        .iter()
                        .zip(columns)
                        .map(|(lines, width)| height_of(lines, text, width - 2.0 * CELL_SIDE));
                    cells.fold(empty, f64::max) - PARAGRAPH_GAP * em + 2.0 * CELL_EDGE
                };
                (WIDTH, rows.iter().map(row_height).sum())
            }
            Content::Picture { width, height } => {
                let scale = (highest / height).min(1.0);
                (width * scale, height * scale)
            }
        }
    }
}

/// The widths of a table's columns: room for the longest word in each, and
/// the rest of the slide's width shared by how much more they have to say.
pub(super) fn columns(rows: &[Vec<Vec<Line>>]) -> Vec<f64> {
    const EM: f64 = 14.0 * CM_PER_POINT;
    const NARROWEST: f64 = 2.0;
    const WIDEST: f64 = 30.0;
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut words = vec![NARROWEST; count];
    let mut texts = vec![NARROWEST; count];
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            for line in cell {
                let bold = line.widening();
                let word = line.text.split_whitespace().map(ems).fold(0.0, f64::max);
                words[column] = words[column].max((word * bold).min(WIDEST));
                texts[column] = texts[column].max((ems(&line.text) * bold).min(WIDEST));
            }
        }
    }
    let least: Vec<f64> = words.iter().map(|w| w * EM + 2.0 * CELL_SIDE).collect();
    let total: f64 = least.iter().sum();
    if total > WIDTH {
        return least.iter().map(|width| WIDTH * width / total).collect();
    }
    let all: f64 = texts.iter().sum();
    let share = |text: &f64| (WIDTH - total) * text / all;
    least
        .iter()
        .zip(&texts)
        .map(|(l, t)| l + share(t))
        .collect()
}

/// A frame's place on the slide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug)]
pub(super) struct Layout {
    pub title_size: f64,
    pub text_size: f64,
    pub title: Place,
    pub frames: Vec<Place>,
    /// Whether the last frame ends below the slide.
    pub overflows: bool,
}

pub(super) fn layout(title: &[Line], frames: &[Content]) -> Layout {
    let title_lines = |size: f64| {
        let room = WIDTH / (size * CM_PER_POINT);
        title.iter().map(|line| line.wrapped(room)).sum::<usize>()
    };
    let title_size = TITLE_SIZES
        .into_iter()
        .find(|&size| title_lines(size) <= TITLE_LINES)
        .unwrap_or(TITLE_SIZES[TITLE_SIZES.len() - 1]);
    let title = Place {
        top: TOP,
        width: WIDTH,
        height: height_of(title, title_size, WIDTH),
    };
    let top = if title.height > 0.0 {
        title.top + title.height + GAP
    } else {
        TOP
    };

    let place = |text: f64, highest: f64| {
        let mut next = top;
        let places: Vec<Place> = frames
            .iter()
            .map(|content| {
                let (width, height) = content.size(text, highest);
                let top = next;
                next += height + GAP;
                Place { top, width, height }
            })
            .collect();
        (places, next - GAP)
    };
    let smallest = SIZES[SIZES.len() - 1];
    let least = PICTURE_HEIGHTS[PICTURE_HEIGHTS.len() - 1];
    let fitting = PICTURE_HEIGHTS.into_iter().find_map(|highest| {
        SIZES
            .into_iter()
            .map(|text| (text, highest))
            .find(|&(text, highest)| place(text, highest).1 <= BOTTOM)
    });
    let (text_size, mut highest) = fitting.unwrap_or((smallest, least));
    if fitting.is_some() {
        // The pictures take the room that is left.
        while highest < PAGE_HEIGHT && place(text_size, highest + PICTURE_STEP).1 <= BOTTOM {
            highest += PICTURE_STEP;
        }
    }
    let (frames, end) = place(text_size, highest);
    Layout {
        title_size,
        text_size,
        title,
        frames,
        overflows: end > PAGE_HEIGHT,
    }
}

/// The lines a text takes in a width given in ems.
fn wrapped(text: &str, room: f64) -> usize {
    text.split('\n').map(|line| wrapped_line(line, room)).sum()
}

fn wrapped_line(text: &str, room: f64) -> usize {
    const SPACE: f64 = 0.28;
    let room = room.max(1.0);
    let mut lines = 1;
    let mut used = 0.0;
    for word in text.split_whitespace() {
        let mut width = ems(word);
        let before = if used > 0.0 { SPACE } else { 0.0 };
        // Text without spaces, such as Chinese, breaks between characters.
        let breaks = word.chars().any(is_wide);
        if used + before + width <= room {
            used += before + width;
            continue;
        }
        if breaks {
            width += used + before;
        } else if used > 0.0 {
            lines += 1;
        }
        let full = (width / room).ceil().max(1.0) - 1.0;
        lines += full as usize;
        used = width - full * room;
    }
    lines
}

/// A text's width in ems of Liberation Sans, rounded up.
fn ems(text: &str) -> f64 {
    text.chars()
        .map(|c| match c {
            _ if is_wide(c) => 1.0,
            'i' | 'j' | 'l' | 't' | 'f' | 'I' | ' ' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => {
                0.3
            }
            'm' | 'M' | 'W' | '@' | '%' => 0.95,
            _ if c.is_uppercase() => 0.72,
            _ => 0.57,
        })
        .sum()
}

/// East Asian characters and emoji, which are as wide as they are high.
fn is_wide(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11FF}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}' | '\u{FF00}'..='\u{FF60}' | '\u{1F000}'..='\u{3FFFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(paragraphs: usize) -> Content {
        let line = Line {
            text: "Some words that go on for a while.".into(),
            bold: 0.0,
            scale: 1.0,
            indent: 0.0,
        };
        Content::Text(vec![line; paragraphs])
    }

    fn bottom(layout: &Layout) -> f64 {
        layout.frames.last().map_or(0.0, |f| f.top + f.height)
    }

    #[test]
    fn a_full_slide_gets_smaller_text() {
        let roomy = layout(&[], &[text(3)]);
        let full = layout(&[], &[text(20)]);
        assert_eq!(roomy.text_size, SIZES[0]);
        assert!(full.text_size < roomy.text_size);
        assert!(!full.overflows && bottom(&full) <= BOTTOM);
    }

    #[test]
    fn a_slide_too_full_at_the_smallest_size_overflows() {
        let layout = layout(&[], &[text(200)]);
        assert_eq!(layout.text_size, SIZES[SIZES.len() - 1]);
        assert!(layout.overflows && bottom(&layout) > PAGE_HEIGHT);
    }

    #[test]
    fn a_picture_shrinks_into_the_room_beside_the_text() {
        let picture = Content::picture(60.0, 60.0);
        let layout = layout(&[], &[text(3), picture, text(1)]);
        assert!(!layout.overflows && bottom(&layout) <= BOTTOM + 1e-9);
        for pair in layout.frames.windows(2) {
            assert!(pair[0].top + pair[0].height < pair[1].top);
        }
        let picture = layout.frames[1];
        assert!((picture.width - picture.height).abs() < 1e-9);
    }

    #[test]
    fn a_narrow_column_has_room_for_its_longest_word() {
        let cell = |text: &str| {
            vec![Line {
                text: text.into(),
                bold: 0.0,
                scale: 1.0,
                indent: 0.0,
            }]
        };
        let long = "many words ".repeat(30);
        let widths = columns(&[vec![cell("Overview"), cell(&long), cell(&long)]]);
        assert!((widths.iter().sum::<f64>() - WIDTH).abs() < 1e-9);
        let room = (widths[0] - 2.0 * CELL_SIDE) / (14.0 * CM_PER_POINT);
        assert_eq!(wrapped("Overview", room), 1);
    }

    #[test]
    fn a_long_word_and_text_without_spaces_wrap() {
        assert_eq!(wrapped("", 10.0), 1);
        assert_eq!(wrapped("one two", 10.0), 1);
        assert_eq!(wrapped("one\ntwo", 10.0), 2);
        assert_eq!(wrapped(&"a".repeat(35), 10.0), 2);
        assert_eq!(wrapped(&"\u{4e00}".repeat(25), 10.0), 3);
    }
}
