//! Embedded languages in ZUL: the content of `<style>` is CSS and the content of `<zscript>` is
//! ZK's scripting language (BeanShell by default, which reads as Java; `language="javascript"`
//! and `language="groovy"` use those). The host highlights each slice and routes completion and
//! language servers to the embedded language.
// shortcut: a text scan of the tags (no XML parser); `<style>` inside a comment is skipped, other
// odd placements (a `>` inside an attribute value is handled, an unclosed tag is ignored). Event
// handler attributes (`onClick="…"`, zscript in an attribute) are not injected.

use openidea_plugin::language_features::{Document, Injection, Injections};
use openidea_plugin::text::position;
use openidea_plugin::Range;

/// The embedded language of a `<zscript language="…">` attribute; none means BeanShell.
fn zscript_language(open_tag: &str) -> Option<&'static str> {
    let lang = attribute(open_tag, "language").unwrap_or_default().to_lowercase();
    match lang.as_str() {
        "" | "java" | "bsh" | "beanshell" => Some("java"),
        "javascript" | "js" => Some("javascript"),
        "groovy" => Some("groovy"),
        // Python, Ruby and the rest have no embedded language here.
        _ => None,
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = tag[..at].chars().next_back().is_some_and(char::is_whitespace);
        let rest = tag[from..].trim_start();
        if before_ok && let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            let q = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let body = &value[1..];
            return Some(body[..body.find(q)?].to_owned());
        }
    }
    None
}

/// The byte offset just after the `>` that closes the tag starting at `start`, and whether the
/// tag is self-closing. Quotes are honoured.
pub(crate) fn tag_end(text: &str, start: usize) -> Option<(usize, bool)> {
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for (i, c) in text[start..].char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '>' => return Some((start + i + 1, prev == '/')),
                _ => {}
            },
        }
        prev = c;
    }
    None
}

/// Moves a content range inside a CDATA section: `<![CDATA[ … ]]>` → `…`.
fn inside_cdata(text: &str, start: usize, end: usize) -> (usize, usize) {
    let content = &text[start..end];
    let lead = content.len() - content.trim_start().len();
    let trimmed = content.trim();
    if let Some(inner) = trimmed.strip_prefix("<![CDATA[") {
        let inner_start = start + lead + "<![CDATA[".len();
        let inner_end = match inner.rfind("]]>") {
            Some(i) => inner_start + i,
            None => end,
        };
        return (inner_start, inner_end);
    }
    (start, end)
}

pub fn scan(text: &str) -> Vec<(usize, usize, &'static str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let lt = at + i;
        let rest = &text[lt..];
        if rest.starts_with("<!--") {
            at = text[lt..].find("-->").map_or(text.len(), |e| lt + e + 3);
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            at = text[lt..].find("]]>").map_or(text.len(), |e| lt + e + 3);
            continue;
        }
        let name = ["style", "zscript"].into_iter().find(|n| {
            rest[1..].starts_with(n) && rest[1 + n.len()..].chars().next().is_some_and(|c| c.is_whitespace() || c == '>' || c == '/')
        });
        let Some(name) = name else {
            at = lt + 1;
            continue;
        };
        let Some((content_start, self_closing)) = tag_end(text, lt) else { break };
        at = content_start;
        if self_closing {
            continue;
        }
        let Some(close) = text[content_start..].find(&format!("</{name}")) else { continue };
        let language = if name == "style" { Some("css") } else { zscript_language(&text[lt..content_start]) };
        let (start, end) = inside_cdata(text, content_start, content_start + close);
        if let Some(language) = language {
            if end > start && !text[start..end].trim().is_empty() {
                out.push((start, end, language));
            }
        }
        at = content_start + close;
    }
    out
}

impl Injections for crate::Dynamia {
    fn injections(&mut self, doc: &Document) -> Vec<Injection> {
        if doc.language != "zul" {
            return Vec::new();
        }
        scan(&doc.text)
            .into_iter()
            .map(|(s, e, language)| Injection {
                range: Range::new(position(&doc.text, s), position(&doc.text, e)),
                language: language.into(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slices(text: &str) -> Vec<(&str, &'static str)> {
        scan(text).into_iter().map(|(s, e, l)| (&text[s..e], l)).collect()
    }

    #[test]
    fn style_is_css_and_zscript_is_java_by_default() {
        let t = "<zk>\n  <style>\n    .prueba{\n\n    }\n  </style>\n  <zscript>\n    int n = 1;\n  </zscript>\n</zk>";
        assert_eq!(
            slices(t),
            [("\n    .prueba{\n\n    }\n  ", "css"), ("\n    int n = 1;\n  ", "java")]
        );
    }

    #[test]
    fn cdata_markers_stay_outside_the_slice() {
        let t = "<zscript><![CDATA[\n  void f() {}\n]]></zscript><style><![CDATA[ a { } ]]></style>";
        assert_eq!(slices(t), [("\n  void f() {}\n", "java"), (" a { } ", "css")]);
    }

    #[test]
    fn zscript_language_attribute_picks_the_embedded_language() {
        assert_eq!(slices("<zscript language=\"javascript\">var a = 1;</zscript>"), [("var a = 1;", "javascript")]);
        assert_eq!(slices("<zscript language='groovy'>def a = 1</zscript>"), [("def a = 1", "groovy")]);
        assert_eq!(slices("<zscript language=\"BeanShell\">int a;</zscript>"), [("int a;", "java")]);
        assert!(slices("<zscript language=\"python\">a = 1</zscript>").is_empty());
    }

    #[test]
    fn ignores_comments_self_closing_empty_and_look_alike_tags() {
        assert!(slices("<!-- <style> a {} </style> --><style src=\"a.css\"/><zscript src=\"a.zs\"/>").is_empty());
        assert!(slices("<style></style><zscript>  </zscript><stylesheet>x</stylesheet><window title=\"a > b\"/>").is_empty());
        // a `>` inside an attribute value does not end the tag early, and an unclosed tag is skipped
        assert_eq!(slices("<style media=\"a>b\">p{}</style>"), [("p{}", "css")]);
        assert!(slices("<style>never closed").is_empty());
    }

    #[test]
    fn ranges_use_utf16_columns_and_only_zul_documents() {
        let mut d = Dynamia_for_test();
        let doc = Document { path: "/p/a.zul".into(), language: "zul".into(), version: 1, text: "😀<style>a{}</style>\n<zscript>x</zscript>".into() };
        let ranges = d.injections(&doc);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].language, "css");
        assert_eq!((ranges[0].range.start.line, ranges[0].range.start.character, ranges[0].range.end.character), (0, 9, 12), "the emoji counts as two units");
        assert_eq!((ranges[1].range.start.line, ranges[1].range.start.character), (1, 9));
        let other = Document { language: "xml".into(), ..doc };
        assert!(d.injections(&other).is_empty());
    }

    #[allow(non_snake_case)]
    fn Dynamia_for_test() -> crate::Dynamia {
        crate::Dynamia::default()
    }
}
