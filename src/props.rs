//! Dynamia Platform properties in Spring Boot's `application*.yml`, `application*.yaml` and
//! `application*.properties` (and `bootstrap*`): completion of keys and values, hover documentation
//! and a notice for unknown `dynamia.*` keys. The properties come from the framework's own code
//! (`@ConfigurationProperties` classes, `@Value` and constants; see `scripts/gen_properties.py`), so
//! this does not depend on any Spring plugin or on `spring-configuration-metadata.json`.
// shortcut: a fixed table generated from one framework version; the project's own
// `@ConfigurationProperties` classes and third-party Dynamia modules are not read. Unknown keys are
// only an Info for that reason. Revisit by reading each project's classes with `java.rs`.

use crate::descriptor::{parents, parse_line, split_kv};
use openidea_plugin::hover::Hover;
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document};
use openidea_plugin::{Diagnostic, Position, Range, Severity};

#[path = "props_data.rs"]
mod props_data;
use props_data::{PROPERTIES, Property};

/// The root every Dynamia property starts with.
const ROOT: &str = "dynamia";

/// `application.yml`, `application-prod.yaml`, `bootstrap.properties`…
pub fn is_app_config(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    (name.starts_with("application") || name.starts_with("bootstrap"))
        && [".yml", ".yaml", ".properties"].iter().any(|e| name.ends_with(e))
}

/// Spring's relaxed binding: `base-package`, `basePackage` and `BASE_PACKAGE` are one key.
fn norm(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '-' | '_')).flat_map(char::to_lowercase).collect()
}

fn same_path(key: &str, path: &[String]) -> bool {
    let segs: Vec<&str> = key.split('.').collect();
    segs.len() >= path.len() && segs.iter().zip(path).all(|(a, b)| norm(a) == norm(b))
}

fn exact(path: &[String]) -> Option<&'static Property> {
    PROPERTIES.iter().find(|p| p.key.split('.').count() == path.len() && same_path(p.key, path))
}

struct Child {
    name: &'static str,
    /// Has deeper properties.
    group: bool,
    leaf: Option<&'static Property>,
}

/// What can follow `path`: the next segment of every known property below it.
fn children(path: &[String]) -> Vec<Child> {
    let mut out: Vec<Child> = Vec::new();
    for p in PROPERTIES.iter().filter(|p| p.key.split('.').count() > path.len() && same_path(p.key, path)) {
        let segs: Vec<&str> = p.key.split('.').collect();
        let name = segs[path.len()];
        let last = segs.len() == path.len() + 1;
        match out.iter_mut().find(|c| c.name == name) {
            Some(c) => {
                c.group |= !last;
                if last {
                    c.leaf = Some(p);
                }
            }
            None => out.push(Child { name, group: !last, leaf: last.then_some(p) }),
        }
    }
    out
}

fn markdown(p: &Property) -> String {
    let mut md = format!("**{}** · *{}*", p.key, p.ty);
    if !p.doc.is_empty() {
        md.push_str(&format!("\n\n{}", p.doc));
    }
    if !p.default.is_empty() {
        md.push_str(&format!("\n\nDefault: `{}`", p.default));
    }
    if !p.values.is_empty() {
        md.push_str(&format!("\n\nValues: {}", p.values.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", ")));
    }
    if !p.module.is_empty() {
        md.push_str(&format!("\n\nDeclared in `{}`", p.module));
    }
    md
}

fn utf16(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

fn child_items(path: &[String], yaml: bool) -> Vec<CompletionItem> {
    children(path)
        .into_iter()
        .map(|c| {
            let kind = if c.group && c.leaf.is_none() { CompletionKind::Module } else { CompletionKind::Property };
            let mut i = CompletionItem::new(c.name, kind);
            i.insert_text = match (yaml, c.group) {
                (true, true) => format!("{}:", c.name),
                (true, false) => format!("{}: ", c.name),
                (false, true) => format!("{}.", c.name),
                (false, false) => format!("{}=", c.name),
            };
            match c.leaf {
                Some(p) => {
                    i.detail = Some(if p.default.is_empty() { p.ty.to_owned() } else { format!("{} · {}", p.ty, p.default) });
                    i.documentation = Some(markdown(p));
                }
                None => i.detail = Some("Dynamia properties".into()),
            }
            i
        })
        .collect()
}

fn value_items(p: &Property) -> Vec<CompletionItem> {
    let mut values: Vec<&str> = p.values.to_vec();
    if p.ty == "boolean" && values.is_empty() {
        values = vec!["true", "false"];
    }
    if !p.default.is_empty() && !values.contains(&p.default) {
        values.insert(0, p.default);
    }
    values
        .into_iter()
        .map(|v| {
            let mut i = CompletionItem::new(v, CompletionKind::Value);
            i.detail = Some(if v == p.default { "default".into() } else { p.ty.to_owned() });
            i
        })
        .collect()
}

fn with_range(items: Vec<CompletionItem>, line: u32, start: u32, end: u32) -> Vec<CompletionItem> {
    let range = Range::new(Position::new(line, start), Position::new(line, end));
    items
        .into_iter()
        .map(|mut i| {
            i.replace = Some(range);
            i.filter_text = Some(i.label.clone());
            i
        })
        .collect()
}

/// A dotted key split into its path segments.
fn dotted(key: &str) -> Vec<String> {
    key.split('.').map(str::to_owned).collect()
}

/// The path of the YAML key on line `n`: the keys above it, each possibly dotted.
fn yaml_path(lines: &[&str], n: usize, indent: usize, key: &str) -> Vec<String> {
    let mut path: Vec<String> = parents(lines, n, indent).iter().flat_map(|p| dotted(p)).collect();
    path.extend(dotted(key));
    path
}

pub fn complete(doc: &Document, at: Position) -> Vec<CompletionItem> {
    if doc.path.to_lowercase().ends_with(".properties") { complete_properties(doc, at) } else { complete_yaml(doc, at) }
}

fn complete_yaml(doc: &Document, at: Position) -> Vec<CompletionItem> {
    let lines: Vec<&str> = doc.text.lines().collect();
    let raw = lines.get(at.line as usize).copied().unwrap_or("");
    if raw.trim_start().starts_with('#') {
        return Vec::new();
    }
    let before: String = raw.chars().take(at.character as usize).collect();
    let indent = before.len() - before.trim_start_matches(' ').len();
    let Some(line) = parse_line(&before) else {
        // An empty line: the children of the keys above it.
        let path: Vec<String> = parents(&lines, at.line as usize, indent).iter().flat_map(|p| dotted(p)).collect();
        return with_range(child_items(&path, true), at.line, at.character, at.character);
    };
    if !line.body.contains(':') {
        // Typing a key, maybe a dotted one: `dynamia.app.na`.
        let parent: Vec<String> = parents(&lines, at.line as usize, indent).iter().flat_map(|p| dotted(p)).collect();
        let segments: Vec<&str> = line.body.split('.').collect();
        let (done, partial) = segments.split_at(segments.len() - 1);
        let mut path = parent;
        path.extend(done.iter().map(|s| (*s).to_owned()));
        let start = at.character - utf16(partial[0]);
        return with_range(child_items(&path, true), at.line, start, at.character);
    }
    // A value: the suggestions of the property named by this key.
    let Some((key, value)) = split_kv(line.body) else { return Vec::new() };
    let path = yaml_path(&lines, at.line as usize, indent, key);
    let Some(p) = exact(&path) else { return Vec::new() };
    let start = at.character - utf16(value.trim_start_matches(['"', '\'']));
    with_range(value_items(p), at.line, start, at.character)
}

fn complete_properties(doc: &Document, at: Position) -> Vec<CompletionItem> {
    let raw = doc.text.lines().nth(at.line as usize).unwrap_or("");
    let before: String = raw.chars().take(at.character as usize).collect();
    let trimmed = before.trim_start();
    if trimmed.starts_with('#') || trimmed.starts_with('!') {
        return Vec::new();
    }
    if let Some(sep) = trimmed.find(['=', ':']) {
        let key = trimmed[..sep].trim();
        let Some(p) = exact(&dotted(key)) else { return Vec::new() };
        let value = trimmed[sep + 1..].trim_start();
        return with_range(value_items(p), at.line, at.character - utf16(value), at.character);
    }
    let segments: Vec<&str> = trimmed.split('.').collect();
    let (done, partial) = segments.split_at(segments.len() - 1);
    let path: Vec<String> = done.iter().map(|s| (*s).to_owned()).collect();
    let items = if path.is_empty() {
        child_items(&[], false)
    } else {
        child_items(&path, false)
    };
    with_range(items, at.line, at.character - utf16(partial[0]), at.character)
}

/// Hover on a property key: its description, type, default and where the framework declares it.
pub fn hover(doc: &Document, at: Position) -> Option<Hover> {
    let raw = doc.text.lines().nth(at.line as usize)?;
    let chars: Vec<char> = raw.chars().collect();
    let col = (at.character as usize).min(chars.len());
    let (path, from, to) = if doc.path.to_lowercase().ends_with(".properties") {
        let key_end = raw.find(['=', ':']).map_or(raw.len(), |i| raw[..i].trim_end().len());
        let key_start = raw.len() - raw.trim_start().len();
        let cursor = raw.char_indices().nth(col).map_or(raw.len(), |(i, _)| i);
        if cursor < key_start || cursor > key_end {
            return None;
        }
        (dotted(&raw[key_start..key_end]), key_start, key_end)
    } else {
        let lines: Vec<&str> = doc.text.lines().collect();
        let l = parse_line(raw)?;
        let (key, _) = split_kv(l.body)?;
        let key_end = l.start + l.body.find(':')?;
        let cursor = raw.char_indices().nth(col).map_or(raw.len(), |(i, _)| i);
        if cursor < l.start || cursor > key_end {
            return None;
        }
        (yaml_path(&lines, at.line as usize, l.indent, key), l.start, l.start + key.len())
    };
    let p = exact(&path)?;
    let range = Range::new(
        Position::new(at.line, utf16(&raw[..from])),
        Position::new(at.line, utf16(&raw[..to])),
    );
    Some(Hover::new(markdown(p)).range(range))
}

fn info(range: Range, key: &str) -> Diagnostic {
    let mut d = Diagnostic::new(
        range,
        Severity::Info,
        format!("Unknown Dynamia property `{key}` (it may belong to a module this version of the plugin does not know)"),
    );
    d.code = Some("unknown-dynamia-property".into());
    d.source = Some("dynamia".into());
    d
}

/// Whether `path` (under `dynamia`) is a known key, a known group, or inside a free-form map.
fn known(path: &[String]) -> bool {
    if PROPERTIES.iter().any(|p| same_path(p.key, path)) {
        return true;
    }
    // A key below a map property (`dynamia.app.properties.foo`) is the application's own.
    (1..path.len()).any(|n| exact(&path[..n]).is_some_and(|p| p.ty == "map"))
}

pub fn diagnostics(doc: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if doc.text.len() > 512 * 1024 {
        return out;
    }
    if doc.path.to_lowercase().ends_with(".properties") {
        for (n, raw) in doc.text.lines().enumerate() {
            let t = raw.trim_start();
            if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
                continue;
            }
            let Some(sep) = raw.find(['=', ':']) else { continue };
            let key = raw[..sep].trim();
            let path = dotted(key);
            if norm(&path[0]) == ROOT && !known(&path) {
                let start = raw.len() - t.len();
                out.push(info(
                    Range::new(Position::new(n as u32, utf16(&raw[..start])), Position::new(n as u32, utf16(&raw[..start + key.len()]))),
                    key,
                ));
            }
        }
        return out;
    }
    let lines: Vec<&str> = doc.text.lines().collect();
    for (n, raw) in lines.iter().enumerate() {
        let Some(l) = parse_line(raw) else { continue };
        let Some((key, _)) = split_kv(l.body) else { continue };
        let path = yaml_path(&lines, n, l.indent, key);
        if norm(&path[0]) == ROOT && !known(&path) {
            let start = utf16(&raw[..l.start]);
            out.push(info(Range::new(Position::new(n as u32, start), Position::new(n as u32, start + utf16(key))), &path.join(".")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: &str, text: &str) -> Document {
        Document { path: path.into(), language: "yaml".into(), version: 1, text: text.into() }
    }

    fn at_end(path: &str, text: &str) -> Vec<String> {
        let last = text.lines().count() as u32 - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        complete(&doc(path, text), Position::new(last, col)).into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn recognises_spring_config_files() {
        for p in ["/p/src/main/resources/application.yml", "application-prod.yaml", "/p/config/application.properties", "bootstrap.yml", "APPLICATION.YML"] {
            assert!(is_app_config(p), "{p}");
        }
        for p in ["/p/META-INF/descriptors/BookForm.yml", "docker-compose.yml", "application.json", "myapplication.yml"] {
            assert!(!is_app_config(p), "{p}");
        }
    }

    #[test]
    fn the_table_comes_from_the_framework_code() {
        let p = |k: &str| PROPERTIES.iter().find(|p| p.key == k).unwrap_or_else(|| panic!("{k}"));
        assert_eq!((p("dynamia.app.api-base-path").ty, p("dynamia.app.api-base-path").default), ("string", "/api"));
        assert_eq!(p("dynamia.security.jwt-expiration").default, "2h");
        assert_eq!(p("dynamia.saas.migration.chunk-size").default, "500");
        assert!(!p("dynamia.app.base-package").doc.is_empty(), "Javadoc of the field");
        assert_eq!(p("dynamia.reports.ui").values, ["vue", "zk"]);
        assert!(PROPERTIES.len() > 40);
    }

    #[test]
    fn yaml_keys_complete_level_by_level() {
        let app = "/p/src/main/resources/application.yml";
        assert!(at_end(app, "dyn").contains(&"dynamia".to_string()));
        let l1 = at_end(app, "dynamia:\n  ");
        for want in ["app", "crud", "security", "saas", "reports", "actions", "ui"] {
            assert!(l1.contains(&want.to_string()), "{want} in {l1:?}");
        }
        let l2 = at_end(app, "dynamia:\n  app:\n    ba");
        assert!(l2.contains(&"base-package".to_string()) && l2.contains(&"name".to_string()), "{l2:?}");
        assert!(l2.contains(&"metadata".to_string()), "a group is offered too");
        let l3 = at_end(app, "dynamia:\n  app:\n    metadata:\n      ");
        assert_eq!(l3, ["http-cache"]);
        // a dotted key on one line, and relaxed binding in the parents
        assert!(at_end(app, "dynamia.app.na").contains(&"name".to_string()));
        assert!(at_end(app, "Dynamia:\n  App:\n    ").contains(&"open-persistence-in-view".to_string()));
        assert!(at_end(app, "spring:\n  ").is_empty(), "not a Dynamia key");
    }

    #[test]
    fn key_items_replace_the_partial_word_and_carry_documentation() {
        let text = "dynamia:\n  app:\n    base";
        let items = complete(&doc("application.yml", text), Position::new(2, 8));
        let i = items.iter().find(|i| i.label == "base-package").unwrap();
        assert_eq!(i.replace.unwrap().start, Position::new(2, 4));
        assert_eq!(i.insert_text, "base-package: ");
        assert!(i.documentation.as_deref().unwrap().contains("Base package"), "{:?}", i.documentation);
        let group = complete(&doc("application.yml", "dyn"), Position::new(0, 3)).into_iter().find(|i| i.label == "dynamia").unwrap();
        assert_eq!(group.insert_text, "dynamia:");
    }

    #[test]
    fn yaml_values_suggest_the_default_booleans_and_enums() {
        let app = "application.yml";
        let b = at_end(app, "dynamia:\n  app:\n    open-persistence-in-view: ");
        assert_eq!(b, ["true", "false"], "the default is true and already listed");
        let e = at_end(app, "dynamia:\n  reports:\n    ui: ");
        assert_eq!(e, ["vue", "zk"]);
        let d = at_end(app, "dynamia:\n  security:\n    jwt-expiration: ");
        assert_eq!(d, ["2h"]);
        assert!(at_end(app, "dynamia:\n  app:\n    properties: ").is_empty(), "a map has no value to suggest");
        assert!(at_end(app, "spring:\n  jpa:\n    open-in-view: ").is_empty());
    }

    #[test]
    fn properties_files_complete_dotted_keys_and_values() {
        let p = "/p/src/main/resources/application.properties";
        assert!(at_end(p, "dyn").contains(&"dynamia".to_string()));
        let keys = at_end(p, "dynamia.app.na");
        assert!(keys.contains(&"name".to_string()), "{keys:?}");
        let items = complete(&doc(p, "dynamia.app.base"), Position::new(0, 16));
        let i = items.iter().find(|i| i.label == "base-package").unwrap();
        assert_eq!((i.insert_text.as_str(), i.replace.unwrap().start.character), ("base-package=", 12));
        let group = complete(&doc(p, "dynamia.sa"), Position::new(0, 10)).into_iter().find(|i| i.label == "saas").unwrap();
        assert_eq!(group.insert_text, "saas.");
        assert_eq!(at_end(p, "dynamia.reports.ui="), ["vue", "zk"]);
        assert_eq!(at_end(p, "dynamia.app.open-persistence-in-view = fa"), ["true", "false"]);
        assert!(at_end(p, "# dynamia.app.na").is_empty());
    }

    #[test]
    fn hover_describes_a_key_in_both_formats() {
        let y = doc("application.yml", "dynamia:\n  app:\n    base-package: com.acme\n");
        let h = hover(&y, Position::new(2, 8)).unwrap();
        assert!(h.markdown.starts_with("**dynamia.app.base-package** · *string*"), "{}", h.markdown);
        assert!(h.markdown.contains("Declared in `platform/app`"), "{}", h.markdown);
        assert_eq!(h.range.unwrap(), Range::new(Position::new(2, 4), Position::new(2, 16)));
        assert!(hover(&y, Position::new(2, 22)).is_none(), "on the value, not the key");
        let p = doc("application.properties", "dynamia.security.jwt-expiration=3h\n");
        let h = hover(&p, Position::new(0, 20)).unwrap();
        assert!(h.markdown.contains("Default: `2h`"), "{}", h.markdown);
        assert!(hover(&p, Position::new(0, 33)).is_none());
        assert!(hover(&doc("application.yml", "spring:\n  jpa:\n"), Position::new(0, 2)).is_none());
    }

    #[test]
    fn unknown_dynamia_keys_are_reported_but_maps_and_others_are_not() {
        let yaml = "dynamia:\n  app:\n    name: x\n    nope: 1\n    properties:\n      anything: 1\n  nothing:\n    x: 1\nspring:\n  foo: 1\n";
        let d = diagnostics(&doc("application.yml", yaml));
        let at: Vec<(u32, String)> = d.iter().map(|d| (d.range.start.line, d.message.clone())).collect();
        assert!(at.iter().any(|(l, m)| *l == 3 && m.contains("dynamia.app.nope")), "{at:?}");
        assert!(at.iter().any(|(l, m)| *l == 6 && m.contains("dynamia.nothing")), "{at:?}");
        assert_eq!(d.len(), 3, "{at:?}"); // nope, nothing, nothing.x; `properties.anything` and `spring.foo` are fine
        let props = "dynamia.app.name=x\ndynamia.app.nope=1\ndynamia.app.properties.foo=bar\nspring.x=1\n# dynamia.zzz=1\n";
        let d = diagnostics(&doc("application.properties", props));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].range.start.line, 1);
        assert_eq!(d[0].range.end.character, 16);
        // relaxed binding: camelCase and underscores are the same keys
        assert!(diagnostics(&doc("application.yml", "dynamia:\n  app:\n    basePackage: a\n    open_persistence_in_view: true\n")).is_empty());
    }

    /// The example applications of the framework checkout use real Dynamia keys: none may be flagged.
    #[test]
    fn the_framework_examples_raise_no_false_alarms() {
        // Only with a Dynamia Platform checkout: DYNAMIA_FRAMEWORK=/path/to/framework cargo test
        let Ok(framework) = std::env::var("DYNAMIA_FRAMEWORK") else { return };
        let Ok(apps) = std::fs::read_dir(std::path::Path::new(&framework).join("examples")) else { return };
        for app in apps.flatten() {
            let candidates = ["src/main/resources/application.yml", "backend/src/main/resources/application.yaml", "backend/src/main/resources/application.yml"];
            for rel in candidates {
                let path = app.path().join(rel);
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let d = diagnostics(&doc(&path.to_string_lossy(), &text));
                assert!(d.is_empty(), "{}: {:?}", path.display(), d.iter().map(|d| &d.message).collect::<Vec<_>>());
            }
        }
    }
}

