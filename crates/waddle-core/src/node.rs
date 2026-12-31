//! Names for the model's node variants, for reports and diagnostics, and
//! where a document's written content ends.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use std::borrow::Borrow;

use docling_core::{Node, PictureImage};

/// The DocLang-style name of a node's variant: `heading`, `list_item`,
/// `page_break`. Wrappers name themselves, not what they wrap.
///
/// `Node` is `#[non_exhaustive]`, so a variant docling.rs adds does not fail
/// the build. The test below reads docling-core's own source and fails instead.
pub fn kind(node: &Node) -> &'static str {
    match node {
        Node::Heading { .. } => "heading",
        Node::Paragraph { .. } => "paragraph",
        Node::ListText { .. } => "list_text",
        Node::CheckboxItem { .. } => "checkbox_item",
        Node::ListItem { .. } => "list_item",
        Node::Code { .. } => "code",
        Node::Table(_) => "table",
        Node::Picture { .. } => "picture",
        Node::Formula { .. } => "formula",
        Node::Caption { .. } => "caption",
        Node::LabeledText { .. } => "labeled_text",
        Node::Chart { .. } => "chart",
        Node::Group { .. } => "group",
        Node::FieldRegion { .. } => "field_region",
        Node::KeyValueGraph { .. } => "key_value_graph",
        Node::InlineGroup { .. } => "inline_group",
        Node::Furniture { .. } => "furniture",
        Node::CommentSection { .. } => "comment_section",
        Node::Commented { .. } => "commented",
        Node::Track { .. } => "track",
        Node::TrackItem { .. } => "track_item",
        Node::Located { .. } => "located",
        Node::Prov { .. } => "prov",
        Node::ScriptText { .. } => "script_text",
        Node::PageFurniture { .. } => "page_furniture",
        Node::FurnitureText { .. } => "furniture_text",
        Node::PictureChildren(_) => "picture_children",
        Node::PageBreak => "page_break",
        Node::PageInfo { .. } => "page_info",
        Node::ProvContinuation { .. } => "prov_continuation",
        Node::Anchor { .. } => "anchor",
        Node::DoclangOnly(_) => "doclang_only",
        Node::TextDump(_) => "text_dump",
        _ => "unknown node",
    }
}

/// The index past the last node that writes anything: what follows it is
/// page breaks and page geometry. A page break there has nothing to start a
/// page for and would end the document on an empty page or slide; the DocLang
/// reader leaves one after a paragraph threaded across a page boundary.
pub fn content_end<N: Borrow<Node>>(nodes: &[N]) -> usize {
    nodes
        .iter()
        .rposition(|n| {
            !matches!(
                n.borrow(),
                Node::PageBreak | Node::PageInfo { .. } | Node::ProvContinuation { .. }
            )
        })
        .map_or(0, |i| i + 1)
}

/// What a track is written as before its cues, which is what docling's own
/// serializers write there: its caption as a paragraph, then its cover, a
/// slide video's poster frame, as a picture.
pub(crate) fn track_lead(caption: Option<&str>, cover: Option<&PictureImage>) -> Vec<Node> {
    let caption = caption.map(|text| Node::Paragraph { text: text.into() });
    let cover = cover.map(|image| Node::Picture {
        caption: None,
        caption_href: None,
        image: Some(image.clone()),
        classification: None,
        description: None,
        caption_parent: Default::default(),
        caption_location: None,
    });
    caption.into_iter().chain(cover).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every variant in docling-core's source is named in [`kind`]: the build
    /// cannot say so, because the enum is `#[non_exhaustive]`.
    #[test]
    fn every_variant_upstream_has_is_named() {
        let run = |command: &mut std::process::Command| {
            let out = command
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap()
        };
        // Offline, cargo has the crates of this platform and no other.
        let host = run(std::process::Command::new("rustc").args(["--print", "host-tuple"]));
        let metadata = run(std::process::Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--offline"])
            .args(["--filter-platform", host.trim()]));
        let manifest = metadata
            .split('"')
            .find(|s| s.contains("/docling-core-") && s.ends_with("/Cargo.toml"))
            .expect("docling-core among the dependencies");
        let model = std::path::Path::new(manifest).with_file_name("src/document.rs");
        let model = std::fs::read_to_string(model).unwrap();
        let (_, body) = model.split_once("pub enum Node {\n").unwrap();
        let (body, _) = body.split_once("\n}\n").unwrap();
        let variants: Vec<&str> = body
            .lines()
            .filter_map(|l| l.strip_prefix("    "))
            .filter(|l| l.starts_with(|c: char| c.is_ascii_uppercase()))
            .map(|l| l.split(|c: char| !c.is_alphanumeric()).next().unwrap())
            .collect();
        assert!(variants.len() > 30, "{variants:?}");
        let (named, _) = include_str!("node.rs")
            .split_once("=> \"unknown node\"")
            .unwrap();
        for variant in variants {
            let named_here = [" {", "(", " =>"]
                .iter()
                .any(|after| named.contains(&format!("Node::{variant}{after}")));
            assert!(
                named_here,
                "docling-core has a variant to decide: {variant}"
            );
        }
    }
    use docling_core::ContentLayer;

    #[test]
    fn names_follow_doclang() {
        assert_eq!(kind(&Node::PageBreak), "page_break");
        assert_eq!(
            kind(&Node::Heading {
                level: 1,
                text: "Title".into()
            }),
            "heading"
        );
    }

    #[test]
    fn content_ends_before_trailing_breaks_and_page_geometry() {
        let page = Node::PageInfo {
            page_no: 2,
            width: 1.0,
            height: 1.0,
        };
        let text = Node::Paragraph { text: "x".into() };
        let nodes = [
            Node::PageBreak,
            text,
            Node::PageBreak,
            page,
            Node::PageBreak,
        ];
        assert_eq!(content_end(&nodes), 2);
        assert_eq!(content_end(&[Node::PageBreak]), 0);
        assert_eq!(content_end::<Node>(&[]), 0);
    }

    /// `Group` carries `name` and `layer` from docling-core 1.36 on; building
    /// one with all four fields is what pins the floor of the dependency.
    #[test]
    fn group_has_its_1_36_fields() {
        let group = Node::Group {
            label: "sheet".into(),
            name: Some("Sheet1".into()),
            layer: Some(ContentLayer::Invisible),
            children: Vec::new(),
        };
        assert_eq!(kind(&group), "group");
    }
}
