//! The tags of components registered by ZK add-ons (`<viewer>`, `<entitypicker>`, the project's
//! own): coloured as classes, with hover documentation (the component, its class, its attributes)
//! and Ctrl+click to the component class when its source is in the project.
// shortcut: a text scan of tags and their attributes (no XML parser); attribute values containing
// `>` are handled through quotes, a `<` inside `<style>`/`<zscript>` is skipped.

use crate::addons::{self, Comp};
use crate::embedded;
use crate::java;
use crate::viewmodel::offset_of;
use openidea_plugin::hover::{Hover, HoverProvider};
use openidea_plugin::providers::Document;
use openidea_plugin::semantic_tokens::{SemanticToken, SemanticTokens, TokenKind};
use openidea_plugin::text::position;
use openidea_plugin::{Location, Position, Range};

pub struct Tag<'a> {
    pub name: &'a str,
    /// Byte range of the name.
    pub start: usize,
    pub end: usize,
    pub closing: bool,
    /// Byte offset just after the `>` of the tag, when it has one.
    pub tag_end: Option<usize>,
}

pub fn scan_tags(text: &str) -> Vec<Tag<'_>> {
    let skip = embedded::scan(text);
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let lt = at + i;
        at = lt + 1;
        if skip.iter().any(|(s, e, _)| lt >= *s && lt < *e) {
            continue;
        }
        let rest = &text[lt + 1..];
        if rest.starts_with("!--") {
            at = text[lt..].find("-->").map_or(text.len(), |e| lt + e + 3);
            continue;
        }
        if rest.starts_with("![CDATA[") {
            at = text[lt..].find("]]>").map_or(text.len(), |e| lt + e + 3);
            continue;
        }
        if rest.starts_with(['?', '!']) {
            continue;
        }
        let (closing, from) = if rest.starts_with('/') { (true, lt + 2) } else { (false, lt + 1) };
        let len = text[from..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))).unwrap_or(text.len() - from);
        if len == 0 {
            continue;
        }
        out.push(Tag { name: &text[from..from + len], start: from, end: from + len, closing, tag_end: embedded::tag_end(text, lt).map(|(e, _)| e) });
    }
    out
}

/// The attribute names of an open tag with their byte ranges: `(name, start, end)`.
fn attributes(text: &str, tag: &Tag<'_>) -> Vec<(String, usize, usize)> {
    let Some(end) = tag.tag_end else { return Vec::new() };
    let body = &text[tag.end..end];
    let mut out = Vec::new();
    let mut i = 0;
    let b = body.as_bytes();
    while i < b.len() {
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < b.len() && !(b[i] as char).is_whitespace() && !matches!(b[i], b'=' | b'/' | b'>') {
            i += 1;
        }
        if i > start {
            out.push((body[start..i].to_owned(), tag.end + start, tag.end + i));
        }
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && (b[i] as char).is_whitespace() {
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'"' | b'\'') {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
            }
        }
        i += 1;
    }
    out
}

fn range(text: &str, start: usize, end: usize) -> Range {
    Range::new(position(text, start), position(text, end))
}

impl SemanticTokens for crate::Dynamia {
    fn semantic_tokens(&mut self, doc: &Document) -> Vec<SemanticToken> {
        if doc.language != "zul" {
            return Vec::new();
        }
        let comps = addons::components(&doc.path);
        scan_tags(&doc.text)
            .into_iter()
            .filter(|t| comps.iter().any(|c| c.name == t.name))
            .map(|t| SemanticToken::new(range(&doc.text, t.start, t.end), TokenKind::Class))
            .collect()
    }
}

fn describe(c: &Comp) -> String {
    let mut md = format!("**<{}>** · {}\n\n`{}` behaves like `<{}>`", c.name, c.origin, c.class, c.base);
    if !c.doc.is_empty() {
        md.push_str(&format!("\n\n{}", c.doc));
    }
    if !c.attrs.is_empty() {
        md.push_str("\n\n**Attributes**\n");
        for a in c.attrs.iter().take(14) {
            md.push_str(&format!("\n- `{}` *{}*", a.name, a.ty));
        }
        if c.attrs.len() > 14 {
            md.push_str(&format!("\n- … and {} more", c.attrs.len() - 14));
        }
    }
    md
}

impl HoverProvider for crate::Dynamia {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        if matches!(doc.language.as_str(), "yaml" | "properties") && crate::props::is_app_config(&doc.path) {
            return crate::props::hover(doc, at);
        }
        if doc.language != "zul" {
            return None;
        }
        let offset = offset_of(&doc.text, at)?;
        let comps = addons::components(&doc.path);
        let tags = scan_tags(&doc.text);
        if let Some(t) = tags.iter().find(|t| offset >= t.start && offset <= t.end) {
            let c = comps.iter().find(|c| c.name == t.name)?;
            return Some(Hover::new(describe(c)).range(range(&doc.text, t.start, t.end)));
        }
        // An attribute of a component's open tag.
        let t = tags.iter().rev().find(|t| !t.closing && t.end <= offset && t.tag_end.is_none_or(|e| offset <= e))?;
        let c = comps.iter().find(|c| c.name == t.name)?;
        let (name, s, e) = attributes(&doc.text, t).into_iter().find(|(_, s, e)| offset >= *s && offset <= *e)?;
        let md = match c.attrs.iter().find(|a| a.name == name) {
            Some(a) => {
                let doc_line = if a.doc.is_empty() { String::new() } else { format!("\n\n{}", a.doc) };
                format!("**{}** · *{}*{doc_line}\n\nAttribute of `<{}>` (`{}`)", a.name, a.ty, c.name, c.class)
            }
            None => format!("**{name}**\n\nAttribute inherited from `<{}>`, which `<{}>` behaves like.", c.base, c.name),
        };
        Some(Hover::new(md).range(range(&doc.text, s, e)))
    }
}

/// Go to Definition on a component tag: its class, when the source is in the project.
pub fn definition(doc: &Document, at: Position) -> Vec<Location> {
    let Some(offset) = offset_of(&doc.text, at) else { return Vec::new() };
    let comps = addons::components(&doc.path);
    let tags = scan_tags(&doc.text);
    let Some(t) = tags.iter().find(|t| offset >= t.start && offset <= t.end) else { return Vec::new() };
    let Some(c) = comps.iter().find(|c| c.name == t.name) else { return Vec::new() };
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    java::clear_cache();
    java::locate_class(&project, &c.class).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dynamia;
    use openidea_plugin::mock::MockHost;

    fn doc(text: &str) -> Document {
        Document { path: "/project/src/main/resources/pages/a.zul".into(), language: "zul".into(), version: 1, text: text.into() }
    }

    const ZUL: &str = "<zk>\n  <window title=\"x\">\n    <viewer beanClass=\"a.Book\" descriptorId=\"d\"/>\n    <entitypicker/>\n  </viewer>\n  <style>viewer { }</style>\n</zk>";

    #[test]
    fn scans_tags_skipping_comments_and_embedded_code() {
        let t = scan_tags("<a><!-- <b> --><c/><zscript>if (x <d) {}</zscript><![CDATA[<e>]]></a>");
        assert_eq!(t.iter().map(|t| (t.name, t.closing)).collect::<Vec<_>>(), [("a", false), ("c", false), ("zscript", false), ("zscript", true), ("a", true)]);
    }

    #[test]
    fn component_tags_are_coloured_as_classes_but_standard_ones_are_not() {
        let _h = MockHost::install();
        let tokens = Dynamia::default().semantic_tokens(&doc(ZUL));
        let text: Vec<(u32, u32, u32)> = tokens.iter().map(|t| (t.range.start.line, t.range.start.character, t.range.end.character)).collect();
        // <viewer (open), <entitypicker, </viewer (close); `viewer` in the CSS is not a tag
        assert_eq!(text, [(2, 5, 11), (3, 5, 17), (4, 4, 10)]);
        assert!(tokens.iter().all(|t| t.kind == TokenKind::Class));
        assert!(Dynamia::default().semantic_tokens(&Document { language: "xml".into(), ..doc(ZUL) }).is_empty());
    }

    #[test]
    fn hover_describes_the_component_and_its_attributes() {
        let _h = MockHost::install();
        let mut d = Dynamia::default();
        let h = d.hover(&doc(ZUL), Position::new(2, 7)).unwrap();
        assert!(h.markdown.contains("<viewer>") && h.markdown.contains("tools.dynamia.zk.viewers.ui.Viewer") && h.markdown.contains("`beanClass`"), "{}", h.markdown);
        assert_eq!(h.range.unwrap().start, Position::new(2, 5));
        let a = d.hover(&doc(ZUL), Position::new(2, 14)).unwrap();
        assert!(a.markdown.starts_with("**beanClass** · *class*"), "{}", a.markdown);
        // an attribute of <div> that Viewer does not declare itself
        let viewer = addons::components("/project/a.zul").iter().find(|c| c.name == "viewer").cloned().unwrap();
        let inherited_name = *crate::zul::base_attributes("div").unwrap().iter().find(|n| !viewer.attrs.iter().any(|a| a.name == **n)).unwrap();
        let inherited = d.hover(&doc(&format!("<viewer {inherited_name}=\"1\"/>")), Position::new(0, 9)).unwrap();
        assert!(inherited.markdown.contains("inherited from `<div>`"), "{}", inherited.markdown);
        assert!(d.hover(&doc(ZUL), Position::new(1, 4)).is_none(), "<window> is a standard element");
        assert!(d.hover(&doc(ZUL), Position::new(1, 12)).is_none());
    }

    #[test]
    fn ctrl_click_on_a_tag_goes_to_its_class_when_the_source_is_here() {
        let h = MockHost::install();
        h.add_file(
            "platform/ui/zk/src/main/java/tools/dynamia/zk/viewers/ui/Viewer.java",
            "package tools.dynamia.zk.viewers.ui;\n\npublic class Viewer extends Div {\n}\n",
        );
        let found = definition(&doc(ZUL), Position::new(2, 7));
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("tools/dynamia/zk/viewers/ui/Viewer.java"));
        assert_eq!(found[0].range.start.line, 2);
        assert!(definition(&doc(ZUL), Position::new(1, 4)).is_empty());
    }

    #[test]
    fn completion_offers_addon_components_first_and_their_attributes() {
        let _h = MockHost::install();
        let comps = addons::components("/project/a.zul");
        let items = crate::zul::complete_with("<zk>\n  <vie", Position::new(1, 6), &comps);
        let viewer = items.iter().find(|i| i.label == "viewer").unwrap();
        assert_eq!(viewer.detail.as_deref(), Some("Dynamia Tools"));
        assert!(viewer.sort_text.as_deref().unwrap().starts_with('0'));
        assert!(viewer.documentation.as_deref().unwrap().contains("tools.dynamia.zk.viewers.ui.Viewer"));
        assert!(items.iter().any(|i| i.label == "window"), "standard elements stay");
        let attrs = crate::zul::complete_with("<viewer ", Position::new(0, 8), &comps);
        let own = attrs.iter().find(|i| i.label == "beanClass").unwrap();
        assert_eq!(own.detail.as_deref(), Some("class"));
        assert!(own.sort_text.as_deref().unwrap().starts_with('0'));
        let viewer = comps.iter().find(|c| c.name == "viewer").unwrap();
        let inherited_name = *crate::zul::base_attributes("div").unwrap().iter().find(|n| !viewer.attrs.iter().any(|a| a.name == **n)).unwrap();
        let inherited = attrs.iter().find(|i| i.label == inherited_name).unwrap();
        assert!(inherited.sort_text.as_deref().unwrap().starts_with('1'), "attributes of the base <div> come after");
        let used = crate::zul::complete_with("<viewer beanClass=\"a\" ", Position::new(0, 22), &comps);
        assert!(!used.iter().any(|i| i.label == "beanClass"));
    }
}
