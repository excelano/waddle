//! The parts of a PPTX package around its slides. PowerPoint opens no
//! presentation without a master, a layout and a theme, so there is one of
//! each, and every slide has the one layout.
//!
//! Author: David M. Anderson
//! Built with AI assistance (Claude, Anthropic)

use super::{Media, Rel};
use crate::slides::Size;
use crate::xml;

const THEME: &str = include_str!("theme.xml");

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The XML declaration, and the namespaces of a part with shapes.
macro_rules! part_head {
    ($root:literal) => {
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:",
            $root,
            r#" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#
        )
    };
}

/// What comes before the shapes of every shape tree.
const TREE_HEAD: &str = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
"#;
const TREE_TAIL: &str = "</p:spTree></p:cSld>";

/// A title that is as wide as the slides' own, at PowerPoint's own size. Each
/// slide places its own.
const TITLE: &str = r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="348343"/><a:ext cx="7924800" cy="609600"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr lIns="0" tIns="0" rIns="0" bIns="0" anchor="t"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Title</a:t></a:r></a:p></p:txBody></p:sp>
"#;

/// The names and the text of the parts that are the same in every package.
pub(super) fn fixed() -> Vec<(String, String)> {
    let master = format!(
        "{}>{}{TITLE}{TREE_TAIL}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles></p:sldMaster>\n",
        part_head!("sldMaster"),
        TREE_HEAD.replacen(
            "<p:cSld>",
            "<p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>",
            1
        ),
        level_one("mj", 2800, " b=\"1\""),
        level_one("mn", 1800, ""),
        level_one("mn", 1800, ""),
    );
    let layout = format!(
        "{} type=\"titleOnly\" preserve=\"1\">{}{TITLE}{TREE_TAIL}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>\n",
        part_head!("sldLayout"),
        TREE_HEAD.replacen("<p:cSld>", "<p:cSld name=\"Title Only\">", 1),
    );
    let part = |name: &str, text: String| (name.to_string(), text);
    vec![
        part(
            "_rels/.rels",
            relationships(&[("officeDocument", "ppt/presentation.xml".into())]),
        ),
        part("ppt/theme/theme1.xml", THEME.into()),
        part("ppt/slideMasters/slideMaster1.xml", master),
        part(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            relationships(&[
                ("slideLayout", "../slideLayouts/slideLayout1.xml".into()),
                ("theme", "../theme/theme1.xml".into()),
            ]),
        ),
        part("ppt/slideLayouts/slideLayout1.xml", layout),
        part(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            relationships(&[("slideMaster", "../slideMasters/slideMaster1.xml".into())]),
        ),
    ]
}

fn level_one(font: &str, size: u32, attributes: &str) -> String {
    format!(
        "<a:lvl1pPr algn=\"l\"><a:buNone/><a:defRPr sz=\"{size}\"{attributes}><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+{font}-lt\"/><a:ea typeface=\"+{font}-ea\"/><a:cs typeface=\"+{font}-cs\"/></a:defRPr></a:lvl1pPr>"
    )
}

pub(super) fn slide(shapes: &str) -> String {
    format!(
        "{}>{TREE_HEAD}{shapes}{TREE_TAIL}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>\n",
        part_head!("sld")
    )
}

pub(super) fn presentation(slides: usize, (width, height): Size) -> String {
    // A slide's id is 256 at the least, and its relationship comes after the
    // master's.
    let ids: String = (0..slides)
        .map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 256 + i, i + 2))
        .collect();
    let list = if slides == 0 {
        String::new()
    } else {
        format!("<p:sldIdLst>{ids}</p:sldIdLst>")
    };
    format!(
        "{}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>{list}<p:sldSz cx=\"{width:.0}\" cy=\"{height:.0}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>\n",
        part_head!("presentation")
    )
}

pub(super) fn presentation_rels(slides: usize) -> String {
    let mut rels = vec![("slideMaster", "slideMasters/slideMaster1.xml".to_string())];
    rels.extend((1..=slides).map(|n| ("slide", format!("slides/slide{n}.xml"))));
    rels.push(("theme", "theme/theme1.xml".into()));
    relationships(&rels)
}

/// The id of a slide's n-th relationship, after the one to its layout.
pub(super) fn rel_id(index: usize) -> String {
    format!("rId{}", index + 2)
}

pub(super) fn slide_rels(rels: &[Rel]) -> String {
    let mut all = vec![(
        "slideLayout",
        "../slideLayouts/slideLayout1.xml".to_string(),
    )];
    all.extend(rels.iter().map(|rel| match rel {
        Rel::Hyperlink(target) => ("hyperlink", target.clone()),
        Rel::Image(part) => ("image", part.replacen("ppt/", "../", 1)),
    }));
    relationships(&all)
}

/// A relationship part: `rId1` is the first. A link's target is outside the
/// package and every other one is inside it.
fn relationships(rels: &[(&str, String)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n",
    );
    for (i, (kind, target)) in rels.iter().enumerate() {
        let mode = if *kind == "hyperlink" {
            " TargetMode=\"External\""
        } else {
            ""
        };
        out.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"{RELATIONSHIPS}/{kind}\" Target=\"{}\"{mode}/>\n",
            i + 1,
            xml::attr(target)
        ));
    }
    out.push_str("</Relationships>\n");
    out
}

pub(super) fn content_types(slides: usize, media: &[Media]) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
"#,
    );
    let mut seen: Vec<&str> = Vec::new();
    for media in media {
        if !seen.contains(&media.extension) {
            seen.push(media.extension);
            out.push_str(&format!(
                "<Default Extension=\"{}\" ContentType=\"{}\"/>\n",
                media.extension,
                xml::attr(&media.media_type)
            ));
        }
    }
    let mut part = |name: &str, kind: &str| {
        out.push_str(&format!(
            "<Override PartName=\"/ppt/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.{kind}+xml\"/>\n"
        ));
    };
    part("presentation", "presentationml.presentation.main");
    part("slideMasters/slideMaster1", "presentationml.slideMaster");
    part("slideLayouts/slideLayout1", "presentationml.slideLayout");
    part("theme/theme1", "theme");
    for n in 1..=slides {
        part(&format!("slides/slide{n}"), "presentationml.slide");
    }
    out.push_str("</Types>\n");
    out
}
