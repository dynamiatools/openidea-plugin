//! ZUL completion: element names and attributes from `zul.xsd` (see `scripts/gen_zul.py`).
#[path = "zul_data.rs"]
mod zul_data;

use openidea_plugin::Position;
use crate::addons::Comp;
use openidea_plugin::providers::{CompletionItem, CompletionKind};

/// Whether `name` is a standard ZUL element.
pub fn has_element(name: &str) -> bool {
    zul_data::ELEMENTS.iter().any(|(n, _)| *n == name)
}

/// The attributes of a standard ZUL element.
pub fn base_attributes(name: &str) -> Option<&'static [&'static str]> {
    zul_data::ELEMENTS.iter().find(|(n, _)| *n == name).map(|(_, attrs)| *attrs)
}

#[cfg(test)]
pub fn complete(text: &str, at: Position) -> Vec<CompletionItem> {
    complete_with(text, at, &[])
}

fn component_doc(c: &Comp) -> String {
    let mut doc = format!("**{}** · `{}`\n\nbehaves like `<{}>`", c.name, c.class, c.base);
    if !c.doc.is_empty() {
        doc.push_str(&format!("\n\n{}", c.doc));
    }
    doc
}

/// [`complete`] with the components registered by ZK add-ons (Dynamia Tools and the project's
/// own `lang-addon.xml`).
pub fn complete_with(text: &str, at: Position, comps: &[Comp]) -> Vec<CompletionItem> {
    let Some(offset) = byte_offset(text, at) else {
        return Vec::new();
    };
    let before = &text[..offset];
    // shortcut: comments and CDATA are detected only by their last open/close markers.
    if inside(before, "<!--", "-->") || inside(before, "<![CDATA[", "]]>") {
        return Vec::new();
    }
    let Some(lt) = before.rfind('<') else {
        return Vec::new();
    };
    let tag = &before[lt + 1..];
    // shortcut: a '>' inside an attribute value ends the tag early.
    if tag.contains('>') || tag.starts_with('/') || tag.starts_with('!') || tag.starts_with('?') {
        return Vec::new();
    }

    let Some(ws) = tag.find(char::is_whitespace) else {
        // `<win`: a name prefix, the host filters the names.
        let mut items: Vec<CompletionItem> = zul_data::ELEMENTS
            .iter()
            .filter(|(name, _)| !comps.iter().any(|c| c.name == *name))
            .map(|(name, _)| {
                let mut item = CompletionItem::new(name, CompletionKind::Class);
                item.detail = Some("ZK component".into());
                item
            })
            .collect();
        // Add-on components first: they are the ones a Dynamia project is written with.
        items.extend(comps.iter().map(|c| {
            let mut item = CompletionItem::new(&c.name, CompletionKind::Class);
            item.detail = Some(c.origin.clone());
            item.documentation = Some(component_doc(c));
            item.sort_text = Some(format!("0{}", c.name));
            item
        }));
        return items;
    };

    // `<window ti`: attributes of the element, minus the ones already in the tag.
    let element = &tag[..ws];
    let rest = &tag[ws..];
    if rest.matches('"').count() % 2 == 1 {
        return Vec::new();
    }
    let used: Vec<&str> = rest.split_whitespace().filter_map(|token| token.split_once('=')).map(|(name, _)| name).collect();
    let snippet = |name: &str, detail: &str, doc: &str, sort: &str| {
        let mut item = CompletionItem::new(name, CompletionKind::Property);
        item.insert_text = format!("{name}=\"$1\"");
        item.snippet = true;
        if !detail.is_empty() {
            item.detail = Some(detail.into());
        }
        if !doc.is_empty() {
            item.documentation = Some(doc.into());
        }
        item.sort_text = Some(format!("{sort}{name}"));
        item
    };
    if let Some(c) = comps.iter().find(|c| c.name == element) {
        // The component's own attributes (its setters) first, then those of the element it extends.
        let own = c.attrs.iter().filter(|a| !used.contains(&a.name.as_str())).map(|a| snippet(&a.name, &a.ty, &a.doc, "0"));
        let inherited = base_attributes(&c.base)
            .unwrap_or(&[])
            .iter()
            .filter(|n| !used.contains(*n) && !c.attrs.iter().any(|a| a.name == **n))
            .map(|n| snippet(n, "", "", "1"));
        return own.chain(inherited).collect();
    }
    let Some(attributes) = base_attributes(element) else {
        return Vec::new();
    };
    attributes
        .iter()
        .filter(|name| !used.contains(name))
        .map(|name| {
            let mut item = CompletionItem::new(name, CompletionKind::Property);
            item.insert_text = format!("{name}=\"$1\"");
            item.snippet = true;
            item
        })
        .collect()
}

/// True when `before` ends inside an open `start ... end` block.
fn inside(before: &str, start: &str, end: &str) -> bool {
    match before.rfind(start) {
        Some(open) => !before[open + start.len()..].contains(end),
        None => false,
    }
}

/// Byte offset of a 0-based line and UTF-16 character position in `text`.
fn byte_offset(text: &str, at: Position) -> Option<usize> {
    let mut line_start = 0;
    for _ in 0..at.line {
        line_start += text[line_start..].find('\n')? + 1;
    }
    let mut units = 0;
    for (i, c) in text[line_start..].char_indices() {
        if units == at.character || c == '\n' {
            return Some(line_start + i);
        }
        units += c.len_utf16() as u32;
    }
    (units == at.character).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Vec<CompletionItem> {
        let line = text.matches('\n').count() as u32;
        let last = text.rsplit('\n').next().unwrap_or("");
        complete(text, Position { line, character: last.chars().map(|c| c.len_utf16() as u32).sum() })
    }

    #[test]
    fn element_names_after_prefix() {
        let items = at("<win");
        let window = items.iter().find(|i| i.label == "window").expect("window offered");
        assert_eq!(window.insert_text, "window");
        assert!(!window.snippet);
        assert_eq!(window.kind, Some(CompletionKind::Class));
    }

    #[test]
    fn attributes_after_element_name() {
        let items = at("<window ti");
        let title = items.iter().find(|i| i.label == "title").expect("title offered");
        assert_eq!(title.insert_text, "title=\"$1\"");
        assert!(title.snippet);
        assert_eq!(title.kind, Some(CompletionKind::Property));
    }

    #[test]
    fn skips_attributes_already_in_tag() {
        let items = at("<window title=\"a\" ti");
        assert!(items.iter().all(|i| i.label != "title"));
        assert!(items.iter().any(|i| i.label == "border"));
    }

    #[test]
    fn nothing_inside_open_quote() {
        assert!(at("<window title=\"ab").is_empty());
    }

    #[test]
    fn nothing_outside_tag_or_in_comment() {
        assert!(at("<window>some text").is_empty());
        assert!(at("<window/>\n<!-- <win").is_empty());
        assert!(at("<foo ti").is_empty());
    }
}
