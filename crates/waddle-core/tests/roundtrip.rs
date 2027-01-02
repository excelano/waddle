//! The conformance test: write a package, read it back with docling.rs's own
//! reader, and compare. `DESIGN.md` §6.
//!
//! Three comparisons, weakest to strongest. The Markdown exports agree once
//! whitespace is set aside, because the ODF reader rebuilds a paragraph's
//! Markdown from its runs with docling's own spacing rules. The structured
//! runs come back with their text and formatting. And a second trip is a
//! fixed point: what the reader produced, written and read again, is equal.
//!
//! When LibreOffice is installed, every package is also opened by `soffice`
//! and converted to PDF, which is the cheapest proof that a package loads
//! without a repair prompt. Without it that check is skipped and says so.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::path::Path;
use std::process::Command;

use docling::{DocumentConverter, InputFormat, SourceDocument};
use docling_core::tree::{ItemTree, TreeKind};
use docling_core::{
    CaptionParent, ContentLayer, DoclingDocument, InlineRun, Node, PictureDescription, Script,
    inline_paragraph_node,
};
use waddle_core::{Output, Target, docx, odp, ods, odt, pptx, xlsx};

/// A 16 by 12 grey PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x0c, 0x08, 0x02, 0x00, 0x00, 0x00, 0xe4, 0x85, 0xaa,
    0xd6, 0x00, 0x00, 0x00, 0x13, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xb8, 0x40, 0x22, 0x60,
    0x18, 0xd5, 0x30, 0xaa, 0x01, 0x3b, 0x00, 0x00, 0x99, 0xc3, 0xd4, 0x10, 0x65, 0x6a, 0xad, 0xca,
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn read_back(target: Target, bytes: Vec<u8>) -> DoclingDocument {
    let format = match target {
        Target::Odt => InputFormat::Odt,
        Target::Docx => InputFormat::Docx,
        Target::Ods => InputFormat::Ods,
        Target::Odp => InputFormat::Odp,
        Target::Xlsx => InputFormat::Xlsx,
        Target::Pptx => InputFormat::Pptx,
    };
    let source = SourceDocument::from_bytes(format!("t.{target}"), format, bytes);
    DocumentConverter::new()
        .convert(source)
        .expect("docling reads the package back")
        .document
}

/// With `WADDLE_DUMP=/some/dir`, every package written here is also saved
/// there, named by the test, so it can be opened in Writer by hand.
fn trip(target: Target, doc: &DoclingDocument) -> (DoclingDocument, Output) {
    let out = match target {
        Target::Odt => odt::write(doc),
        Target::Docx => docx::write(doc),
        Target::Ods => ods::write(doc),
        Target::Odp => odp::write(doc),
        Target::Xlsx => xlsx::write(doc),
        Target::Pptx => pptx::write(doc),
    }
    .expect("the package writes");
    let name = format!(
        "{}.{target}",
        std::thread::current()
            .name()
            .unwrap_or("test")
            .replace("::", "_")
    );
    if let Some(dir) = std::env::var_os("WADDLE_DUMP") {
        std::fs::write(Path::new(&dir).join(&name), &out.bytes)
            .expect("dump directory is writable");
    }
    assert_opens_in_writer(&name, &out.bytes);
    (read_back(target, out.bytes.clone()), out)
}

fn odt_trip(doc: &DoclingDocument) -> (DoclingDocument, Output) {
    trip(Target::Odt, doc)
}

fn docx_trip(doc: &DoclingDocument) -> (DoclingDocument, Output) {
    trip(Target::Docx, doc)
}

fn ods_trip(doc: &DoclingDocument) -> (DoclingDocument, Output) {
    trip(Target::Ods, doc)
}

/// Convert the package to PDF with headless LibreOffice, each call in its
/// own profile directory so parallel tests do not share one instance.
/// `name` carries the package's extension.
fn assert_opens_in_writer(name: &str, bytes: &[u8]) {
    converted(name, bytes, "pdf", "pdf");
}

/// The lines of a package as LibreOffice shows them, list numbers included,
/// or `None` without LibreOffice.
fn shown(name: &str, bytes: &[u8]) -> Option<Vec<String>> {
    let text = converted(name, bytes, "txt:Text (encoded):UTF8", "txt")?;
    let text = String::from_utf8(text).expect("UTF-8");
    let lines = text.trim_start_matches('\u{feff}').lines();
    Some(
        lines
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect(),
    )
}

/// The lines of a PDF, or `None` without `pdftotext`.
fn pdf_lines(pdf: &[u8]) -> Option<Vec<String>> {
    if Command::new("pdftotext").arg("-v").output().is_err() {
        eprintln!("pdftotext not installed; skipping the text of a PDF");
        return None;
    }
    let path = std::env::temp_dir().join(format!(
        "waddle-lines-{}-{:?}.pdf",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&path, pdf).expect("temp PDF");
    let out = Command::new("pdftotext")
        .arg("-layout")
        .arg(&path)
        .arg("-")
        .output()
        .expect("pdftotext runs");
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    Some(
        text.lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect(),
    )
}

/// The package converted by LibreOffice, or `None` without it.
fn converted(name: &str, bytes: &[u8], filter: &str, extension: &str) -> Option<Vec<u8>> {
    if Command::new("soffice").arg("--version").output().is_err() {
        eprintln!("soffice not installed; skipping the Writer check for {name}");
        return None;
    }
    let dir =
        std::env::temp_dir().join(format!("waddle-{extension}-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let odt = dir.join(name);
    std::fs::write(&odt, bytes).expect("temp package");
    let result = Command::new("soffice")
        .arg("--headless")
        .arg(format!(
            "-env:UserInstallation=file://{}",
            dir.join("profile").display()
        ))
        .arg("--convert-to")
        .arg(filter)
        .arg("--outdir")
        .arg(&dir)
        .arg(&odt)
        .output()
        .expect("soffice runs");
    let file = dir.join(name).with_extension(extension);
    assert!(
        result.status.success() && file.is_file(),
        "Writer did not convert {name}: {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let converted = std::fs::read(&file).expect("the converted file");
    let _ = std::fs::remove_dir_all(&dir);
    Some(converted)
}

/// The document's nodes with their page geometry set aside.
fn text_nodes(doc: &DoclingDocument) -> Vec<Node> {
    fn bare(node: &Node) -> &Node {
        match node {
            Node::Prov { inner, .. } | Node::Located { inner, .. } => bare(inner),
            node => node,
        }
    }
    doc.nodes()
        .iter()
        .filter(|n| !matches!(n, Node::PageInfo { .. }))
        .map(|n| bare(n).clone())
        .collect()
}

fn squeezed(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn assert_fixed_point(back: &DoclingDocument) {
    assert_fixed_point_for(Target::Odt, back);
}

fn assert_fixed_point_for(target: Target, back: &DoclingDocument) {
    let (again, _) = trip(target, back);
    assert_eq!(
        again.nodes(),
        back.nodes(),
        "a second {target} trip changes the document"
    );
}

#[test]
fn headings_and_a_markdown_paragraph() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "Report");
    doc.add_heading(2, "Intro");
    doc.add_heading(3, "Detail");
    doc.add_paragraph(
        r"See [the spec](https://example.com/spec) for **details**, *emphasis* and a\_name &amp; more.",
    );
    let (back, out) = odt_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);

    assert_eq!(
        squeezed(&back.export_to_markdown()),
        squeezed(&doc.export_to_markdown())
    );
    assert_eq!(
        back.nodes()[0],
        Node::Heading {
            level: 1,
            text: "Report".into()
        }
    );
    assert_eq!(
        back.nodes()[1],
        Node::Heading {
            level: 2,
            text: "Intro".into()
        }
    );
    assert_eq!(
        back.nodes()[2],
        Node::Heading {
            level: 3,
            text: "Detail".into()
        }
    );
    let Node::InlineGroup { runs, .. } = &back.nodes()[3] else {
        panic!(
            "formatted paragraph reads back as runs, got {:?}",
            back.nodes()[3]
        );
    };
    let texts: Vec<(&str, bool, bool)> = runs
        .iter()
        .map(|r| (r.text.as_str(), r.bold, r.italic))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("See", false, false),
            ("the spec", false, false),
            ("for", false, false),
            ("details", true, false),
            (",", false, false),
            ("emphasis", false, true),
            ("and a_name & more.", false, false),
        ],
        "the reader trims its runs and keeps their spacing in the Markdown"
    );
    assert_fixed_point(&back);
}

#[test]
fn structured_runs_keep_underline_and_script_and_their_link() {
    let runs = vec![
        InlineRun {
            text: "H".into(),
            ..Default::default()
        },
        InlineRun {
            text: "2".into(),
            script: Script::Sub,
            ..Default::default()
        },
        InlineRun {
            text: "O is ".into(),
            ..Default::default()
        },
        InlineRun {
            text: "underlined".into(),
            underline: true,
            ..Default::default()
        },
        InlineRun {
            text: " and ".into(),
            ..Default::default()
        },
        InlineRun {
            text: "struck".into(),
            strike: true,
            ..Default::default()
        },
        InlineRun {
            text: " here".into(),
            ..Default::default()
        },
    ];
    let md = "H2O is underlined and ~~struck~~ [here](https://example.com/)".to_string();
    let mut doc = DoclingDocument::new("t");
    doc.push(inline_paragraph_node(md, runs.clone(), false));
    let (back, _) = odt_trip(&doc);
    let Node::InlineGroup {
        runs: got, md_text, ..
    } = &back.nodes()[0]
    else {
        panic!("got {:?}", back.nodes()[0]);
    };
    let shape: Vec<(&str, Script, bool, bool)> = got
        .iter()
        .map(|r| (r.text.as_str(), r.script, r.underline, r.strike))
        .collect();
    assert_eq!(
        shape,
        vec![
            ("H", Script::Baseline, false, false),
            ("2", Script::Sub, false, false),
            ("O is", Script::Baseline, false, false),
            ("underlined", Script::Baseline, true, false),
            ("and", Script::Baseline, false, false),
            ("struck", Script::Baseline, false, true),
            ("here", Script::Baseline, false, false),
        ]
    );
    assert!(
        md_text.contains("[here](https://example.com/)"),
        "{md_text}"
    );
    assert!(md_text.starts_with("H2O is"), "{md_text}");
    assert_fixed_point(&back);
}

#[test]
fn wrappers_are_transparent_and_layers_are_dropped() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Group {
        label: "section".into(),
        name: None,
        layer: None,
        children: vec![Node::Located {
            location: [0, 0, 10, 10],
            inner: Box::new(Node::Paragraph {
                text: "kept".into(),
            }),
        }],
    });
    doc.push(Node::Furniture {
        layer: docling_core::ContentLayer::Furniture,
        inner: Box::new(Node::Paragraph {
            text: "running head".into(),
        }),
    });
    let (back, out) = odt_trip(&doc);
    assert_eq!(
        back.nodes(),
        vec![Node::Paragraph {
            text: "kept".into()
        }]
    );
    assert_eq!(out.warnings.len(), 1);
    assert_eq!(out.warnings[0].node, "furniture");
}

/// The variants docling-core 2 added: a track cue is the node it wraps, a
/// labelled text is the paragraph docling's Markdown spells, and a furniture
/// text is dropped with its layer like any other furniture.
#[test]
fn a_track_a_labelled_text_and_a_furniture_text_follow_docling() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Track {
        track: docling_core::tree::TreeTrack {
            start_time: 0.0,
            end_time: 1.5,
            identifier: None,
            voice: None,
        },
        cue: "a cue".into(),
        inner: Box::new(Node::Paragraph {
            text: "a cue".into(),
        }),
    });
    doc.push(Node::LabeledText {
        label: "footnote".into(),
        text: "a note".into(),
        href: Some("https://a.org/note".into()),
        level: None,
    });
    doc.push(Node::FurnitureText {
        label: "page_footer".into(),
        text: "page 1".into(),
    });
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, &doc);
        assert_eq!(
            back.export_to_markdown(),
            "a cue\n\n[a note](https://a.org/note)\n",
            "{target:?}"
        );
        assert_eq!(out.warnings.len(), 1, "{target:?}: {:?}", out.warnings);
        assert_eq!(out.warnings[0].node, "furniture_text");
        assert_fixed_point_for(target, &back);
    }
}

/// A transcript is written as docling's Markdown prints it: the caption, the
/// cover as a picture, then the cues. A recording it holds has no place in the
/// package and is reported.
#[test]
fn a_track_item_is_its_caption_its_cover_and_its_cues() {
    let cue = |text: &str| Node::Track {
        track: docling_core::tree::TreeTrack {
            start_time: 0.0,
            end_time: 1.5,
            identifier: None,
            voice: None,
        },
        cue: text.into(),
        inner: Box::new(Node::Paragraph { text: text.into() }),
    };
    let recording = docling_core::MediaRef {
        mimetype: "video/mp4".into(),
        uri: "video/1.mp4".into(),
        data: None,
    };
    for (video, warnings) in [(None, 0), (Some(recording), 1)] {
        let mut doc = DoclingDocument::new("t");
        doc.push(Node::TrackItem {
            caption: Some("Interview".into()),
            cover: Some(docling_core::PictureImage {
                mimetype: "image/png".into(),
                width: 16,
                height: 12,
                data: PNG.to_vec(),
                dpi: 72,
                display_size: None,
            }),
            audio: None,
            video,
            children: vec![cue("first cue"), cue("second cue")],
        });
        for target in [Target::Odt, Target::Docx, Target::Odp] {
            let (back, out) = trip(target, &doc);
            let body = back.export_to_markdown();
            let body = &body[body.find("Interview").expect("the caption returns")..];
            assert_eq!(
                body, "Interview\n\n<!-- image -->\n\nfirst cue\n\nsecond cue\n",
                "{target:?}"
            );
            assert_eq!(
                out.warnings.len(),
                warnings,
                "{target:?}: {:?}",
                out.warnings
            );
            for warning in &out.warnings {
                assert_eq!(
                    warning.to_string(),
                    "track_item: written without its recording"
                );
            }
        }
    }
}

/// A PDF heading a link covers comes as a labelled text with a level; it is a
/// heading in every target, and at level 1 it opens a slide.
#[test]
fn a_labelled_text_with_a_level_is_a_heading() {
    let mut doc = DoclingDocument::new("t");
    for title in ["One", "Two"] {
        doc.push(Node::LabeledText {
            label: "section_header".into(),
            text: title.into(),
            href: Some("https://a.org/".into()),
            level: Some(1),
        });
        doc.add_paragraph("body");
    }
    for target in [Target::Odt, Target::Docx, Target::Odp] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        let titles = back
            .nodes()
            .iter()
            .filter(|n| match n {
                Node::Located { inner, .. } => {
                    matches!(
                        *inner.labeled_as_paragraph(),
                        Node::Heading { level: 1, .. }
                    )
                }
                n => matches!(*n.labeled_as_paragraph(), Node::Heading { level: 1, .. }),
            })
            .count();
        assert_eq!(titles, 2, "{target:?}: {:?}", back.nodes());
    }
}

/// The variants docling-core 2.49 added: a list text, the AsciiDoc reader's
/// paragraph inside a list, is the paragraph every serializer but docling's
/// Markdown list reads it as; an anchor, the `.doc` reader's bookmark, is a
/// bookmark in the next paragraph, which adds no node on the way back and
/// raises no warning.
#[test]
fn a_list_text_is_a_paragraph_and_an_anchor_adds_no_node() {
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph("before");
    doc.push(Node::Anchor { id: "here".into() });
    doc.push(Node::ListText {
        level: 1,
        text: "a list text".into(),
        glue: false,
        item_child: false,
    });
    let mut expected = DoclingDocument::new("t");
    expected.add_paragraph("before");
    expected.add_paragraph("a list text");
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        assert_eq!(
            back.export_to_doclang(),
            expected.export_to_doclang(),
            "{target:?}"
        );
        assert_fixed_point_for(target, &back);
    }
}

/// A `.doc` document's internal link: the anchor becomes a bookmark in the
/// paragraph after it, and a link to `#id` points at the bookmark, so both
/// readers return the link. DOCX resolves `w:hyperlink w:anchor` through the
/// bookmark; ODF keeps the `xlink:href` as written.
#[test]
fn an_internal_link_comes_back_with_its_bookmark() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Anchor {
        id: "target".into(),
    });
    doc.add_paragraph("The target paragraph.");
    doc.add_paragraph("See [the target](#target) above.");
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        assert!(
            back.export_to_markdown().contains("[the target](#target)"),
            "{target:?}: {}",
            back.export_to_markdown()
        );
    }
    let docx = docx::write(&doc).unwrap();
    let xml = package_part(&docx.bytes, "word/document.xml");
    assert!(xml.contains("<w:bookmarkStart w:id=\"0\" w:name=\"target\"/>"));
    assert!(xml.contains("<w:hyperlink w:anchor=\"target\">"));
    let odt = odt::write(&doc).unwrap();
    assert!(
        package_part(&odt.bytes, "content.xml").contains("<text:bookmark text:name=\"target\"/>")
    );
}

/// A target in a list item or a table cell is a bookmark in that item or cell.
#[test]
fn a_target_in_a_list_item_or_a_cell_is_a_bookmark_there() {
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph("See [the item](#item) and [the cell](#cell).");
    doc.push(list_item(false, 0, true, 0, "An item"));
    doc.push(Node::Table(docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![vec!["Name".into(), "Oak".into()]],
        location: None,
        structure: None,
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
    for node in doc.nodes_mut() {
        match node {
            Node::ListItem { anchors, .. } => anchors.push("item".into()),
            Node::Table(table) => table.cell_anchors.push((0, 1, "cell".into())),
            _ => {}
        }
    }
    let docx = package_part(&docx::write(&doc).unwrap().bytes, "word/document.xml");
    let odt = package_part(&odt::write(&doc).unwrap().bytes, "content.xml");
    for (xml, mark, id, text) in [
        (&docx, "w:bookmarkStart", "item", "An item"),
        (&docx, "w:bookmarkStart", "cell", "Oak"),
        (&odt, "text:bookmark ", "item", "An item"),
        (&odt, "text:bookmark ", "cell", "Oak"),
    ] {
        let at = xml.find(&format!("name=\"{id}\"/>")).expect(id);
        assert!(xml[..at].rfind('<') == xml[..at].rfind(&format!("<{mark}")));
        let paragraph = xml[at..].split("</w:p>").next().unwrap();
        let paragraph = paragraph.split("</text:p>").next().unwrap();
        assert!(paragraph.contains(text), "{id}: {paragraph}");
    }
}

#[test]
fn a_link_to_a_headings_generated_identifier_comes_back() {
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph("See [the target](#target-section) below.");
    doc.add_heading(2, "Target section");
    doc.add_paragraph("Body.");
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        assert!(
            back.export_to_markdown()
                .contains("[the target](#target-section)"),
            "{target:?}: {}",
            back.export_to_markdown()
        );
    }
}

fn package_part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut part = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(name).unwrap(), &mut part).unwrap();
    part
}

/// The model has no language, so no part declares one.
#[test]
fn no_package_claims_a_language() {
    let mut doc = DoclingDocument::new("t");
    doc.push(heading(1, "Titel"));
    doc.push(paragraph("Ein **deutscher** Satz."));
    for target in [
        Target::Odt,
        Target::Docx,
        Target::Ods,
        Target::Odp,
        Target::Xlsx,
        Target::Pptx,
    ] {
        let (_, out) = trip(target, &doc);
        let zip = zip::ZipArchive::new(std::io::Cursor::new(&out.bytes)).unwrap();
        let names = zip.file_names().map(|name| name.unwrap());
        for name in names.filter(|name| name.ends_with(".xml")) {
            let part = package_part(&out.bytes, &name);
            for declared in ["fo:language", "<w:lang", " lang=\""] {
                assert!(!part.contains(declared), "{target:?}: {declared} in {name}");
            }
        }
    }
}

#[test]
fn a_package_declares_the_language_it_is_given() {
    let language: waddle_core::Language = "de-AT".parse().unwrap();
    let mut doc = DoclingDocument::new("t");
    doc.push(paragraph("Ein Satz."));
    let language = Some(&language);
    let odf = "fo:language=\"de\" fo:country=\"AT\"";
    for (out, part, declared) in [
        (
            waddle_core::odt::write_in(&doc, language),
            "styles.xml",
            odf,
        ),
        (
            waddle_core::ods::write_in(&doc, language),
            "styles.xml",
            odf,
        ),
        (
            waddle_core::odp::write_in(&doc, language),
            "styles.xml",
            odf,
        ),
        (
            waddle_core::docx::write_in(&doc, language),
            "word/styles.xml",
            "<w:lang w:val=\"de-AT\" w:eastAsia=\"de-AT\" w:bidi=\"de-AT\"/>",
        ),
        (
            waddle_core::pptx::write_in(&doc, language),
            "ppt/slides/slide1.xml",
            " lang=\"de-AT\"",
        ),
    ] {
        let xml = package_part(&out.unwrap().bytes, part);
        assert!(xml.contains(declared), "{declared} in {part}");
    }
}

/// The reader of each format returns an author's alt text; a description with
/// any other provenance is not written as one.
#[test]
fn a_pictures_alt_text_comes_back_and_only_that() {
    let picture = |description| Node::Picture {
        caption: None,
        caption_href: None,
        image: None,
        classification: None,
        description,
        caption_parent: CaptionParent::Body,
        caption_location: None,
    };
    let alt = PictureDescription::alt_text("a \"grey\" box < 2 cm & flat");
    let mut doc = DoclingDocument::new("t");
    doc.push(picture(Some(alt.clone())));
    doc.push(picture(Some(PictureDescription {
        text: "read off the pixels".into(),
        provenance: "ocr".into(),
    })));
    for target in [Target::Odt, Target::Docx, Target::Odp, Target::Pptx] {
        let (back, _) = trip(target, &doc);
        let descriptions: Vec<Option<PictureDescription>> = on_slides(back.nodes())
            .iter()
            .filter_map(|node| match node {
                Node::Picture { description, .. } => Some(description.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(descriptions, [Some(alt.clone()), None], "{target:?}");
        // The ODF reader has it as text of the picture's paragraph as well.
        let paragraphs = back
            .nodes()
            .iter()
            .filter(|node| matches!(node, Node::Paragraph { .. }))
            .count();
        assert_eq!(
            paragraphs,
            usize::from(target == Target::Odt),
            "{target:?}: {:?}",
            back.nodes()
        );
    }
}

fn list_item(ordered: bool, number: u64, first: bool, level: u8, text: &str) -> Node {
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
fn lists_come_back_nested_numbered_and_started() {
    let mut doc = DoclingDocument::new("t");
    doc.push(list_item(true, 3, true, 0, "three **bold**"));
    doc.push(list_item(true, 4, false, 0, "four"));
    doc.push(list_item(false, 0, false, 1, "a bullet under four"));
    doc.push(list_item(false, 0, false, 1, "another"));
    doc.push(list_item(true, 5, false, 0, "five"));
    doc.push(list_item(false, 0, true, 0, "a new bullet list"));
    let (back, out) = odt_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    type Shape<'a> = (bool, u64, bool, u8, &'a str, Option<&'a str>);
    let shape: Vec<Shape> = back
        .nodes()
        .iter()
        .map(|n| match n {
            Node::ListItem {
                ordered,
                number,
                first_in_list,
                level,
                text,
                marker,
                ..
            } => (
                *ordered,
                *number,
                *first_in_list,
                *level,
                text.as_str(),
                marker.as_deref(),
            ),
            other => panic!("not a list item: {other:?}"),
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (true, 3, true, 0, "three **bold**", Some("3.")),
            (true, 4, false, 0, "four", Some("4.")),
            (false, 1, true, 1, "a bullet under four", None),
            (false, 2, false, 1, "another", None),
            (true, 5, false, 0, "five", Some("5.")),
            (false, 1, true, 0, "a new bullet list", None),
        ]
    );
    assert_fixed_point(&back);
}

#[test]
fn a_table_keeps_its_grid_spans_and_caption_text() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![
            vec!["Name".into(), "Q1".into(), "Q2".into()],
            vec!["Total".into(), "both".into(), "both".into()],
            vec!["Tall".into(), "1".into(), "2".into()],
            vec!["Tall".into(), "3".into(), "4".into()],
        ],
        location: None,
        structure: Some(docling_core::TableStructure {
            header_row: vec![true, false, false, false],
            col_continuation: vec![
                vec![false; 3],
                vec![false, false, true],
                vec![false; 3],
                vec![false; 3],
            ],
            row_continuation: vec![
                vec![false; 3],
                vec![false; 3],
                vec![false; 3],
                vec![true, false, false],
            ],
            row_header: Vec::new(),
            col_header: Vec::new(),
        }),
        cell_blocks: None,
        caption: Some("Table 1: quarters".into()),
        caption_parent: CaptionParent::Body,
        caption_location: None,
        cells: None,
        footnotes: Vec::new(),
        document_index: false,
        footnotes_as_runs: false,
        exact_cell_boxes: None,
    }));
    let (back, out) = odt_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let Node::InlineGroup { md_text, .. } = &back.nodes()[0] else {
        panic!("{:?}", back.nodes()[0])
    };
    assert_eq!(
        md_text, "*Table 1: quarters*",
        "the caption reads back as a paragraph before the table, in the italics of its style (DESIGN.md §6)"
    );
    let Node::Table(table) = &back.nodes()[1] else {
        panic!("{:?}", back.nodes()[1]);
    };
    assert_eq!(table.rows, doc_table(&doc).rows);
    let structure = table.structure.as_ref().expect("structure");
    assert_eq!(structure.col_continuation[1], vec![false, false, true]);
    assert_eq!(structure.row_continuation[3], vec![true, false, false]);
    let header: Vec<bool> = table
        .derive_cells()
        .iter()
        .map(|c| c.column_header)
        .collect();
    assert_eq!(header.iter().filter(|h| **h).count(), 3, "{header:?}");
    assert!(header[..3].iter().all(|h| *h), "{header:?}");
    assert_fixed_point(&back);
}

fn doc_table(doc: &DoclingDocument) -> &docling_core::Table {
    match &doc.nodes()[0] {
        Node::Table(t) => t,
        other => panic!("{other:?}"),
    }
}

#[test]
fn pictures_with_and_without_bytes_come_back_as_pictures() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Picture {
        caption: Some("Figure 1: a grey box".into()),
        caption_href: None,
        image: None,
        classification: None,
        description: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
    });
    doc.push(png_picture(None));
    doc.add_paragraph("after");
    let (back, out) = odt_trip(&doc);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    assert_eq!(
        out.warnings[0].to_string(),
        "picture: written as a placeholder"
    );
    let kinds: Vec<&str> = back.nodes().iter().map(waddle_core::node::kind).collect();
    assert_eq!(
        kinds,
        vec!["inline_group", "picture", "picture", "paragraph"]
    );
    assert_fixed_point(&back);
}

/// A picture of the placeholder the writer embeds, which is a valid 16 by 12
/// PNG, taken from the writer's own output to serve as real bytes.
/// An SVG picture, the form docling's DOCX reader gives a DrawingML shape,
/// goes into DOCX as a PNG blip carrying the SVG through Word's `svgBlip`
/// extension, so the reader, which cannot measure an SVG, returns a PNG.
#[cfg(feature = "svg-fallback")]
#[test]
fn docx_writes_an_svg_picture_with_a_png_in_front() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100"><rect x="10" y="10" width="180" height="80" fill="#4a90d9" stroke="#000"/><text x="100" y="58" font-family="Calibri, Arial, Helvetica, sans-serif" font-size="20" text-anchor="middle">Start</text></svg>"##;
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Picture {
        caption: None,
        caption_href: None,
        image: Some(docling_core::PictureImage {
            mimetype: "image/svg+xml".into(),
            width: 200,
            height: 100,
            data: svg.to_vec(),
            dpi: docling_core::PictureImage::DEFAULT_DPI,
            display_size: None,
        }),
        classification: None,
        description: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
    });
    let (back, out) = docx_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let image = back
        .nodes()
        .iter()
        .find_map(|n| match n {
            Node::Picture { image, .. } => image.clone(),
            _ => None,
        })
        .expect("a picture with data");
    assert_eq!(image.mimetype, "image/png");
    assert_eq!((image.width, image.height), (400, 200));
    let xml = package_part(&out.bytes, "word/document.xml");
    assert!(xml.contains("<a:blip r:embed=\"rId3\"><a:extLst><a:ext uri=\"{96DAC541-7B7A-43D3-8B79-37D633B846F1}\"><asvg:svgBlip"));
    assert!(xml.contains("r:embed=\"rId4\"/></a:ext></a:extLst></a:blip>"));
    assert_eq!(
        package_part(&out.bytes, "word/media/image2.svg").as_bytes(),
        svg
    );
}

fn png_picture(display_size: Option<[f32; 2]>) -> Node {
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
    let out = odt::write(&doc).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(out.bytes)).unwrap();
    let mut file = archive.by_name("Pictures/image1.png").unwrap();
    let mut png = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut png).unwrap();
    Node::Picture {
        caption: None,
        caption_href: None,
        image: Some(docling_core::PictureImage {
            mimetype: "image/png".into(),
            width: 16,
            height: 12,
            data: png,
            dpi: docling_core::PictureImage::DEFAULT_DPI,
            display_size,
        }),
        classification: None,
        description: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
    }
}

/// The size a picture was displayed at in its source is the size it is
/// written at, and both readers read it back; without one, the pixels at
/// 96 dpi, and wider than the text it is scaled to the text width.
#[test]
fn a_picture_keeps_its_displayed_size() {
    let mut doc = DoclingDocument::new("t");
    doc.push(png_picture(Some([2.5, 1.25])));
    doc.push(png_picture(None));
    doc.push(png_picture(Some([13.0, 2.0])));
    for target in [Target::Odt, Target::Docx] {
        let (back, _) = trip(target, &doc);
        let sizes: Vec<[f32; 2]> = back
            .nodes()
            .iter()
            .filter_map(|n| match n {
                Node::Picture { image, .. } => image.as_ref()?.display_size,
                _ => None,
            })
            .collect();
        let expected = [[2.5, 1.25], [16.0 / 96.0, 12.0 / 96.0], [6.5, 1.0]];
        assert_eq!(sizes.len(), expected.len(), "{target:?}: {sizes:?}");
        for (got, want) in sizes.iter().zip(expected) {
            for axis in 0..2 {
                assert!(
                    (got[axis] - want[axis]).abs() < 0.001,
                    "{target:?}: {sizes:?}"
                );
            }
        }
        assert_fixed_point_for(target, &back);
    }
}

#[test]
fn code_checkbox_and_page_break_degrade_as_documented() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Code {
        language: None,
        text: "fn main() {\n    println!(\"hi\");\n}".into(),
        orig: None,
        pretty: None,
    });
    doc.push(Node::CheckboxItem {
        checked: true,
        text: "done".into(),
    });
    doc.push(Node::PageBreak);
    doc.add_paragraph("next page");
    let (back, out) = odt_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(
        back.nodes(),
        vec![
            Node::Paragraph {
                text: "fn main() {\n    println!(\"hi\");\n}".into()
            },
            Node::Paragraph {
                text: "☑ done".into()
            },
            Node::Paragraph {
                text: "next page".into()
            },
        ]
    );
    assert_fixed_point(&back);
}

/// The DOCX reader trims every run and keeps formatting, links aside, so
/// the checks below read its shape rather than the ODF reader's.
#[test]
fn docx_headings_and_a_markdown_paragraph() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "Report");
    doc.add_heading(2, "Intro");
    doc.add_heading(3, "Detail");
    doc.add_paragraph(
        r"See [the spec](https://example.com/spec) for **details**, *emphasis* and a\_name &amp; more.",
    );
    let (back, out) = docx_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(
        squeezed(&back.export_to_markdown()),
        squeezed(&doc.export_to_markdown())
    );
    assert_eq!(
        back.nodes()[..3],
        [
            Node::Heading {
                level: 1,
                text: "Report".into()
            },
            Node::Heading {
                level: 2,
                text: "Intro".into()
            },
            Node::Heading {
                level: 3,
                text: "Detail".into()
            },
        ]
    );
    let Node::InlineGroup { runs, md_text, .. } = &back.nodes()[3] else {
        panic!("{:?}", back.nodes()[3]);
    };
    assert!(
        md_text.contains("[the spec](https://example.com/spec)"),
        "{md_text}"
    );
    assert!(runs.iter().any(|r| r.text == "details" && r.bold));
    assert!(runs.iter().any(|r| r.text == "emphasis" && r.italic));
    assert_fixed_point_for(Target::Docx, &back);
}

#[test]
fn docx_structured_runs_keep_underline_and_script() {
    let runs = vec![
        InlineRun {
            text: "H".into(),
            ..Default::default()
        },
        InlineRun {
            text: "2".into(),
            script: Script::Sub,
            ..Default::default()
        },
        InlineRun {
            text: "O is ".into(),
            ..Default::default()
        },
        InlineRun {
            text: "underlined".into(),
            underline: true,
            ..Default::default()
        },
        InlineRun {
            text: " and ".into(),
            ..Default::default()
        },
        InlineRun {
            text: "struck".into(),
            strike: true,
            ..Default::default()
        },
    ];
    let md = "H2O is underlined and ~~struck~~".to_string();
    let mut doc = DoclingDocument::new("t");
    doc.push(inline_paragraph_node(md, runs, false));
    let (back, _) = docx_trip(&doc);
    let Node::InlineGroup { runs: got, .. } = &back.nodes()[0] else {
        panic!("{:?}", back.nodes()[0]);
    };
    let shape: Vec<(&str, Script, bool, bool)> = got
        .iter()
        .map(|r| (r.text.as_str(), r.script, r.underline, r.strike))
        .collect();
    assert_eq!(
        shape,
        vec![
            ("H", Script::Baseline, false, false),
            ("2", Script::Sub, false, false),
            ("O is", Script::Baseline, false, false),
            ("underlined", Script::Baseline, true, false),
            ("and", Script::Baseline, false, false),
            ("struck", Script::Baseline, false, true),
        ]
    );
    assert_fixed_point_for(Target::Docx, &back);
}

#[test]
fn docx_lists_come_back_numbered_nested_and_started() {
    let mut doc = DoclingDocument::new("t");
    doc.push(list_item(true, 3, true, 0, "three **bold**"));
    doc.push(list_item(true, 4, false, 0, "four"));
    doc.push(list_item(false, 0, false, 1, "a bullet under four"));
    doc.push(list_item(false, 0, false, 1, "another"));
    doc.push(list_item(true, 5, false, 0, "five"));
    doc.push(list_item(false, 0, true, 0, "a new bullet list"));
    let (back, out) = docx_trip(&doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let shape: Vec<(bool, u64, u8, &str, Option<&str>)> = back
        .nodes()
        .iter()
        .map(|n| match n {
            Node::ListItem {
                ordered,
                number,
                level,
                text,
                marker,
                ..
            } => (*ordered, *number, *level, text.as_str(), marker.as_deref()),
            other => panic!("not a list item: {other:?}"),
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (true, 3, 0, "three **bold**", Some("3.")),
            (true, 4, 0, "four", Some("4.")),
            (false, 1, 1, "a bullet under four", None),
            (false, 2, 1, "another", None),
            (true, 5, 0, "five", Some("5.")),
            (false, 1, 0, "a new bullet list", None),
        ]
    );
    assert_fixed_point_for(Target::Docx, &back);
}

#[test]
fn docx_tables_pictures_code_and_checkboxes() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![
            vec!["Name".into(), "Q1".into(), "Q2".into()],
            vec!["Total".into(), "both".into(), "both".into()],
            vec!["Tall".into(), "1".into(), "2".into()],
            vec!["Tall".into(), "3".into(), "4".into()],
        ],
        location: None,
        structure: Some(docling_core::TableStructure {
            header_row: vec![true, false, false, false],
            col_continuation: vec![
                vec![false; 3],
                vec![false, false, true],
                vec![false; 3],
                vec![false; 3],
            ],
            row_continuation: vec![
                vec![false; 3],
                vec![false; 3],
                vec![false; 3],
                vec![true, false, false],
            ],
            row_header: Vec::new(),
            col_header: Vec::new(),
        }),
        cell_blocks: None,
        caption: Some("Table 1: quarters".into()),
        caption_parent: CaptionParent::Body,
        caption_location: None,
        cells: None,
        footnotes: Vec::new(),
        document_index: false,
        footnotes_as_runs: false,
        exact_cell_boxes: None,
    }));
    doc.push(Node::Picture {
        caption: Some("Figure 1".into()),
        caption_href: None,
        image: None,
        classification: None,
        description: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
    });
    doc.push(Node::Code {
        language: None,
        text: "fn main() {\n    println!(\"hi\");\n}".into(),
        orig: None,
        pretty: None,
    });
    doc.push(Node::CheckboxItem {
        checked: true,
        text: "done".into(),
    });
    doc.push(Node::PageBreak);
    doc.add_paragraph("next page");
    let (back, out) = docx_trip(&doc);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    let kinds: Vec<&str> = back.nodes().iter().map(waddle_core::node::kind).collect();
    assert_eq!(
        kinds,
        vec![
            "table",
            "paragraph",
            "picture",
            "code",
            "checkbox_item",
            "paragraph"
        ],
        "the table with its caption, caption, picture, code, checkbox, text; the reader takes nothing from a page break"
    );
    let Node::Table(table) = &back.nodes()[0] else {
        panic!()
    };
    assert_eq!(table.caption, doc_table(&doc).caption);
    assert_eq!(table.rows, doc_table(&doc).rows);
    let structure = table.structure.as_ref().expect("spans give a structure");
    assert_eq!(structure.col_continuation[1], vec![false, false, true]);
    assert_eq!(structure.row_continuation[3], vec![true, false, false]);
    assert_eq!(
        back.nodes()[3],
        Node::Code {
            // The reader guesses the language from the code.
            language: Some("Rust".into()),
            text: "fn main() {\n    println!(\"hi\");\n}".into(),
            orig: None,
            pretty: None
        }
    );
    assert_eq!(
        back.nodes()[4],
        Node::CheckboxItem {
            checked: true,
            text: "done".into()
        }
    );
    assert_fixed_point_for(Target::Docx, &back);
}

/// The ODS target, against what the spreadsheet reader actually gives back.
/// It reads cell text and nothing else: every table returns with
/// `structure: None`, so the header band does not survive, and the sheet name
/// is not read at all. DESIGN.md §6.
#[test]
fn ods_tables_come_back_as_tables_and_prose_is_reported() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(2, "Dropped");
    doc.add_paragraph("also dropped");
    doc.push(Node::Table(docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![
            vec!["Quarter".into(), "Revenue".into()],
            vec!["Q1".into(), "100".into()],
            vec!["Q2".into(), "150".into()],
        ],
        location: None,
        structure: None,
        cell_blocks: None,
        caption: Some("Table 1: quarters".into()),
        caption_parent: CaptionParent::Body,
        caption_location: None,
        cells: None,
        footnotes: Vec::new(),
        document_index: false,
        footnotes_as_runs: false,
        exact_cell_boxes: None,
    }));
    let (back, out) = ods_trip(&doc);

    let nodes = text_nodes(&back);
    let tables: Vec<&docling_core::Table> = nodes
        .iter()
        .filter_map(|n| match n {
            Node::Table(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 1, "{:?}", back.nodes());
    assert_eq!(tables[0].rows.len(), 3);
    assert_eq!(tables[0].rows[0], vec!["Quarter", "Revenue"]);
    assert_eq!(tables[0].rows[2], vec!["Q2", "150"]);

    // What the reader cannot give back, listed by name rather than tolerated.
    assert!(tables[0].structure.is_none(), "no header band survives");
    assert!(tables[0].caption.is_none(), "the sheet name is not read");

    // The prose is gone, and the run said so rather than dropping it quietly.
    let kinds: Vec<&str> = out.warnings.iter().map(|w| w.node).collect();
    assert_eq!(kinds, vec!["heading", "paragraph"]);
}

/// A blank row inside a table is a gap, and the reader's flood fill splits a
/// region on one. The table goes in whole and comes back as two. DESIGN.md §6.
#[test]
fn ods_splits_a_table_on_a_blank_row() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![
            vec!["a".into(), "b".into()],
            vec![String::new(), String::new()],
            vec!["c".into(), "d".into()],
        ],
        location: None,
        structure: None,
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
    let (back, _) = ods_trip(&doc);
    let tables = text_nodes(&back)
        .iter()
        .filter(|n| matches!(n, Node::Table(_)))
        .count();
    assert_eq!(tables, 2, "{:?}", back.nodes());
}

/// The slide rule, through the reader that settles it: a level 1 heading
/// opens a slide and becomes its title, and the reader gives that title back
/// as a level 1 heading. A slide with no title of its own is given one from
/// the page name, which is a heading the document did not have. DESIGN.md §6.
#[test]
fn odp_slides_split_on_level_one_headings_and_come_back() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "First slide");
    doc.add_paragraph("one");
    doc.add_heading(1, "Second slide");
    doc.add_heading(2, "A sub-heading");
    doc.add_paragraph("two");
    let (back, _) = trip(Target::Odp, &doc);

    let headings: Vec<(u8, &str)> = back
        .nodes()
        .iter()
        .filter_map(|n| match n {
            Node::Heading { level, text } => Some((*level, text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        headings,
        vec![
            (1, "First slide"),
            (1, "Second slide"),
            (2, "A sub-heading"),
        ],
        "{:?}",
        back.nodes()
    );
    let paragraphs: Vec<&str> = back
        .nodes()
        .iter()
        .filter_map(|n| match n {
            Node::Paragraph { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(paragraphs, vec!["one", "two"]);
}

/// A page break opens a slide with no title, and the reader names that slide
/// from its `draw:name` — a level 1 heading the document did not carry. It is
/// the one thing a slide adds rather than loses. DESIGN.md §6.
/// The reader takes no notice of where anything is, so the places are read
/// from LibreOffice, which makes a frame higher when its content is.
#[test]
fn odp_frames_are_on_the_slide_and_apart() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "A title");
    for _ in 0..5 {
        doc.add_paragraph("Some words that go on for a while. ".repeat(6).trim());
    }
    let row = |cells: [&str; 3]| cells.map(String::from).to_vec();
    doc.push(Node::Table(docling_core::Table {
        rows: vec![
            row(["Name", "", "Note"]),
            row(["one", "", "short"]),
            row(["", "", &"a long note ".repeat(12)]),
            row(["three", "3", ""]),
        ],
        ..Default::default()
    }));
    doc.push(Node::Picture {
        caption: Some("A picture larger than the slide".into()),
        caption_href: None,
        image: Some(docling_core::PictureImage {
            mimetype: "image/png".into(),
            width: 16,
            height: 12,
            data: PNG.to_vec(),
            dpi: 96,
            display_size: Some([40.0, 30.0]),
        }),
        classification: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
        description: None,
    });
    let (_, out) = trip(Target::Odp, &doc);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let Some(flat) = converted("places.odp", &out.bytes, "fodp", "fodp") else {
        return;
    };
    let flat = String::from_utf8(flat).expect("UTF-8");
    let slide = &flat[flat.find("<draw:page ").expect("a slide")..];
    let length = |frame: &str, name: &str| -> f64 {
        let value = frame.split(&format!(" svg:{name}=\"")).nth(1).expect(name);
        let value = value.split_once("cm\"").expect("centimeters").0;
        value.parse().expect("a number")
    };
    let mut bottom = 0.0;
    let mut count = 0;
    for frame in slide.split("<draw:frame ").skip(1) {
        let frame = &frame[..frame.find('>').expect("the tag ends")];
        if frame.contains("presentation:class=\"notes\"") {
            break;
        }
        let top = length(frame, "y");
        assert!(top >= bottom, "{frame} starts above {bottom}");
        assert!(length(frame, "x") + length(frame, "width") <= 28.0);
        bottom = top + length(frame, "height");
        count += 1;
    }
    assert_eq!(count, 5);
    assert!(bottom <= 15.75, "the last frame ends at {bottom}");
}

/// A deck of 4:3 slides as docling reads one from a PPTX or its own JSON: a
/// `PageInfo` before each slide, from the second slide on a page break after
/// it, and the slides as groups in the tree. The slides in `hidden` are not
/// shown.
fn deck(slides: Vec<Vec<Node>>, hidden: &[usize]) -> DoclingDocument {
    let mut doc = DoclingDocument::new("t");
    let mut tree = ItemTree::default();
    for (i, children) in slides.into_iter().enumerate() {
        let group = TreeKind::Group {
            label: "chapter".into(),
            name: format!("slide-{i}"),
        };
        let layer = hidden.contains(&i).then_some(ContentLayer::Invisible);
        tree.add(None, layer, group);
        doc.push(Node::PageInfo {
            page_no: i + 1,
            width: 9_144_000.0,
            height: 6_858_000.0,
        });
        children.into_iter().for_each(|node| doc.push(node));
        if i > 0 {
            doc.push(Node::PageBreak);
        }
    }
    doc.tree = Some(tree);
    doc
}

/// What the slides hold, out of their groups and without its place.
fn on_slides(nodes: &[Node]) -> Vec<Node> {
    let on = |node: &Node| match node {
        Node::Group { children, .. } => on_slides(children),
        Node::Prov { inner, .. } | Node::Located { inner, .. } => {
            on_slides(std::slice::from_ref(inner))
        }
        Node::PageInfo { .. } | Node::PageBreak => Vec::new(),
        node => vec![node.clone()],
    };
    nodes.iter().flat_map(on).collect()
}

fn heading(level: u8, text: &str) -> Node {
    Node::Heading {
        level,
        text: text.into(),
    }
}

fn paragraph(text: &str) -> Node {
    Node::Paragraph { text: text.into() }
}

fn titles(doc: &DoclingDocument) -> Vec<String> {
    let title = |node| match node {
        Node::Heading { level: 1, text } => Some(text),
        _ => None,
    };
    on_slides(doc.nodes())
        .into_iter()
        .filter_map(title)
        .collect()
}

/// The size of each slide.
fn slide_sizes(doc: &DoclingDocument) -> Vec<(f32, f32)> {
    let size = |node: &Node| match node {
        Node::PageInfo { width, height, .. } => Some((*width, *height)),
        _ => None,
    };
    doc.nodes().iter().filter_map(size).collect()
}

#[test]
fn a_deck_keeps_its_slides() {
    let doc = deck(
        vec![
            vec![heading(1, "First"), paragraph("one")],
            vec![paragraph("two, without a title")],
            vec![],
            vec![paragraph("three"), heading(1, "Fourth")],
        ],
        &[],
    );
    let (odp, _) = trip(Target::Odp, &doc);
    assert_eq!(titles(&odp), ["First", "Slide 2", "Slide 3", "Fourth"]);
    let (pptx, _) = trip(Target::Pptx, &doc);
    assert_eq!(titles(&pptx), ["First", "Fourth"]);
    assert_eq!(slide_sizes(&pptx), [(9_144_000.0, 6_858_000.0); 4]);
    assert_fixed_point_for(Target::Pptx, &pptx);
}

#[test]
fn a_slide_that_is_not_shown_is_left_out() {
    let hidden = Node::Furniture {
        layer: ContentLayer::Invisible,
        inner: Box::new(paragraph("not shown")),
    };
    let doc = deck(
        vec![
            vec![heading(1, "First")],
            vec![hidden],
            vec![heading(1, "Third")],
        ],
        &[1],
    );
    let (back, out) = trip(Target::Pptx, &doc);
    assert_eq!(slide_sizes(&back).len(), 2);
    assert_eq!(titles(&back), ["First", "Third"]);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
}

#[test]
fn a_page_break_before_a_title_starts_one_slide() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "First");
    doc.push(Node::PageBreak);
    doc.add_heading(1, "Second");
    doc.push(Node::PageBreak);
    doc.add_paragraph("without a title");
    let (odp, _) = trip(Target::Odp, &doc);
    assert_eq!(titles(&odp), ["First", "Second", "Slide 3"]);
    let (pptx, _) = trip(Target::Pptx, &doc);
    assert_eq!(titles(&pptx), ["First", "Second"]);
    assert_eq!(slide_sizes(&pptx), [(12_192_000.0, 6_858_000.0); 3]);
}

/// docling's PPTX reader returns text without its formatting, so the slide is
/// read here.
#[test]
fn text_in_a_pptx_keeps_its_formatting() {
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph("**bold** *italic* ~~gone~~ `code` [a link](https://example.org/?a=1&b=2)");
    doc.add_paragraph("[inside](#there)");
    let (back, out) = trip(Target::Pptx, &doc);
    let slide = package_part(&out.bytes, "ppt/slides/slide1.xml");
    for run in [
        " b=\"1\"></a:rPr><a:t>bold<",
        " i=\"1\"></a:rPr><a:t>italic<",
        " strike=\"sngStrike\"></a:rPr><a:t>gone<",
        "<a:latin typeface=\"Consolas\"/><a:cs typeface=\"Consolas\"/></a:rPr><a:t>code<",
        "<a:hlinkClick r:id=\"rId2\"/></a:rPr><a:t>a link<",
        "\"></a:rPr><a:t>inside<",
    ] {
        assert!(slide.contains(run), "{run}: {slide}");
    }
    let rels = package_part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("Target=\"https://example.org/?a=1&amp;b=2\" TargetMode=\"External\""));
    assert_eq!(on_slides(back.nodes()).len(), 2);
    assert_fixed_point_for(Target::Pptx, &back);
}

#[test]
fn pptx_lists_have_their_numbers() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "Lists");
    for node in [
        item(true, 3, true, 0, "three"),
        item(true, 4, false, 0, "four"),
        item(false, 1, true, 1, "under four"),
        item(true, 5, false, 0, "five"),
        item(true, 1, true, 0, "one"),
        item(true, 2, false, 0, "two"),
    ] {
        doc.push(node);
    }
    doc.add_paragraph("Between.");
    doc.push(item(true, 1, true, 0, "one again"));
    let (back, out) = trip(Target::Pptx, &doc);
    assert_fixed_point_for(Target::Pptx, &back);
    let expected = [
        "Lists",
        "3. three",
        "4. four",
        "\u{25e6} under four",
        "5. five",
        "1. one",
        "2. two",
        "Between.",
        "1. one again",
    ];
    let markdown = back.export_to_markdown();
    for line in expected.iter().skip(1).filter(|l| !l.contains("under")) {
        assert!(markdown.contains(line), "{line}: {markdown}");
    }
    let Some(pdf) = converted("lists.pptx", &out.bytes, "pdf", "pdf") else {
        return;
    };
    let Some(lines) = pdf_lines(&pdf) else {
        return;
    };
    assert_eq!(lines, expected);
}

#[test]
fn a_bullet_after_a_number_is_a_bullet_in_pptx() {
    // The second list starts at a depth below the item that follows it.
    for depth in [0, 1] {
        let mut doc = DoclingDocument::new("t");
        doc.push(item(true, 1, true, depth, "one"));
        doc.push(item(false, 1, false, 0, "bullet"));
        let (back, _) = trip(Target::Pptx, &doc);
        let ordered: Vec<bool> = on_slides(back.nodes())
            .iter()
            .filter_map(|node| match node {
                Node::ListItem { ordered, .. } => Some(*ordered),
                _ => None,
            })
            .collect();
        assert_eq!(ordered, [true, false], "depth {depth}");
    }
}

/// The reader has the paragraphs of a cell as the lines of its text.
#[test]
fn the_paragraphs_of_a_cell_stay_apart_in_pptx() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        rows: vec![vec!["one\ntwo".into(), "three".into()]],
        ..Default::default()
    }));
    let (back, _) = trip(Target::Pptx, &doc);
    let nodes = on_slides(back.nodes());
    let Node::Table(table) = &nodes[0] else {
        panic!("{nodes:?}");
    };
    assert_eq!(table.rows, [["one\ntwo", "three"]]);
}

#[test]
fn a_table_and_a_picture_on_a_pptx_slide_come_back() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "Both");
    let row = |cells: [&str; 3]| cells.map(String::from).to_vec();
    let flags = |rows: [[bool; 3]; 3]| rows.map(|row| row.to_vec()).to_vec();
    doc.push(Node::Table(docling_core::Table {
        rows: vec![
            row(["Name", "Both", "Both"]),
            row(["tall", "a", "b"]),
            row(["tall", "c", "d"]),
        ],
        structure: Some(docling_core::TableStructure {
            header_row: vec![true, false, false],
            col_continuation: flags([[false, false, true], [false; 3], [false; 3]]),
            row_continuation: flags([[false; 3], [false; 3], [true, false, false]]),
            row_header: Vec::new(),
            col_header: Vec::new(),
        }),
        ..Default::default()
    }));
    doc.push(Node::Picture {
        caption: Some("A caption".into()),
        caption_href: None,
        image: Some(docling_core::PictureImage {
            mimetype: "image/png".into(),
            width: 16,
            height: 12,
            data: PNG.to_vec(),
            dpi: 96,
            display_size: None,
        }),
        classification: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
        description: Some(PictureDescription::alt_text("What it shows")),
    });
    let (back, _) = trip(Target::Pptx, &doc);
    let nodes = on_slides(back.nodes());
    assert_eq!(nodes.len(), 4, "{nodes:?}");
    let Node::Table(table) = &nodes[1] else {
        panic!("{:?}", nodes[1]);
    };
    let Node::Table(source) = &doc.nodes()[1] else {
        unreachable!()
    };
    assert_eq!(table.rows, source.rows);
    let spans = |table: &docling_core::Table| {
        let cells = table.derive_cells().into_iter();
        cells
            .map(|c| {
                (
                    c.start_row,
                    c.start_col,
                    c.row_span,
                    c.col_span,
                    c.column_header,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(spans(table), spans(source));
    let Node::Picture {
        image, description, ..
    } = &nodes[3]
    else {
        panic!("{:?}", nodes[3]);
    };
    assert_eq!(image.as_ref().expect("its bytes").data, PNG);
    assert_eq!(
        description.as_ref().expect("its description").text,
        "What it shows"
    );
    assert_fixed_point_for(Target::Pptx, &back);
}

#[test]
fn odp_an_untitled_slide_comes_back_named() {
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph("before");
    doc.push(Node::PageBreak);
    doc.add_paragraph("after");
    let (back, _) = trip(Target::Odp, &doc);
    let headings: Vec<&str> = back
        .nodes()
        .iter()
        .filter_map(|n| match n {
            Node::Heading { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(headings, vec!["Slide 1", "Slide 2"], "{:?}", back.nodes());
}

fn read_doclang(doclang: &str) -> DoclingDocument {
    let source = SourceDocument::from_bytes(
        "t.dclg",
        InputFormat::XmlDoclang,
        doclang.as_bytes().to_vec(),
    );
    DocumentConverter::new()
        .convert(source)
        .expect("docling reads the DocLang")
        .document
}

/// docling-core#1019: the DocLang reader keeps an element's `<href>` and
/// a nested linked `<text>`, as `[text](url)` in the node's Markdown. Every
/// text target writes that as a hyperlink, never as the Markdown itself.
#[test]
fn a_link_read_from_doclang_is_written_as_a_link() {
    let doc = read_doclang(
        r#"<doclang>
  <heading level="2"><href uri="https://example.com/h"/>Linked heading</heading>
  <text><href uri="https://example.com/a"/>Whole paragraph</text>
  <text>See <text><href uri="https://example.com/b"/>the spec</text> for more.</text>
</doclang>"#,
    );
    let nodes = text_nodes(&doc);
    assert_eq!(
        *nodes[0].labeled_as_paragraph(),
        Node::Heading {
            level: 2,
            text: "[Linked heading](https://example.com/h)".into()
        }
    );
    assert_eq!(
        *nodes[1].labeled_as_paragraph(),
        Node::Paragraph {
            text: "[Whole paragraph](https://example.com/a)".into()
        }
    );
    let Node::InlineGroup { md_text, .. } = &nodes[2] else {
        panic!("{:?}", nodes[2]);
    };
    assert_eq!(md_text, "See [the spec](https://example.com/b) for more.");

    let (back, out) = odt_trip(&doc);
    let content = package_part(&out.bytes, "content.xml");
    for uri in ["h", "a", "b"] {
        assert!(content.contains(&format!(r#"xlink:href="https://example.com/{uri}""#)));
    }
    assert!(!content.contains("]("), "{content}");
    let md = back.export_to_markdown();
    assert!(md.contains("[the spec](https://example.com/b)"), "{md}");
    assert!(
        md.contains("[Whole paragraph](https://example.com/a)"),
        "{md}"
    );

    let (_, out) = docx_trip(&doc);
    let body = package_part(&out.bytes, "word/document.xml");
    assert_eq!(body.matches("<w:hyperlink r:id=").count(), 3, "{body}");
    assert!(!body.contains("]("), "{body}");
    let rels = package_part(&out.bytes, "word/_rels/document.xml.rels");
    for uri in ["h", "a", "b"] {
        assert!(
            rels.contains(&format!(r#"Target="https://example.com/{uri}""#)),
            "{rels}"
        );
    }

    let out = odp::write(&doc).expect("the package writes");
    let content = package_part(&out.bytes, "content.xml");
    assert_eq!(
        content.matches("<text:a xlink:href=").count(),
        3,
        "{content}"
    );
    assert!(!content.contains("]("), "{content}");
}

/// docling.rs #1207: a paragraph threaded across a page boundary reads
/// back as one paragraph. The writers give one paragraph with its text once,
/// and no page break.
#[test]
fn a_paragraph_threaded_across_pages_is_written_once_and_unbroken() {
    let doc = read_doclang(
        r#"<doclang>
  <text>
    <thread thread_id="1"/>
    <location value="10"/><location value="10"/><location value="400"/><location value="50"/>
    <content>This paragraph starts on page one and </content>
  </text>
  <page_break/>
  <text>
    <thread thread_id="1"/>
    <location value="10"/><location value="10"/><location value="400"/><location value="50"/>
    continues on page two.
  </text>
</doclang>"#,
    );
    let whole = "This paragraph starts on page one and continues on page two.";
    assert_eq!(text_nodes(&doc)[0], Node::Paragraph { text: whole.into() });

    let (back, out) = odt_trip(&doc);
    let content = package_part(&out.bytes, "content.xml");
    assert_eq!(content.matches("page one").count(), 1, "{content}");
    assert_eq!(content.matches("page two").count(), 1, "{content}");
    assert!(
        !content.contains(r#"text:style-name="Pbreak""#),
        "{content}"
    );
    assert_eq!(back.nodes(), [Node::Paragraph { text: whole.into() }]);

    let (back, out) = docx_trip(&doc);
    let body = package_part(&out.bytes, "word/document.xml");
    assert_eq!(body.matches("<w:p>").count(), 1, "{body}");
    assert!(!body.contains(r#"w:type="page""#), "{body}");
    assert_eq!(back.nodes(), [Node::Paragraph { text: whole.into() }]);

    let out = odp::write(&doc).expect("the package writes");
    let content = package_part(&out.bytes, "content.xml");
    assert_eq!(content.matches("<draw:page ").count(), 1, "{content}");
    assert_eq!(content.matches(whole).count(), 1, "{content}");
}

/// A document read from docling's own JSON, which has what the node list
/// cannot say: which furniture is a header, and what a comment is about. The
/// comment is on the numbered ones of its two paragraphs.
fn with_a_margin(commented: &[usize]) -> DoclingDocument {
    read_json(margin_json(commented))
}

fn margin_json(commented: &[usize]) -> String {
    let text = |n: usize, parent: &str, layer: &str, text: &str, more: &str| {
        format!(
            r##"{{"self_ref":"#/texts/{n}","parent":{{"$ref":"{parent}"}},"children":[],"content_layer":"{layer}","label":"text","prov":[],"orig":"{text}","text":"{text}"{more}}}"##
        )
    };
    let group = |n: usize, layer: &str, label: &str, name: &str, child: usize| {
        format!(
            r##"{{"self_ref":"#/groups/{n}","parent":{{"$ref":"#/body"}},"children":[{{"$ref":"#/texts/{child}"}}],"content_layer":"{layer}","name":"{name}","label":"{label}"}}"##
        )
    };
    let on = |n: usize| match commented.contains(&n) {
        true => r##","comments":[{"$ref":"#/groups/2"}]"##,
        false => "",
    };
    format!(
        r##"{{"schema_name":"DoclingDocument","version":"1.12.0","name":"t","furniture":{{"self_ref":"#/furniture","children":[],"content_layer":"furniture","name":"_root_","label":"unspecified"}},"body":{{"self_ref":"#/body","children":[{{"$ref":"#/texts/0"}},{{"$ref":"#/texts/1"}},{{"$ref":"#/groups/0"}},{{"$ref":"#/groups/1"}},{{"$ref":"#/groups/2"}}],"content_layer":"body","name":"_root_","label":"unspecified"}},"groups":[{},{},{}],"texts":[{},{},{},{},{}],"pictures":[],"tables":[],"key_value_items":[],"form_items":[],"pages":{{}}}}"##,
        group(0, "furniture", "section", "page header", 2),
        group(1, "furniture", "section", "page footer", 3),
        group(2, "notes", "comment_section", "comment-0", 4),
        text(0, "#/body", "body", "Same words", on(0)),
        text(1, "#/body", "body", "Same words", on(1)),
        text(2, "#/groups/0", "furniture", "Running head", ""),
        text(3, "#/groups/1", "furniture", "Running foot", ""),
        text(
            4,
            "#/groups/2",
            "notes",
            "[author: Ann B (AB), time: 2026-01-15T12:00:00Z]: Why & how?",
            ""
        ),
    )
}

fn read_json(json: String) -> DoclingDocument {
    DocumentConverter::new()
        .convert(SourceDocument::from_bytes(
            "t.json",
            InputFormat::JsonDocling,
            json.into_bytes(),
        ))
        .expect("docling reads its JSON")
        .document
}

#[test]
fn a_header_a_footer_and_a_comment_come_back_where_they_were() {
    let doc = with_a_margin(&[1]);
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        let tree = back.item_tree().expect("a tree");
        let text = |id: usize| match &tree.items[id].kind {
            docling_core::tree::TreeKind::Text { text, .. } => text.as_str(),
            other => panic!("{other:?}"),
        };
        let named = |wanted: &str| {
            let part = tree.items.iter().find(|i| {
                matches!(&i.kind, docling_core::tree::TreeKind::Group { name, .. } if name == wanted)
            });
            text(part.expect(wanted).children[0])
        };
        assert_eq!(named("page header"), "Running head", "{target:?}");
        assert_eq!(named("page footer"), "Running foot", "{target:?}");
        let commented: Vec<&docling_core::tree::TreeItem> = tree
            .items
            .iter()
            .filter(|i| !i.comments.is_empty())
            .collect();
        assert_eq!(commented.len(), 1, "{target:?}");
        let mut second = tree.items.iter().filter(|i| {
            matches!(&i.kind, docling_core::tree::TreeKind::Text { text, .. } if text == "Same words")
        });
        assert!(
            std::ptr::eq(second.next_back().unwrap(), commented[0]),
            "{target:?}"
        );
        let note = text(tree.items[commented[0].comments[0]].children[0]);
        assert!(
            note.starts_with("[author: Ann B (AB), time: 2026-01-15T12:00:00"),
            "{note}"
        );
        assert!(note.ends_with("]: Why & how?"), "{note}");
        assert_fixed_point_for(target, &back);
    }
}

/// docling's JSON has a header and a footer in its item tree and not in the
/// node list, so the walk over the nodes never meets them.
#[test]
fn a_slide_and_a_sheet_report_the_header_and_the_footer() {
    let doc = with_a_margin(&[1]);
    for target in [Target::Odp, Target::Ods, Target::Xlsx, Target::Pptx] {
        let (_, out) = trip(target, &doc);
        let warnings: Vec<String> = out.warnings.iter().map(ToString::to_string).collect();
        for expected in [
            "page_header: dropped, on the furniture layer",
            "page_footer: dropped, on the furniture layer",
        ] {
            let count = warnings.iter().filter(|w| *w == expected).count();
            assert_eq!(count, 1, "{target:?} {expected}: {warnings:?}");
        }
    }
}

/// ODT and DOCX have one header and one footer; the source here has two
/// headers.
#[test]
fn a_second_header_is_reported() {
    let doc = read_json(margin_json(&[]).replace(
        r##""parent":{"$ref":"#/body"},"children":[{"$ref":"#/texts/4"}],"content_layer":"notes","name":"comment-0","label":"comment_section""##,
        r##""parent":{"$ref":"#/body"},"children":[{"$ref":"#/texts/4"}],"content_layer":"furniture","name":"page header","label":"section""##,
    ));
    for target in [Target::Odt, Target::Docx] {
        let (_, out) = trip(target, &doc);
        let warnings: Vec<String> = out.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(
            warnings,
            ["page_header: dropped, on the furniture layer"],
            "{target:?}"
        );
    }
}

/// docling returns a comment on an item as a node after it.
#[test]
fn a_list_goes_on_past_a_comment_on_an_item() {
    let mut doc = DoclingDocument::new("t");
    doc.push(numbered(1, true, None, "one"));
    doc.push(Node::Furniture {
        layer: docling_core::ContentLayer::Notes,
        inner: Box::new(Node::Paragraph {
            text: "[author: Ann B (AB)]: Why?".into(),
        }),
    });
    doc.push(numbered(2, false, None, "two"));
    for target in [Target::Odt, Target::Docx] {
        let (back, _) = trip(target, &doc);
        let starts: Vec<bool> = text_nodes(&back)
            .iter()
            .filter_map(|node| match node {
                Node::ListItem { first_in_list, .. } => Some(*first_in_list),
                _ => None,
            })
            .collect();
        assert_eq!(starts, [true, false], "{target:?}");
    }
}

/// docling's tree has the comment on the item and the text in the runs under
/// it.
#[test]
fn a_comment_on_an_item_with_formatting_stays_on_it() {
    let mut json: serde_json::Value = serde_json::from_str(&margin_json(&[])).expect("JSON");
    let refer = |to: &str| serde_json::json!({ "$ref": to });
    let text = |n: usize, parent: &str, label: &str, text: &str| {
        serde_json::json!({
            "self_ref": format!("#/texts/{n}"), "parent": refer(parent), "children": [],
            "content_layer": "body", "label": label, "prov": [], "orig": text, "text": text,
        })
    };
    let group = |n: usize, parent: &str, label: &str, children: Vec<serde_json::Value>| {
        serde_json::json!({
            "self_ref": format!("#/groups/{n}"), "parent": refer(parent), "children": children,
            "content_layer": "body", "name": label, "label": label,
        })
    };
    let mut item = text(5, "#/groups/3", "list_item", "");
    item["enumerated"] = false.into();
    item["marker"] = "-".into();
    item["children"] = vec![refer("#/groups/4")].into();
    item["comments"] = vec![refer("#/groups/2")].into();
    let mut bold = text(7, "#/groups/4", "text", "bold");
    bold["formatting"] = serde_json::json!({
        "bold": true, "italic": false, "underline": false, "strikethrough": false,
        "script": "baseline",
    });
    let texts = json["texts"].as_array_mut().expect("texts");
    texts.extend([item, text(6, "#/groups/4", "text", "an item in"), bold]);
    let groups = json["groups"].as_array_mut().expect("groups");
    groups.push(group(3, "#/body", "list", vec![refer("#/texts/5")]));
    let runs = vec![refer("#/texts/6"), refer("#/texts/7")];
    groups.push(group(4, "#/texts/5", "inline", runs));
    let body = json["body"]["children"].as_array_mut().expect("children");
    body.insert(0, refer("#/groups/3"));
    let doc = read_json(json.to_string());
    let odt = package_part(&odt_trip(&doc).1.bytes, "content.xml");
    let item = &odt[odt.find("<text:list-item>").expect("an item")..];
    let item = &item[..item.find("</text:list-item>").expect("its end")];
    assert!(item.contains("<office:annotation>"), "{odt}");
}

/// Excel's 31 characters can end after a space, which a reader trims.
#[test]
fn a_shortened_sheet_name_does_not_end_in_a_space() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        rows: vec![vec!["a".into()]],
        caption: Some("Table 1 Multi-run caption text and more".into()),
        ..Default::default()
    }));
    let out = trip(Target::Xlsx, &doc).1;
    let workbook = package_part(&out.bytes, "xl/workbook.xml");
    assert!(
        workbook.contains(r#"name="Table 1 Multi-run caption text""#),
        "{workbook}"
    );
}

fn item(ordered: bool, number: u64, first_in_list: bool, level: u8, text: &str) -> Node {
    Node::ListItem {
        anchors: Vec::new(),
        ordered,
        number,
        first_in_list,
        text: text.into(),
        level,
        marker: None,
        location: None,
        dclx: None,
        split: None,
        href: None,
        layer: None,
    }
}

fn numbered(number: u64, first_in_list: bool, marker: Option<&str>, text: &str) -> Node {
    Node::ListItem {
        anchors: Vec::new(),
        ordered: marker.is_none(),
        number,
        first_in_list,
        text: marker.map_or(text.to_string(), |m| format!("{m} {text}")),
        level: 0,
        marker: None,
        location: None,
        dclx: marker.map(|m| docling_core::ListItemDclx {
            ordered: true,
            marker: Some(m.into()),
            text: text.into(),
            runs: Vec::new(),
        }),
        split: None,
        href: None,
        layer: None,
    }
}

fn assert_shown(name: &str, doc: &DoclingDocument, expected: &[&str]) {
    for target in [Target::Odt, Target::Docx] {
        let (back, out) = trip(target, doc);
        assert_fixed_point_for(target, &back);
        if let Some(lines) = shown(&format!("{name}.{target}"), &out.bytes) {
            assert_eq!(lines, expected, "{target:?}");
        }
    }
}

/// The reader counts per list whatever an application shows, so the numbers
/// are read from LibreOffice.
#[test]
fn each_numbered_list_starts_at_its_own_number() {
    let mut doc = DoclingDocument::new("t");
    for (number, first, text) in [(1, true, "one"), (2, false, "two")] {
        doc.push(numbered(number, first, None, text));
    }
    doc.push(Node::Paragraph {
        text: "Between.".into(),
    });
    for (number, first, text) in [(1, true, "one again"), (2, false, "two again")] {
        doc.push(numbered(number, first, None, text));
    }
    doc.push(numbered(5, true, None, "five"));
    assert_shown(
        "restart",
        &doc,
        &[
            "1. one",
            "2. two",
            "Between.",
            "1. one again",
            "2. two again",
            "5. five",
        ],
    );
}

/// A nested list has its own kind and its own count, whatever the lists before
/// it had at that depth.
#[test]
fn a_nested_list_shows_its_own_markers() {
    let mut doc = DoclingDocument::new("t");
    for node in [
        item(false, 1, true, 0, "bullet"),
        item(false, 1, true, 1, "bullet under it"),
        item(true, 1, true, 0, "one"),
        item(true, 1, true, 1, "first under one"),
        item(true, 2, false, 1, "second under one"),
        item(true, 1, true, 1, "a list after it"),
        item(true, 2, false, 0, "two"),
        item(false, 1, true, 1, "bullet under two"),
        item(true, 1, true, 2, "number under a bullet"),
        item(true, 3, false, 0, "three"),
        item(true, 4, true, 1, "a nested four"),
    ] {
        doc.push(node);
    }
    for (target, nested) in [
        (Target::Odt, ["1.1.", "1.2.", "1.1.", "3.4."]),
        (Target::Docx, ["1.", "2.", "1.", "4."]),
    ] {
        let (_, out) = trip(target, &doc);
        let Some(lines) = shown(&format!("nested.{target}"), &out.bytes) else {
            continue;
        };
        let expected = [
            "• bullet".to_string(),
            "◦ bullet under it".to_string(),
            "1. one".to_string(),
            format!("{} first under one", nested[0]),
            format!("{} second under one", nested[1]),
            format!("{} a list after it", nested[2]),
            "2. two".to_string(),
            "◦ bullet under two".to_string(),
            "1. number under a bullet".to_string(),
            "3. three".to_string(),
            format!("{} a nested four", nested[3]),
        ];
        assert_eq!(lines, expected, "{target:?}");
    }
}

/// docling numbers every item 1 when the marker is a letter or a roman
/// numeral, and the marker alone tells one list from the next.
#[test]
fn a_list_with_letters_for_markers_is_one_list() {
    let mut doc = DoclingDocument::new("t");
    for (first, marker, text) in [
        (true, "i.", "one"),
        (false, "ii.", "two"),
        (false, "iii.", "three"),
        (false, "i.", "one again"),
        (false, "ii.", "two again"),
        (true, "2.3.", "a decimal"),
        (false, "2.4.", "the next"),
    ] {
        doc.push(numbered(1, first, Some(marker), text));
    }
    let mut full_width = DoclingDocument::new("t");
    for (first, marker, text) in [(true, "\u{ff11}.", "one"), (false, "\u{ff12}.", "two")] {
        let mut node = numbered(1, first, None, text);
        if let Node::ListItem { marker: own, .. } = &mut node {
            *own = Some(marker.into());
        }
        full_width.push(node);
    }
    assert_shown("full-width", &full_width, &["1. one", "2. two"]);
    assert_shown(
        "letters",
        &doc,
        &[
            "1. one",
            "2. two",
            "3. three",
            "1. one again",
            "2. two again",
            "3. a decimal",
            "4. the next",
        ],
    );
}

/// One comment over two paragraphs is one comment in the package, from the
/// first to the last. The ODF reader takes a comment to be where it starts.
#[test]
fn a_comment_over_several_paragraphs_is_written_once() {
    let doc = with_a_margin(&[0, 1]);
    for (target, name, written, start, end, anchors) in [
        (
            Target::Odt,
            "content.xml",
            "<office:annotation ",
            "<office:annotation office:name=\"comment0\">",
            "<office:annotation-end office:name=\"comment0\"/>",
            1,
        ),
        (
            Target::Docx,
            "word/document.xml",
            "<w:commentReference ",
            "<w:commentRangeStart w:id=\"0\"/>",
            "<w:commentRangeEnd w:id=\"0\"/>",
            2,
        ),
    ] {
        let (back, out) = trip(target, &doc);
        assert!(out.warnings.is_empty(), "{target:?}: {:?}", out.warnings);
        let body = package_part(&out.bytes, name);
        assert_eq!(body.matches(written).count(), 1, "{body}");
        let at = |what: &str| body.find(what).expect(what);
        let first = at("Same words");
        let last = body.rfind("Same words").unwrap();
        assert!(
            at(start) < first && first < last && last < at(end),
            "{body}"
        );
        let tree = back.item_tree().expect("a tree");
        let sections = tree.items.iter().filter(|i| {
            matches!(&i.kind, docling_core::tree::TreeKind::Group { label, .. } if label == "comment_section")
        });
        assert_eq!(sections.count(), 1, "{target:?}");
        let commented = tree.items.iter().filter(|i| !i.comments.is_empty());
        assert_eq!(commented.count(), anchors, "{target:?}");
        assert_fixed_point_for(target, &back);
    }
}

/// docling's readers trim the runs beside an inline formula, and only their
/// Markdown says where a space goes.
#[test]
fn an_inline_formula_keeps_the_spaces_around_it() {
    let run = |text: &str, formula| docling_core::InlineRun {
        text: text.into(),
        formula,
        ..Default::default()
    };
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::InlineGroup {
        unwrapped: false,
        runs: vec![
            run("Energy", false),
            run("E_{k}=m", true),
            run("here is", false),
            run("x", true),
            run(".", false),
        ],
        md_text: "Energy $E_{k}=m$ here is $x$.".into(),
    });
    for target in [Target::Odt, Target::Docx, Target::Odp] {
        let (back, _) = trip(target, &doc);
        let markdown = back.export_to_markdown().replace('\\', "");
        assert!(
            markdown.contains("Energy E_{k}=m here is x."),
            "{target:?}: {markdown}"
        );
    }
}

#[test]
fn a_cell_with_a_picture_and_text_keeps_its_text_on_a_slide() {
    let mut doc = DoclingDocument::new("t");
    let mut table = docling_core::Table {
        cell_anchors: Vec::new(),
        rows: vec![vec!["<!-- image -->\n\n Note".into(), "Meaning".into()]],
        location: None,
        structure: None,
        cell_blocks: None,
        caption: None,
        caption_parent: docling_core::CaptionParent::Body,
        caption_location: None,
        cells: None,
        footnotes: Vec::new(),
        document_index: false,
        footnotes_as_runs: false,
        exact_cell_boxes: None,
    };
    table.cell_blocks = Some(vec![vec![
        vec![Node::Group {
            label: "unspecified".into(),
            name: Some("rich_cell".into()),
            layer: None,
            children: vec![
                Node::Picture {
                    caption: None,
                    caption_href: None,
                    image: None,
                    classification: None,
                    description: None,
                    caption_parent: docling_core::CaptionParent::Body,
                    caption_location: None,
                },
                Node::Paragraph {
                    text: "Note".into(),
                },
            ],
        }],
        Vec::new(),
    ]]);
    let without_blocks = docling_core::Table {
        cell_blocks: None,
        ..table.clone()
    };
    doc.push(Node::Table(table));
    let (back, out) = trip(Target::Odp, &doc);
    assert!(back.export_to_markdown().contains("Note"));
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);

    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(without_blocks));
    for target in [Target::Odt, Target::Docx, Target::Odp] {
        let (back, _) = trip(target, &doc);
        let markdown = back.export_to_markdown();
        assert!(markdown.contains("Note"), "{target:?}: {markdown}");
        assert!(!markdown.contains("image"), "{target:?}: {markdown}");
    }
}

/// docling puts a space of its own between every two runs it reads from a
/// PPTX, and the package has only the document's.
#[test]
fn text_from_a_pptx_keeps_its_own_spaces() {
    let line = "Adapted to [dredging](https://x.org/)-type jobs, **bold**, and *it*alic end.";
    let plain = "Adapted to dredging-type jobs, bold, and italic end.";
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph(line);
    doc.push(list_item(false, 0, true, 0, line));
    let (deck, _) = trip(Target::Pptx, &doc);
    let (again, _) = trip(Target::Pptx, &deck);
    for deck in [deck, again] {
        for target in [Target::Docx, Target::Odt, Target::Odp] {
            let (back, _) = trip(target, &deck);
            let markdown = back.export_to_markdown();
            assert_eq!(markdown.matches(line).count(), 2, "{target:?}: {markdown}");
        }
        let slide = package_part(&pptx::write(&deck).unwrap().bytes, "ppt/slides/slide1.xml");
        let text: String = slide
            .split("<a:t>")
            .skip(1)
            .map(|rest| rest.split("</a:t>").next().unwrap())
            .collect();
        assert_eq!(text, plain.repeat(2));
    }
}

/// docling puts a slide's `PageInfo` after a formatted paragraph at its top,
/// because that paragraph has no place on the slide.
#[test]
fn a_slide_that_starts_with_formatted_text_keeps_it() {
    let mut doc = DoclingDocument::new("t");
    for word in ["one", "two", "three"] {
        if word != "one" {
            doc.push(Node::PageBreak);
        }
        doc.add_paragraph(format!("The **{word}** text"));
        doc.add_paragraph(format!("Plain {word}"));
    }
    let (mut back, _) = trip(Target::Pptx, &doc);
    for _ in 0..2 {
        let out = pptx::write(&back).unwrap();
        for (number, word) in ["one", "two", "three"].iter().enumerate() {
            let slide = package_part(&out.bytes, &format!("ppt/slides/slide{}.xml", number + 1));
            assert!(
                slide.contains(&format!("<a:t>{word}</a:t>")),
                "{word}: {slide}"
            );
            assert!(slide.contains(&format!("Plain {word}")), "{word}: {slide}");
        }
        back = trip(Target::Pptx, &back).0;
    }
}

/// Word cuts a bookmark's name to 40 characters when it opens a document, and
/// a link to the whole name then goes nowhere.
#[test]
fn a_bookmark_has_a_name_word_keeps() {
    let long = "A heading with a good many more words in it than forty characters";
    let id = docling_core::pandoc::auto_identifier(long);
    let mut doc = DoclingDocument::new("t");
    doc.add_paragraph(format!("[one](#{id}) and [two](#{id}-1)"));
    doc.add_heading(2, long);
    doc.add_heading(2, long);
    doc.add_heading(2, "Short");
    let (back, out) = docx_trip(&doc);
    assert_fixed_point_for(Target::Docx, &back);
    let xml = package_part(&out.bytes, "word/document.xml");
    let all = |attribute: &str| -> Vec<String> {
        xml.split(attribute)
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap().to_string())
            .collect()
    };
    let names = all("<w:bookmarkStart w:id=\"0\" w:name=\"")
        .into_iter()
        .chain(all("<w:bookmarkStart w:id=\"1\" w:name=\""))
        .collect::<Vec<_>>();
    assert_eq!(all("w:anchor=\""), names);
    assert_ne!(names[0], names[1]);
    assert!(
        names.iter().all(|name| name.chars().count() <= 40),
        "{names:?}"
    );
    assert!(xml.contains("w:name=\"short\""));
}

/// A paragraph has its formulas as runs; a list item and a table cell have
/// them as `$...$`, which a price can look like too.
#[test]
fn a_formula_in_an_item_or_a_cell_has_no_dollar_signs() {
    let source = SourceDocument::from_bytes(
        "t.md",
        InputFormat::Md,
        b"- area $A_i = b*c*d$ here\n- from $5 to $6 each\n\n| a | b |\n|---|---|\n| $A_i = b*c*d$ | $7 |\n"
            .to_vec(),
    );
    let doc = DocumentConverter::new()
        .convert(source)
        .expect("docling reads Markdown")
        .document;
    for target in [Target::Odt, Target::Docx, Target::Odp] {
        let (back, _) = trip(target, &doc);
        let text = back.export_to_markdown().replace('\\', "");
        assert!(text.contains("area A_i = b*c*d here"), "{target:?}: {text}");
        assert!(text.contains("from $5 to $6 each"), "{target:?}: {text}");
        assert!(text.contains("| A_i = b*c*d"), "{target:?}: {text}");
        assert!(text.contains("| $7"), "{target:?}: {text}");
    }
}

#[test]
fn odp_lists_keep_their_numbers_and_their_nesting() {
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "Lists");
    for node in [
        item(true, 3, true, 0, "three"),
        item(true, 4, false, 0, "four"),
        item(false, 1, true, 1, "under four"),
        item(true, 1, true, 0, "one"),
    ] {
        doc.push(node);
    }
    doc.add_paragraph("Between.");
    doc.push(item(true, 1, true, 0, "one again"));
    doc.push(item(true, 7, true, 0, "seven"));
    let (back, out) = trip(Target::Odp, &doc);
    assert_fixed_point_for(Target::Odp, &back);
    let markdown = back.export_to_markdown();
    for line in [
        "3. three",
        "4. four",
        "- under four",
        "1. one",
        "1. one again",
    ] {
        assert!(markdown.contains(line), "{line}: {markdown}");
    }
    let Some(pdf) = converted("lists.odp", &out.bytes, "pdf", "pdf") else {
        return;
    };
    let Some(lines) = pdf_lines(&pdf) else {
        return;
    };
    let expected = [
        "Lists",
        "3. three",
        "4. four",
        "\u{25e6} under four",
        "1. one",
        "Between.",
        "1. one again",
        "7. seven",
    ];
    assert_eq!(lines, expected);
}

/// Both are as wide as the page allows on their own, and a cell shows only
/// what fits in it.
#[test]
fn a_table_and_a_picture_in_a_cell_are_no_wider_than_the_cell() {
    let row = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let inner = docling_core::Table {
        rows: vec![row(&["Alpha", "Beta", "Gamma"]), row(&["a", "b", "c"])],
        ..Default::default()
    };
    let picture = Node::Picture {
        caption: None,
        caption_href: None,
        image: Some(docling_core::PictureImage {
            mimetype: "image/png".into(),
            width: 16,
            height: 12,
            data: PNG.to_vec(),
            dpi: 96,
            display_size: Some([6.0, 4.5]),
        }),
        classification: None,
        caption_parent: CaptionParent::Body,
        caption_location: None,
        description: None,
    };
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(docling_core::Table {
        rows: vec![row(&["one", "two"]), row(&["", ""])],
        cell_blocks: Some(vec![
            vec![Vec::new(), Vec::new()],
            vec![vec![Node::Table(inner)], vec![picture]],
        ]),
        ..Default::default()
    }));
    let docx = docx_trip(&doc).1;
    let xml = package_part(&docx.bytes, "word/document.xml");
    let numbers = |xml: &str, before: &str| -> Vec<f64> {
        xml.split(before)
            .skip(1)
            .map(|rest| {
                rest.split(|c: char| !c.is_ascii_digit() && c != '.')
                    .next()
                    .unwrap()
            })
            .map(|number| number.parse().unwrap())
            .collect()
    };
    let columns = numbers(&xml, "<w:gridCol w:w=\"");
    assert_eq!(columns.len(), 5);
    assert!(
        columns[2..].iter().sum::<f64>() <= columns[0],
        "{columns:?}"
    );
    let emu_per_twip = 635.0;
    let width = numbers(&xml, "<wp:extent cx=\"")[0];
    assert!(width <= columns[1] * emu_per_twip, "{width}");
    let odt = odt_trip(&doc).1;
    let xml = package_part(&odt.bytes, "content.xml");
    let columns = numbers(&xml, "style:column-width=\"");
    let width = numbers(&xml, "svg:width=\"")[0];
    assert!(width <= columns[1], "{width}: {columns:?}");
}

#[test]
fn a_cell_of_a_sheet_has_no_markdown_in_it() {
    let source = SourceDocument::from_bytes(
        "t.md",
        InputFormat::Md,
        b"| **bold** and `code` | $x_i$ |\n|---|---|\n| *it* & <b | [text](https://e.org/a) |\n| 2 \\* 3 | $7 |\n"
            .to_vec(),
    );
    let doc = DocumentConverter::new()
        .convert(source)
        .expect("docling reads Markdown")
        .document;
    for target in [Target::Ods, Target::Xlsx] {
        let (back, out) = trip(target, &doc);
        assert_fixed_point_for(target, &back);
        let part = match target {
            Target::Ods => "content.xml",
            _ => "xl/worksheets/sheet1.xml",
        };
        let xml = package_part(&out.bytes, part);
        for text in [
            ">bold and code<",
            ">x_i<",
            ">it &amp; &lt;b<",
            ">text (https://e.org/a)<",
            ">2 * 3<",
            ">$7<",
        ] {
            assert!(xml.contains(text), "{target:?} {text}: {xml}");
        }
    }
}

#[test]
fn odp_code_keeps_its_indentation() {
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Code {
        text: "if x:\n    y  = 1\n\treturn".into(),
        language: None,
        pretty: None,
        orig: None,
    });
    let (_, out) = trip(Target::Odp, &doc);
    let xml = package_part(&out.bytes, "content.xml");
    assert!(
        xml.contains("><text:s text:c=\"4\"/>y <text:s text:c=\"1\"/>= 1<"),
        "{xml}"
    );
    assert!(xml.contains("><text:tab/>return<"));
}

#[test]
fn text_on_a_slide_keeps_its_formatting() {
    let run = |text: &str| InlineRun {
        text: text.into(),
        ..InlineRun::default()
    };
    let runs = vec![
        run("plain "),
        InlineRun {
            bold: true,
            ..run("bold")
        },
        run(" and "),
        InlineRun {
            italic: true,
            strike: true,
            ..run("struck italic")
        },
        run(" and "),
        InlineRun {
            underline: true,
            ..run("underlined")
        },
        run(" x"),
        InlineRun {
            script: Script::Super,
            ..run("2")
        },
        run(" H"),
        InlineRun {
            script: Script::Sub,
            ..run("2")
        },
    ];
    let mut doc = DoclingDocument::new("t");
    doc.add_heading(1, "An *italic* title");
    doc.push(Node::InlineGroup {
        unwrapped: false,
        md_text: "plain **bold** and *~~struck italic~~* and underlined x2 H2".into(),
        runs: runs.clone(),
    });
    doc.push(Node::Table(docling_core::Table {
        rows: vec![vec!["Name".into(), "a **bold** cell".into()]],
        ..Default::default()
    }));
    let (back, _) = trip(Target::Odp, &doc);
    assert_fixed_point_for(Target::Odp, &back);
    let markdown = back.export_to_markdown();
    for expected in ["# An *italic* title", "**a bold cell**"] {
        assert!(markdown.contains(expected), "{expected}: {markdown}");
    }
    let nodes = text_nodes(&back);
    let returned = nodes.iter().find_map(|node| match node {
        Node::InlineGroup { runs, .. } => Some(runs),
        _ => None,
    });
    let formats = |runs: &[InlineRun]| -> Vec<(String, [bool; 4], Script)> {
        runs.iter()
            .map(|r| {
                let format = [r.bold, r.italic, r.underline, r.strike];
                (r.text.trim().to_string(), format, r.script)
            })
            .collect()
    };
    assert_eq!(formats(returned.expect("runs")), formats(&runs));
}

/// Every column of these would be too narrow for its longest word at the same
/// width as the others.
#[test]
fn a_table_column_has_room_for_its_longest_word() {
    let mut row = vec![String::from("Integration")];
    row.extend((1..12).map(|n| n.to_string()));
    let narrow = docling_core::Table {
        rows: vec![row],
        ..Default::default()
    };
    let row = |cells: [&str; 5]| cells.map(String::from).to_vec();
    let inner = docling_core::Table {
        rows: vec![row(["Configuration", "1", "2", "3", "4"])],
        ..Default::default()
    };
    let outer = docling_core::Table {
        rows: vec![vec![String::from("Beside"), String::new()]],
        cell_blocks: Some(vec![vec![Vec::new(), vec![Node::Table(inner)]]]),
        ..Default::default()
    };
    let mut doc = DoclingDocument::new("t");
    doc.push(Node::Table(narrow));
    doc.add_paragraph("Between.");
    doc.push(Node::Table(outer));
    for target in [Target::Odt, Target::Docx] {
        let (_, out) = trip(target, &doc);
        let Some(pdf) = converted(&format!("columns.{target}"), &out.bytes, "pdf", "pdf") else {
            return;
        };
        let Some(lines) = pdf_lines(&pdf) else {
            return;
        };
        for word in ["Integration", "Configuration"] {
            let whole = lines.iter().any(|l| l.split(' ').any(|w| w == word));
            assert!(whole, "{target:?} {word}: {lines:?}");
        }
    }
}
