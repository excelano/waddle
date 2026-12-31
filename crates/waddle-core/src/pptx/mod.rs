//! The Office Open XML Presentation writer: a `DoclingDocument` as slides.
//!
//! The reader this answers to is `backend/pptx.rs` in docling.rs. It takes a
//! slide's shapes from the top down, a placeholder of type `title` as the
//! slide's title and every other paragraph as text or, where its own
//! properties name a bullet or a number, as a list item.
//!
//! `slides` decides what is on each slide and where, and this writes it.
//! `parts` has the parts that are the same in every package.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

mod parts;

use docling_core::{DoclingDocument, PictureImage};

use crate::inline::{Position, Run, is_blank, merge_adjacent, outside_links};
use crate::list::{Count, Item, Level};
use crate::media::{self, PLACEHOLDER_PNG, PLACEHOLDER_SIZE_IN};
use crate::package::{self, Part};
use crate::report::{Output, Reason, Warning};
use crate::slides::layout::{self, CELL_EDGE, CELL_SIDE, Content, Line, PAGE_WIDTH, Place};
use crate::slides::{Block, Cell, Deck, Frame, Grid, Size, Slide, item_line, lines};
use crate::xml;
use crate::{Error, Language};

/// PowerPoint's own 16:9 slide, in English Metric Units.
const WIDESCREEN: Size = (12_192_000.0, 6_858_000.0);
const EMU_PER_CM: f64 = 360_000.0;
/// The depths a paragraph can have.
const LEVELS: usize = 9;
/// The highest number a list can start at.
const MAX_START: u64 = 32_767;

/// Write `doc` as a PPTX package.
pub fn write(doc: &DoclingDocument) -> Result<Output, Error> {
    write_in(doc, None)
}

/// The same, with the language the document is in where the caller knows it.
pub fn write_in(doc: &DoclingDocument, language: Option<&Language>) -> Result<Output, Error> {
    let deck = Deck::of(doc);
    let size = deck.size.unwrap_or(WIDESCREEN);
    let mut writer = Writer {
        unit: size.0 / (PAGE_WIDTH * EMU_PER_CM),
        page_height: PAGE_WIDTH * size.1 / size.0,
        language: language.map(Language::to_string),
        media: Vec::new(),
        warnings: deck.warnings,
    };
    let slides: Vec<SlidePart> = deck
        .slides
        .iter()
        .enumerate()
        .map(|(index, slide)| writer.slide(index + 1, slide))
        .collect();

    let mut texts = parts::fixed();
    texts.push((
        "[Content_Types].xml".into(),
        parts::content_types(slides.len(), &writer.media),
    ));
    texts.push((
        "ppt/presentation.xml".into(),
        parts::presentation(slides.len(), size),
    ));
    texts.push((
        "ppt/_rels/presentation.xml.rels".into(),
        parts::presentation_rels(slides.len()),
    ));
    for (index, slide) in slides.into_iter().enumerate() {
        let n = index + 1;
        texts.push((format!("ppt/slides/slide{n}.xml"), slide.xml));
        texts.push((
            format!("ppt/slides/_rels/slide{n}.xml.rels"),
            parts::slide_rels(&slide.rels),
        ));
    }
    // The content types are the first part in the packages PowerPoint writes.
    texts.sort_by_key(|(name, _)| name != "[Content_Types].xml");
    let mut parts: Vec<Part> = texts
        .iter()
        .map(|(name, text)| Part {
            name,
            bytes: text.as_bytes(),
            stored: false,
        })
        .collect();
    parts.extend(writer.media.iter().map(|media| Part {
        name: &media.part,
        bytes: &media.bytes,
        stored: false,
    }));
    Ok(Output {
        bytes: package::zip(&parts)?,
        warnings: writer.warnings,
    })
}

/// One image part of the package.
struct Media {
    /// The package path, `ppt/media/image1.png`.
    part: String,
    extension: &'static str,
    media_type: String,
    bytes: Vec<u8>,
}

/// A relationship of a slide beyond the one to its layout.
#[derive(PartialEq)]
enum Rel {
    Hyperlink(String),
    /// The package path of an image.
    Image(String),
}

struct SlidePart {
    xml: String,
    rels: Vec<Rel>,
}

struct Writer {
    /// How many times as large a slide is as the layout's.
    unit: f64,
    /// The slide's height in the layout's centimeters.
    page_height: f64,
    language: Option<String>,
    media: Vec<Media>,
    warnings: Vec<Warning>,
}

/// What is written of one slide.
#[derive(Default)]
struct Shapes {
    xml: String,
    rels: Vec<Rel>,
    /// How many shapes there are, for their ids.
    count: usize,
    /// The language its text is declared to be in.
    language: Option<String>,
}

/// How the text of a frame looks.
#[derive(Clone, Copy)]
struct Style {
    /// In points.
    size: f64,
    bold: bool,
    unit: f64,
}

impl Writer {
    fn emu(&self, cm: f64) -> i64 {
        (cm * self.unit * EMU_PER_CM).round() as i64
    }

    fn slide(&mut self, number: usize, slide: &Slide) -> SlidePart {
        let (layout, contents) = slide.layout(self.page_height, self.unit);
        let mut shapes = Shapes {
            language: self.language.clone(),
            ..Shapes::default()
        };
        if let Some(title) = slide.title.as_ref().filter(|t| !is_blank(t)) {
            let style = self.style(layout.title_size, true);
            let text = shapes.paragraph(title, "", style);
            self.text_box(&mut shapes, true, layout.title, &text);
        }
        let style = self.style(layout.text_size, false);
        for ((frame, content), place) in slide.frames.iter().zip(&contents).zip(&layout.frames) {
            match (frame, content) {
                (Frame::Text(blocks), _) => self.text(&mut shapes, blocks, *place, style),
                (Frame::Table(grid), Content::Table { columns, rows }) => {
                    let heights: Vec<f64> = rows
                        .iter()
                        .map(|row| layout::row_height(row, columns, layout.text_size))
                        .collect();
                    self.table(&mut shapes, grid, (columns, &heights), *place, style);
                }
                (Frame::Table(_), _) => {}
                (Frame::Picture { image, alt }, _) => {
                    self.picture(&mut shapes, image.as_ref(), alt.as_deref(), *place);
                }
            }
        }
        if layout.overflows {
            self.warnings.push(Warning {
                node: "slide",
                reason: Reason::TooFull(number),
            });
        }
        SlidePart {
            xml: parts::slide(&shapes.xml),
            rels: shapes.rels,
        }
    }

    fn style(&self, size: f64, bold: bool) -> Style {
        Style {
            size: size * self.unit,
            bold,
            unit: self.unit,
        }
    }

    fn transform(&self, tag: &str, place: Place) -> String {
        format!(
            "<{tag}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>",
            self.emu(layout::LEFT),
            self.emu(place.top),
            self.emu(place.width),
            self.emu(place.height)
        )
    }

    /// A frame's text. PowerPoint counts on through the numbered paragraphs
    /// of one text box, so a list that starts again starts a box of its own.
    fn text(&self, shapes: &mut Shapes, blocks: &[Block], place: Place, style: Style) {
        let boxes = shapes.boxes(blocks, style);
        let mut top = place.top;
        for (text, lines) in &boxes {
            let height = layout::height_of(lines, style.size / self.unit, place.width);
            let place = Place {
                top,
                height,
                ..place
            };
            self.text_box(shapes, false, place, text);
            top += height;
        }
    }

    fn text_box(&self, shapes: &mut Shapes, title: bool, place: Place, text: &str) {
        let id = shapes.id();
        let (name, kind, placeholder) = if title {
            (
                "Title",
                "<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>",
                "<p:nvPr><p:ph type=\"title\"/></p:nvPr>",
            )
        } else {
            ("Text", "<p:cNvSpPr txBox=\"1\"/>", "<p:nvPr/>")
        };
        shapes.xml.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/>{kind}{placeholder}</p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:spAutoFit/></a:bodyPr><a:lstStyle/>{text}</p:txBody></p:sp>\n",
            self.transform("a:xfrm", place)
        ));
    }

    fn table(
        &self,
        shapes: &mut Shapes,
        grid: &Grid,
        (columns, heights): (&[f64], &[f64]),
        place: Place,
        style: Style,
    ) {
        let id = shapes.id();
        let header = if grid.header_rows > 0 {
            " firstRow=\"1\""
        } else {
            ""
        };
        let mut table = format!("<a:tbl><a:tblPr{header}/><a:tblGrid>");
        for &width in columns {
            table.push_str(&format!("<a:gridCol w=\"{}\"/>", self.emu(width)));
        }
        table.push_str("</a:tblGrid>\n");
        for (r, (row, &height)) in grid.rows.iter().zip(heights).enumerate() {
            table.push_str(&format!("<a:tr h=\"{}\">", self.emu(height)));
            let header = r < grid.header_rows;
            for cell in row {
                table.push_str(&self.cell(shapes, cell, header, style));
            }
            table.push_str("</a:tr>\n");
        }
        table.push_str("</a:tbl>");
        shapes.xml.push_str(&format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">{table}</a:graphicData></a:graphic></p:graphicFrame>\n",
            self.transform("p:xfrm", place)
        ));
    }

    fn cell(&self, shapes: &mut Shapes, cell: &Cell, header: bool, style: Style) -> String {
        let mut attributes = String::new();
        for (name, value) in [("rowSpan", cell.rows), ("gridSpan", cell.columns)] {
            if value > 1 {
                attributes.push_str(&format!(" {name}=\"{value}\""));
            }
        }
        for (name, covered) in [("hMerge", cell.after), ("vMerge", cell.under)] {
            if covered {
                attributes.push_str(&format!(" {name}=\"1\""));
            }
        }
        let style = Style {
            bold: header,
            ..style
        };
        let boxes = if cell.under || cell.after {
            Vec::new()
        } else {
            shapes.boxes(&cell.blocks, style)
        };
        let mut text: String = boxes.into_iter().map(|(text, _)| text).collect();
        if text.is_empty() {
            text = format!("<a:p><a:endParaRPr sz=\"{}\"/></a:p>", style.points(1.0));
        }
        let line: String = ["lnL", "lnR", "lnT", "lnB"]
            .iter()
            .map(|side| {
                format!(
                    "<a:{side} w=\"6350\"><a:solidFill><a:srgbClr val=\"999999\"/></a:solidFill></a:{side}>"
                )
            })
            .collect();
        let fill = if header {
            "<a:solidFill><a:srgbClr val=\"E6E6E6\"/></a:solidFill>"
        } else {
            "<a:noFill/>"
        };
        format!(
            "<a:tc{attributes}><a:txBody><a:bodyPr/><a:lstStyle/>{text}</a:txBody><a:tcPr marL=\"{side}\" marR=\"{side}\" marT=\"{edge}\" marB=\"{edge}\">{line}{fill}</a:tcPr></a:tc>",
            side = self.emu(CELL_SIDE),
            edge = self.emu(CELL_EDGE)
        )
    }

    fn picture(
        &mut self,
        shapes: &mut Shapes,
        image: Option<&PictureImage>,
        alt: Option<&str>,
        place: Place,
    ) {
        let (media_type, bytes, size) = image
            .map_or(("image/png", PLACEHOLDER_PNG, PLACEHOLDER_SIZE_IN), |i| {
                (i.mimetype.as_str(), i.data.as_slice(), media::size(i))
            });
        // PowerPoint shows an SVG only beside a picture for the versions that
        // cannot, and docling reads that picture.
        let blip = if media_type == "image/svg+xml" {
            let png = media::fallback_png(media_type, bytes, size);
            let png = self.image(
                shapes,
                "image/png",
                png.as_deref().unwrap_or(PLACEHOLDER_PNG),
            );
            let svg = self.image(shapes, media_type, bytes);
            format!(
                "<a:blip r:embed=\"{png}\"><a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{svg}\"/></a:ext></a:extLst></a:blip>"
            )
        } else {
            let image = self.image(shapes, media_type, bytes);
            format!("<a:blip r:embed=\"{image}\"/>")
        };
        let id = shapes.id();
        let descr = alt.map_or(String::new(), |a| format!(" descr=\"{}\"", xml::attr(a)));
        shapes.xml.push_str(&format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\n",
            self.transform("a:xfrm", place)
        ));
    }

    /// An image part, and its relationship's id.
    fn image(&mut self, shapes: &mut Shapes, media_type: &str, bytes: &[u8]) -> String {
        let extension = media::extension(media_type);
        let part = format!("ppt/media/image{}.{extension}", self.media.len() + 1);
        self.media.push(Media {
            part: part.clone(),
            extension,
            media_type: media_type.to_string(),
            bytes: bytes.to_vec(),
        });
        shapes.rel(Rel::Image(part))
    }
}

/// The list open at one depth of a text box.
struct Open {
    level: Level,
    count: Count,
}

impl Shapes {
    /// The next shape's id. The slide's own group has the first.
    fn id(&mut self) -> usize {
        self.count += 1;
        self.count + 1
    }

    /// The id of a relationship, one for each distinct one.
    fn rel(&mut self, rel: Rel) -> String {
        let index = self.rels.iter().position(|r| *r == rel).unwrap_or_else(|| {
            self.rels.push(rel);
            self.rels.len() - 1
        });
        parts::rel_id(index)
    }

    /// The paragraphs of a text, and their lines, in as many text boxes as
    /// its numbered lists need.
    fn boxes(&mut self, blocks: &[Block], style: Style) -> Vec<(String, Vec<Line>)> {
        let mut boxes: Vec<(String, Vec<Line>)> = Vec::new();
        for block in blocks {
            match block {
                Block::List(items) => {
                    let mut open: [Option<Open>; LEVELS] = Default::default();
                    let mut first: Option<usize> = None;
                    for item in items {
                        let depth = item.level.min(LEVELS - 1);
                        for deeper in &mut open[depth + 1..] {
                            *deeper = None;
                        }
                        let starts = match &open[depth] {
                            // The reader has an item shallower than the first
                            // of its text box in the list of that one.
                            None => first.is_some_and(|first| depth < first),
                            Some(list) => {
                                item.first_in_list
                                    || item.ordered != list.level.ordered
                                    || list.count.broken_by(item)
                            }
                        };
                        if starts || first.is_none() {
                            first = Some(depth);
                        }
                        if starts {
                            open = Default::default();
                        }
                        if starts || boxes.is_empty() {
                            boxes.push(Default::default());
                        }
                        let list = open[depth].get_or_insert_with(|| Open {
                            level: item.level_style(),
                            count: Count::default(),
                        });
                        list.count.add(item);
                        let text = self.item(item, depth, list.level.start, style);
                        let last = boxes.last_mut().expect("a box is open");
                        last.0.push_str(&text);
                        last.1.push(item_line(item));
                    }
                }
                block => {
                    let text = match block {
                        Block::Heading { runs, .. } => self.paragraph(
                            runs,
                            "",
                            Style {
                                size: style.size * layout::HEADING_SCALE,
                                bold: true,
                                ..style
                            },
                        ),
                        Block::Paragraph(runs) => self.paragraph(runs, "", style),
                        Block::List(_) => String::new(),
                    };
                    if boxes.is_empty() {
                        boxes.push(Default::default());
                    }
                    let last = boxes.last_mut().expect("a box is open");
                    last.0.push_str(&text);
                    last.1
                        .extend(lines(std::slice::from_ref(block), style.bold));
                }
            }
        }
        boxes
    }

    fn item(&mut self, item: &Item, depth: usize, start: u64, style: Style) -> String {
        let indent = layout::LIST_INDENT * style.unit * EMU_PER_CM;
        let marker = if item.ordered {
            let start = match start.min(MAX_START) {
                1 => String::new(),
                start => format!(" startAt=\"{start}\""),
            };
            format!("<a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\"{start}/>")
        } else {
            let bullet = ["\u{2022}", "\u{25e6}", "\u{25aa}"][depth % 3];
            format!("<a:buFont typeface=\"Arial\"/><a:buChar char=\"{bullet}\"/>")
        };
        let attributes = format!(
            " marL=\"{}\" lvl=\"{depth}\" indent=\"-{}\"",
            (indent * (depth + 1) as f64).round() as i64,
            indent.round() as i64
        );
        self.marked(&item.runs, &attributes, &marker, style)
    }

    fn paragraph(&mut self, runs: &[Run], attributes: &str, style: Style) -> String {
        self.marked(runs, attributes, "<a:buNone/>", style)
    }

    fn marked(&mut self, runs: &[Run], attributes: &str, marker: &str, style: Style) -> String {
        let mut out = format!(
            "<a:p><a:pPr{attributes}><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:spcAft><a:spcPts val=\"{}\"/></a:spcAft>{marker}</a:pPr>",
            style.points(layout::PARAGRAPH_GAP)
        );
        for run in merge_adjacent(outside_links(runs)) {
            let properties = self.properties(&run, style);
            for (i, line) in run.text.split('\n').enumerate() {
                if i > 0 {
                    out.push_str(&format!("<a:br>{properties}</a:br>"));
                }
                if !line.is_empty() {
                    out.push_str(&format!(
                        "<a:r>{properties}<a:t>{}</a:t></a:r>",
                        xml::text(line)
                    ));
                }
            }
        }
        out.push_str("</a:p>\n");
        out
    }

    fn properties(&mut self, run: &Run, style: Style) -> String {
        let mut out = String::from("<a:rPr");
        if let Some(language) = &self.language {
            out.push_str(&format!(" lang=\"{language}\""));
        }
        out.push_str(&format!(" sz=\"{}\"", style.points(1.0)));
        if run.bold || style.bold {
            out.push_str(" b=\"1\"");
        }
        if run.italic {
            out.push_str(" i=\"1\"");
        }
        if run.underline {
            out.push_str(" u=\"sng\"");
        }
        if run.strike {
            out.push_str(" strike=\"sngStrike\"");
        }
        match run.script {
            Position::Baseline => {}
            Position::Sub => out.push_str(" baseline=\"-25000\""),
            Position::Super => out.push_str(" baseline=\"30000\""),
        }
        out.push('>');
        if run.code {
            out.push_str("<a:latin typeface=\"Consolas\"/><a:cs typeface=\"Consolas\"/>");
        }
        // A slide has no place for a link into the document.
        if let Some(href) = run
            .href
            .as_deref()
            .filter(|h| !h.is_empty() && !h.starts_with('#'))
        {
            let id = self.rel(Rel::Hyperlink(href.to_string()));
            out.push_str(&format!("<a:hlinkClick r:id=\"{id}\"/>"));
        }
        out.push_str("</a:rPr>");
        out
    }
}

impl Style {
    /// A part of the text size, in hundredths of a point.
    fn points(self, part: f64) -> u32 {
        (self.size * part * 100.0).round().clamp(100.0, 400_000.0) as u32
    }
}
