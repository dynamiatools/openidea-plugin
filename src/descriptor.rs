//! YAML view descriptors (`META-INF/descriptors/**.yml`): completion of keys and values, the
//! properties of the `beanClass` under `fields:` (dotted paths included) and checks.
//! Keys and values come from the `dynamia-platform:backend` skill (`view-descriptors.md`) and
//! `YamlViewDescriptorReader`; the reader ignores unknown keys, so they are warnings.
// shortcut: line-based YAML scan (block style only, no flow maps spanning lines, no anchors);
// revisit if descriptors in the wild need more.

use crate::{addons, java, zul};
use openidea_plugin::providers::{CodeAction, CompletionItem, CompletionKind, Document};
use openidea_plugin::{Diagnostic, Location, Position, Project, Range, Severity, TextEdit};

pub const VIEW_KEYS: &[&str] = &[
    "view", "id", "beanClass", "autofields", "fields", "hidden", "groups", "layout", "params", "customizer",
    "renderer", "extends", "device", "messages", "actions", "sortFields", "debug", "controller", "customView",
    // Crud descriptors (`CrudVDReaderCustomizer`); tree views read `parentName` too.
    "dataSetView", "parentName", "formView",
];
/// The data set views a crud can show.
const DATA_SET_VIEWS: &[&str] = &["table", "tree"];
pub const FIELD_KEYS: &[&str] = &[
    "label", "description", "icon", "showIconOnly", "component", "componentClass", "componentCustomizer", "params",
    "visible", "required", "optional", "index", "class", "fieldClass", "type", "path", "variable", "attributes",
    "action",
];
pub const GROUP_KEYS: &[&str] = &["label", "icon", "description", "index", "collapse", "fields", "params"];
pub const ACTION_KEYS: &[&str] = &["label", "description", "icon", "type", "width", "visible", "attributes"];
pub const VIEWS: &[&str] = &["form", "table", "tree", "crud", "json", "entityfilters", "dashboard", "report"];
pub const COMPONENTS: &[&str] = &[
    "textbox", "intbox", "combobox", "checkbox", "datebox", "dateselector", "label", "link", "coollabel",
    "enumlabel", "entityreflabel", "entityrefpicker", "entityrefmultipicker", "crudview", "timebox", "listbox",
    "colorpicker", "htmleditor", "sliderbox", "numberrangebox", "imagebox", "entityfileimage", "enumiconimage",
    "printercombobox", "providermultipickerbox",
];
/// `params` of a field shown with `component: crudview` (`CrudView.loadSubview`).
const CRUDVIEW_PARAMS: &[&str] = &["inplace", "height", "span", "controller", "parentName", "genericType"];
/// `params` any field takes (`Viewers.PARAM_*`), whatever its component.
const COMMON_PARAMS: &[&str] = &[
    "span", "newRow", "converter", "bindings", "bindingAttribute", "ignoreBindings", "showLabel", "labelWidth",
    "labelAlign", "header", "footer", "style", "styleClass",
];
pub const TYPES: &[&str] = &[
    "string", "int", "long", "double", "float", "boolean", "bigdecimal", "date", "localdate", "localdatetime",
    "localtime",
];
pub const CONVERTERS: &[&str] = &["converters.Date", "converters.LocalDateTime", "converters.Currency"];

pub fn is_descriptor(path: &str) -> bool {
    path.replace('\\', "/").contains("META-INF/descriptors/")
}

pub(crate) struct Line<'a> {
    pub(crate) indent: usize,
    /// Text after the indent and an optional `- `.
    pub(crate) body: &'a str,
    /// Byte column where `body` starts.
    pub(crate) start: usize,
}

pub(crate) fn parse_line(s: &str) -> Option<Line<'_>> {
    let trimmed = s.trim_start_matches(' ');
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let indent = s.len() - trimmed.len();
    let (body, extra) = match trimmed.strip_prefix("- ") {
        Some(rest) => (rest.trim_start(), trimmed.len() - rest.trim_start().len()),
        None => (trimmed, 0),
    };
    Some(Line { indent, body, start: indent + extra })
}

/// `key:` or `key: value` → (key, value). Quotes are stripped from keys and values.
pub(crate) fn split_kv(body: &str) -> Option<(&str, &str)> {
    let i = body.find(':')?;
    let key = body[..i].trim().trim_matches(['"', '\'']);
    if key.is_empty() || key.contains(' ') {
        return None;
    }
    let rest = &body[i + 1..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    Some((key, strip_comment(rest.trim()).trim_matches(['"', '\''])))
}

fn strip_comment(v: &str) -> &str {
    match v.find(" #") {
        Some(i) => v[..i].trim_end(),
        None => v,
    }
}

/// The keys above line `n` that contain it, outermost first.
pub(crate) fn parents(lines: &[&str], n: usize, indent: usize) -> Vec<String> {
    let mut path = Vec::new();
    let mut limit = indent;
    for i in (0..n).rev() {
        let Some(l) = parse_line(lines[i]) else { continue };
        if l.indent < limit {
            if let Some((k, _)) = split_kv(l.body) {
                path.push(k.to_owned());
            }
            limit = l.indent;
            if limit == 0 {
                break;
            }
        }
    }
    path.reverse();
    path
}

fn bean_class(lines: &[&str]) -> Option<String> {
    lines.iter().filter_map(|l| parse_line(l)).filter(|l| l.indent == 0).find_map(|l| match split_kv(l.body) {
        Some(("beanClass", v)) if !v.is_empty() => Some(v.to_owned()),
        _ => None,
    })
}

/// The keys declared under the top-level `fields:` (`title`, `author.name`…), in file order.
fn declared_fields(lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut child_indent: Option<usize> = None;
    for raw in lines {
        let Some(l) = parse_line(raw) else { continue };
        if l.indent == 0 {
            inside = split_kv(l.body).is_some_and(|(k, _)| k == "fields");
            child_indent = None;
            continue;
        }
        if !inside || raw.trim_start().starts_with("- ") {
            continue;
        }
        let indent = *child_indent.get_or_insert(l.indent);
        if l.indent == indent {
            if let Some((k, _)) = split_kv(l.body) {
                out.push(k.to_owned());
            }
        }
    }
    out
}

/// The names in a flow list `[ a, b ]` (or one bare name), with their start byte offsets in `list`.
fn list_items(list: &str) -> Vec<(&str, usize)> {
    let inner_start = list.find('[').map_or(0, |i| i + 1);
    let inner = &list[inner_start..list.rfind(']').filter(|e| *e >= inner_start).unwrap_or(list.len())];
    let mut out = Vec::new();
    let mut at = 0;
    for part in inner.split(',') {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            out.push((trimmed, inner_start + at + (part.len() - part.trim_start().len())));
        }
        at += part.len() + 1;
    }
    out
}

fn field_items(lines: &[&str], exclude: &[&str]) -> Vec<CompletionItem> {
    declared_fields(lines)
        .into_iter()
        .filter(|f| !exclude.contains(&f.as_str()))
        .map(|f| item(&f, CompletionKind::Field, "declared field"))
        .collect()
}

fn item(label: &str, kind: CompletionKind, detail: &str) -> CompletionItem {
    let mut i = CompletionItem::new(label, kind);
    i.detail = Some(detail.into());
    i
}

fn key_item(key: &str, detail: &str) -> CompletionItem {
    let mut i = item(key, CompletionKind::Keyword, detail);
    i.insert_text = format!("{key}: ");
    i
}

fn utf16(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

fn with_range(items: Vec<CompletionItem>, replace: Range) -> Vec<CompletionItem> {
    items
        .into_iter()
        .map(|mut i| {
            i.replace = Some(replace);
            i.filter_text = Some(i.label.clone());
            i
        })
        .collect()
}

pub fn complete(doc: &Document, at: Position) -> Vec<CompletionItem> {
    java::clear_cache();
    let lines: Vec<&str> = doc.text.lines().collect();
    // A text ending in a newline has an empty last line that `lines()` drops.
    let raw = lines.get(at.line as usize).copied().unwrap_or("");
    if raw.trim_start().starts_with('#') {
        return Vec::new();
    }
    let before: String = raw.chars().take(at.character as usize).collect();
    let indent = before.len() - before.trim_start_matches(' ').len();
    let line = parse_line(&before).unwrap_or(Line { indent, body: "", start: indent });
    let path = parents(&lines, at.line as usize, indent);
    let path: Vec<&str> = path.iter().map(String::as_str).collect();

    if !line.body.contains(':') {
        let replace = Range::new(Position::new(at.line, utf16(&before[..line.start])), at);
        let items = match path.as_slice() {
            [] => VIEW_KEYS.iter().map(|k| key_item(k, "view descriptor")).collect(),
            ["fields"] => bean_fields(doc, &lines, line.body),
            ["fields", _] => FIELD_KEYS.iter().map(|k| key_item(k, "field")).collect(),
            ["groups", _] => GROUP_KEYS.iter().map(|k| key_item(k, "group")).collect(),
            ["actions", _] => ACTION_KEYS.iter().map(|k| key_item(k, "action")).collect(),
            ["fields", field, "params"] => param_items(doc, &lines, field),
            // `- pr|` under a list of field names: the fields the descriptor declares.
            ["groups", _, "fields"] | ["hidden"] | ["sortFields"] => field_items(&lines, &[]),
            _ => Vec::new(),
        };
        return with_range(items, replace);
    }

    let Some((key, _)) = split_kv(line.body) else { return Vec::new() };
    let colon = before.find(':').map_or(0, |i| i + 1);
    let skipped = before[colon..].len() - before[colon..].trim_start().len();
    let replace = Range::new(Position::new(at.line, utf16(&before[..colon + skipped])), at);
    // `fields: [ a, pr|` in a group, or `hidden: [ … ]` and `sortFields: [ … ]`: declared fields.
    if matches!((path.as_slice(), key), (["groups", _], "fields") | ([], "hidden") | ([], "sortFields")) {
        let typed = before[colon..].trim_start();
        let inner = typed.strip_prefix('[').unwrap_or(typed);
        let partial = inner.rsplit(',').next().unwrap_or("").trim_start();
        let used: Vec<&str> = list_items(typed).into_iter().map(|(n, _)| n).filter(|n| *n != partial).collect();
        let range = Range::new(Position::new(at.line, at.character.saturating_sub(utf16(partial))), at);
        return with_range(field_items(&lines, &used), range);
    }
    let values: Vec<CompletionItem> = match (path.as_slice(), key) {
        ([], "view") => VIEWS.iter().map(|v| item(v, CompletionKind::EnumMember, "view type")).collect(),
        ([], "autofields") | ([], "debug") => {
            ["false", "true"].iter().map(|v| item(v, CompletionKind::Value, "")).collect()
        }
        ([], "dataSetView") => DATA_SET_VIEWS.iter().map(|v| item(v, CompletionKind::EnumMember, "data set view")).collect(),
        ([], "parentName") => parent_names(doc, &lines),
        ([], "extends") => vec![item("parent", CompletionKind::Value, "the superclass descriptor")],
        ([], "beanClass") => bean_classes(doc, &[]),
        ([], "customizer") => bean_classes(doc, &["Customizer"]),
        ([], "renderer") => bean_classes(doc, &["Renderer"]),
        ([], "controller") => bean_classes(doc, &["Controller"]),
        (["fields", _], "componentClass") => bean_classes(doc, &["Component"]),
        (["fields", _], "componentCustomizer") => bean_classes(doc, &["Customizer"]),
        (["fields", _], "component") => COMPONENTS.iter().map(|c| item(c, CompletionKind::Class, "component")).collect(),
        (["fields", _], "type") | (["fields", _], "class") => {
            TYPES.iter().map(|t| item(t, CompletionKind::Unit, "field class")).collect()
        }
        (["fields", _], "visible") | (["fields", _], "required") | (["fields", _], "optional") => {
            ["true", "false"].iter().map(|v| item(v, CompletionKind::Value, "")).collect()
        }
        (["fields", field, "params"], "inplace") if is_crudview(&lines, field) => {
            ["true", "false"].iter().map(|v| item(v, CompletionKind::Value, "")).collect()
        }
        (["fields", field, "params"], "controller") if is_crudview(&lines, field) => bean_classes(doc, &["Controller"]),
        (["fields", field, "params"], "parentName") if is_crudview(&lines, field) => child_parent_names(doc, &lines, field),
        (["fields", field, "params"], name) if is_boolean_param(doc, &lines, field, name) => {
            ["true", "false"].iter().map(|v| item(v, CompletionKind::Value, "")).collect()
        }
        (["fields", _, "params"], "converter") => {
            CONVERTERS.iter().map(|c| item(c, CompletionKind::Value, "converter")).collect()
        }
        _ => Vec::new(),
    };
    with_range(values, replace)
}

/// The properties of the `beanClass` that point to its own class: what a tree can hang from.
fn parent_names(doc: &Document, lines: &[&str]) -> Vec<CompletionItem> {
    let Some(class) = bean_class(lines) else { return Vec::new() };
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    references(&project, &class, &class)
}

/// The value of `fields.<field>.<keys…>`.
fn field_value<'a>(lines: &[&'a str], field: &str, keys: &[&str]) -> Option<&'a str> {
    let (last, middle) = keys.split_last()?;
    let want: Vec<&str> = ["fields", field].iter().chain(middle).copied().collect();
    lines.iter().enumerate().find_map(|(n, raw)| {
        let l = parse_line(raw)?;
        let (key, value) = split_kv(l.body)?;
        (key == *last && parents(lines, n, l.indent) == want).then_some(value)
    })
}

fn is_crudview(lines: &[&str], field: &str) -> bool {
    field_value(lines, field, &["component"]).is_some_and(|v| v.eq_ignore_ascii_case("crudview"))
}

/// The settable properties of the field's component, which is what its `params` set: the setters
/// of a project class (`componentClass`, or `component` naming one), of a Dynamia or add-on
/// component, or the attributes of a standard ZK element. Event handlers are left out.
// shortcut: a class that only lives in a dependency jar and registers no ZK component is unknown.
fn component_params(doc: &Document, lines: &[&str], field: &str) -> Vec<java::Prop> {
    let prop = |name: &str, ty: &str| java::Prop { name: name.into(), ty: ty.into(), many: false };
    let zk = |element: &str| -> Vec<java::Prop> {
        let attrs = zul::base_attributes(&element.to_lowercase()).unwrap_or(&[]);
        attrs.iter().filter(|a| !a.starts_with("on")).map(|a| prop(a, "")).collect()
    };
    let from_source = |class: &str| -> Option<Vec<java::Prop>> {
        let project = java::project_for(&doc.path)?;
        java::find_class(&project, class)?;
        let (mut found, parent) = java::setters_chain(&project, class);
        if let Some(parent) = parent {
            found.extend(zk(parent.rsplit('.').next().unwrap_or(&parent)));
        }
        Some(found)
    };
    if let Some(class) = field_value(lines, field, &["componentClass"]).filter(|c| !c.is_empty()) {
        return from_source(class).unwrap_or_else(|| zk(class.rsplit('.').next().unwrap_or(class)));
    }
    let Some(name) = field_value(lines, field, &["component"]).filter(|c| !c.is_empty()) else { return Vec::new() };
    let comps = addons::components(&doc.path);
    let registered = comps.iter().find(|c| {
        c.name.eq_ignore_ascii_case(name) || c.class.rsplit('.').next().is_some_and(|s| s.eq_ignore_ascii_case(name))
    });
    if let Some(c) = registered {
        let mut found: Vec<java::Prop> = c.attrs.iter().map(|a| prop(&a.name, &a.ty)).collect();
        found.extend(zk(&c.base));
        return found;
    }
    if zul::has_element(&name.to_lowercase()) {
        return zk(name);
    }
    from_source(name).unwrap_or_default()
}

/// Completion of the keys under a field's `params:`: the component's own first, then the common ones.
fn param_items(doc: &Document, lines: &[&str], field: &str) -> Vec<CompletionItem> {
    let component = field_value(lines, field, &["component"]).unwrap_or("component").to_owned();
    let crudview: &[&str] = if is_crudview(lines, field) { CRUDVIEW_PARAMS } else { &[] };
    let own = component_params(doc, lines, field);
    let all = crudview
        .iter()
        .map(|k| (*k, "crudview param".to_owned()))
        .chain(own.iter().map(|p| {
            (p.name.as_str(), if p.ty.is_empty() { format!("{component} attribute") } else { p.ty.clone() })
        }))
        .chain(COMMON_PARAMS.iter().map(|k| (*k, "field param".to_owned())));
    let mut seen = std::collections::HashSet::new();
    all.filter(|(name, _)| seen.insert(name.to_string()))
        .enumerate()
        .map(|(order, (name, detail))| {
            let mut i = key_item(name, &detail);
            i.kind = Some(CompletionKind::Property);
            i.sort_text = Some(format!("{order:04}"));
            i
        })
        .collect()
}

fn is_boolean_param(doc: &Document, lines: &[&str], field: &str, name: &str) -> bool {
    component_params(doc, lines, field).iter().any(|p| p.name == name && p.ty.eq_ignore_ascii_case("boolean"))
}

/// The `beanClass` property behind a field key (`customer.contacts`).
fn field_property(project: &Project, class: &str, field: &str) -> Option<java::Prop> {
    let segments: Vec<&str> = field.split('.').collect();
    let (last, done) = segments.split_last()?;
    java::properties_at(project, class, done)?.into_iter().find(|p| p.name == *last)
}

/// The properties of a crudview's items that point back to the `beanClass`.
fn child_parent_names(doc: &Document, lines: &[&str], field: &str) -> Vec<CompletionItem> {
    let Some(class) = bean_class(lines) else { return Vec::new() };
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    let Some(child) = field_property(&project, &class, field) else { return Vec::new() };
    references(&project, &child.ty, &class)
}

/// The single-valued properties of `owner` whose type is `target`.
fn references(project: &Project, owner: &str, target: &str) -> Vec<CompletionItem> {
    let simple = |s: &str| s.rsplit('.').next().unwrap_or(s).to_owned();
    java::properties_at(project, owner, &[])
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.many && simple(&p.ty) == simple(target))
        .map(|p| item(&p.name, CompletionKind::Reference, &p.ty))
        .collect()
}

/// Properties of the descriptor's `beanClass` for the key being typed (`customer.na` → the
/// properties of Customer, as `customer.name`...).
fn bean_fields(doc: &Document, lines: &[&str], typed: &str) -> Vec<CompletionItem> {
    let Some(class) = bean_class(lines) else { return Vec::new() };
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    let segments: Vec<&str> = typed.split('.').collect();
    let done = &segments[..segments.len() - 1];
    let prefix = if done.is_empty() { String::new() } else { done.join(".") + "." };
    let Some(props) = java::properties_at(&project, &class, done) else { return Vec::new() };
    props
        .into_iter()
        .flat_map(|p| {
            let label = format!("{prefix}{}", p.name);
            let detail = if p.many { format!("{}[]", p.ty) } else { p.ty.clone() };
            let mut direct = item(&label, property_kind(&p), &detail);
            direct.insert_text = format!("{label}:");
            let mut items = vec![direct];
            // A reference field also invites its sub-properties: `customer.` keeps the popup open.
            if p.ty.chars().next().is_some_and(|c| c.is_uppercase()) && !is_value_type(&p.ty) {
                let mut nested = item(&format!("{label}."), CompletionKind::Reference, &format!("{} properties…", p.ty));
                nested.insert_text = format!("{label}.");
                items.push(nested);
            }
            items
        })
        .collect()
}

/// Icon by what the property holds: text, number, flag, date, id, collection or another entity.
pub(crate) fn property_kind(p: &java::Prop) -> CompletionKind {
    if p.many {
        return CompletionKind::Interface;
    }
    match p.ty.as_str() {
        "String" | "Character" | "char" => CompletionKind::Text,
        "int" | "long" | "double" | "float" | "short" | "byte" | "Long" | "Integer" | "Double" | "Float" | "Short"
        | "Byte" | "BigDecimal" | "BigInteger" => CompletionKind::Unit,
        "boolean" | "Boolean" => CompletionKind::Value,
        "Date" | "LocalDate" | "LocalDateTime" | "LocalTime" | "Instant" | "ZonedDateTime" => CompletionKind::Event,
        "UUID" => CompletionKind::Struct,
        t if t.chars().next().is_some_and(|c| c.is_uppercase()) => CompletionKind::Class,
        _ => CompletionKind::Field,
    }
}

fn is_value_type(ty: &str) -> bool {
    matches!(
        ty,
        "String"
            | "Long"
            | "Integer"
            | "Double"
            | "Float"
            | "Boolean"
            | "Short"
            | "Byte"
            | "BigDecimal"
            | "BigInteger"
            | "Date"
            | "LocalDate"
            | "LocalDateTime"
            | "LocalTime"
            | "Instant"
            | "UUID"
            | "Character"
            | "Object"
    )
}

/// Project classes as completion items; those whose name ends with one of `prefer` come first.
fn bean_classes(doc: &Document, prefer: &[&str]) -> Vec<CompletionItem> {
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    java::class_names(&project, 2000)
        .into_iter()
        .map(|(simple, fqn)| {
            let mut i = item(&fqn, CompletionKind::Class, &simple);
            i.filter_text = Some(format!("{simple} {fqn}"));
            let first = if prefer.iter().any(|suffix| simple.ends_with(suffix)) { "0" } else { "1" };
            i.sort_text = Some(format!("{first}{fqn}"));
            i
        })
        .collect()
}

fn range_of(line: usize, from: usize, to: usize) -> Range {
    Range::new(Position::new(line as u32, from as u32), Position::new(line as u32, to as u32))
}

fn warn(range: Range, message: String, code: &str) -> Diagnostic {
    let mut d = Diagnostic::new(range, Severity::Warning, message);
    d.code = Some(code.into());
    d.source = Some("dynamia".into());
    d
}

fn info(range: Range, message: String, code: &str) -> Diagnostic {
    let mut d = Diagnostic::new(range, Severity::Info, message);
    d.code = Some(code.into());
    d.source = Some("dynamia".into());
    d
}

/// Property checks per descriptor; each one walks classes (cached per call, still a search each).
const MAX_PROPERTY_CHECKS: usize = 60;

const CLASS_KEYS: &[&str] =
    &["beanClass", "customizer", "renderer", "controller", "componentClass", "componentCustomizer"];

/// Go to Definition: the class named by `beanClass:`, `customizer:`, `componentClass:`…, or the
/// declaration of the field under the cursor in a `fields:` key (dotted paths walk the types).
pub fn definition(doc: &Document, at: Position) -> Vec<Location> {
    java::clear_cache();
    let lines: Vec<&str> = doc.text.lines().collect();
    let Some(raw) = lines.get(at.line as usize) else { return Vec::new() };
    let Some(l) = parse_line(raw) else { return Vec::new() };
    let Some((key, value)) = split_kv(l.body) else { return Vec::new() };
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    // The cursor as a byte offset in the line.
    let mut units = 0;
    let cursor = raw.char_indices().find(|(_, c)| {
        let hit = units >= at.character;
        units += c.len_utf16() as u32;
        hit
    });
    let cursor = cursor.map_or(raw.len(), |(i, _)| i);
    let path = parents(&lines, at.line as usize, l.indent);
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    let colon = l.start + l.body.find(':').unwrap_or(0);
    if cursor > colon {
        let known = (path.is_empty() && CLASS_KEYS.contains(&key) && key != "componentClass" && key != "componentCustomizer")
            || (path.len() == 2 && path[0] == "fields" && matches!(key, "componentClass" | "componentCustomizer"));
        return if known && !value.is_empty() { java::locate_class(&project, value).into_iter().collect() } else { Vec::new() };
    }
    if path == ["fields"] {
        let Some(class) = bean_class(&lines) else { return Vec::new() };
        // The dotted segment under the cursor decides how far the path is followed.
        let from = cursor.saturating_sub(l.start).min(key.len());
        let upto = key[from..].find('.').map_or(key.len(), |i| from + i);
        let segments: Vec<&str> = key[..upto].split('.').collect();
        return java::locate_property(&project, &class, &segments).into_iter().collect();
    }
    Vec::new()
}

pub fn diagnostics(doc: &Document) -> Vec<Diagnostic> {
    java::clear_cache();
    let mut checked = 0;
    let lines: Vec<&str> = doc.text.lines().collect();
    if lines.len() > 5000 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (mut has_view, mut has_bean, mut has_extends) = (false, false, false);
    let class = bean_class(&lines);
    let project = java::project_for(&doc.path);
    let declared = declared_fields(&lines);
    let lenient = lines.iter().filter_map(|l| parse_line(l)).any(|l| {
        l.indent == 0 && matches!(split_kv(l.body), Some(("extends", _)) | Some(("autofields", "true")))
    });
    for (n, raw) in lines.iter().enumerate() {
        let Some(l) = parse_line(raw) else { continue };
        let Some((key, value)) = split_kv(l.body) else {
            // A block list item under groups.<g>.fields.
            if raw.trim_start().starts_with("- ") && !lenient && !declared.is_empty() {
                let path = parents(&lines, n, l.indent);
                if path.len() == 3 && path[0] == "groups" && path[2] == "fields" {
                    let name = l.body.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']);
                    if !name.is_empty() && !declared.iter().any(|d| d == name) {
                        let from = raw[..l.start].chars().count();
                        out.push(warn(
                            range_of(n, from, from + name.chars().count()),
                            format!("'{name}' is not declared under fields:"),
                            "group-unknown-field",
                        ));
                    }
                }
            }
            continue;
        };
        let width = raw.chars().count();
        let key_range = range_of(n, l.start, l.start + key.chars().count());
        let path = parents(&lines, n, l.indent);
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        match path.as_slice() {
            [] => {
                if !VIEW_KEYS.contains(&key) {
                    out.push(warn(key_range, format!("Unknown view descriptor key '{key}': the reader ignores it"), "unknown-key"));
                }
                match key {
                    "view" => {
                        has_view = true;
                        if !value.is_empty() && !VIEWS.contains(&value) {
                            out.push(info(
                                range_of(n, l.start, width),
                                format!("Unknown view type '{value}' (known: {}); a custom type needs its own registration", VIEWS.join(", ")),
                                "unknown-view",
                            ));
                        }
                    }
                    "beanClass" => {
                        has_bean = true;
                        if let Some(p) = &project {
                            if !value.is_empty() && java::find_class(p, value).is_none() {
                                out.push(info(
                                    range_of(n, raw.find(value).unwrap_or(l.start), width),
                                    format!("Class '{value}' not found in the project (it may come from a dependency)"),
                                    "bean-class-not-found",
                                ));
                            }
                        }
                    }
                    "extends" => has_extends = true,
                    "autofields" if value == "true" => out.push(warn(
                        range_of(n, l.start, width),
                        "autofields: true exposes every property, including internal ones; list the fields instead".into(),
                        "autofields",
                    )),
                    _ => {}
                }
            }
            ["fields"] => {
                checked += 1;
                if let (Some(c), Some(p), true) = (&class, &project, checked <= MAX_PROPERTY_CHECKS) {
                    if let Some(msg) = missing_property(p, c, key) {
                        out.push(info(key_range, msg, "unknown-property"));
                    }
                }
            }
            ["fields", field] if key == "component" && value.eq_ignore_ascii_case("crudview") => {
                let single = class.as_ref().zip(project.as_ref()).and_then(|(c, p)| field_property(p, c, field)).is_some_and(|p| !p.many);
                if single && field_value(&lines, field, &["params", "genericType"]).is_none() {
                    out.push(warn(
                        range_of(n, l.start, width),
                        format!("crudview needs a collection: '{field}' is not one (or set params.genericType)"),
                        "crudview-not-collection",
                    ));
                }
            }
            ["fields", _] if !FIELD_KEYS.contains(&key) => {
                out.push(warn(key_range, format!("Unknown field key '{key}': the reader ignores it"), "unknown-key"));
            }
            ["groups", _] if !GROUP_KEYS.contains(&key) => {
                out.push(warn(key_range, format!("Unknown group key '{key}'"), "unknown-key"));
            }
            ["groups", _] if key == "fields" && !lenient && !declared.is_empty() => {
                // Flow list on the same line: each name must be a declared field.
                let list_at = l.start + l.body.find(':').map_or(0, |i| i + 1);
                for (name, off) in list_items(&raw[list_at..]) {
                    if !declared.iter().any(|d| d == name) {
                        let from = raw[..list_at + off].chars().count();
                        out.push(warn(
                            range_of(n, from, from + name.chars().count()),
                            format!("'{name}' is not declared under fields:"),
                            "group-unknown-field",
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if !lines.is_empty() {
        let first = range_of(0, 0, lines[0].chars().count());
        if !has_view {
            out.push(warn(first, "Descriptor without 'view:' (form, table, tree, crud, json, entityfilters…)".into(), "missing-view"));
        } else if !has_bean && !has_extends {
            out.push(warn(first, "Descriptor without 'beanClass:' (and no 'extends:')".into(), "missing-bean-class"));
        }
    }
    out
}

/// A message when a (possibly dotted) field path does not exist on `class`. Virtual fields
/// (bound by `path`/`bindings`) are legitimate, so this is only informational, and only when the
/// owner's source was read (framework base types are partial).
fn missing_property(project: &openidea_plugin::Project, class: &str, path: &str) -> Option<String> {
    java::find_class(project, class)?;
    let mut ty = class.to_owned();
    for seg in path.split('.') {
        let props = java::properties(project, &ty, 6);
        match props.into_iter().find(|p| p.name == seg) {
            Some(p) => ty = p.ty,
            None => {
                java::find_class(project, &ty)?;
                return Some(format!("'{seg}' is not a property of {}", ty.rsplit('.').next().unwrap_or(&ty)));
            }
        }
    }
    None
}

/// Quick fix: `autofields: true` → `false`.
pub fn code_actions(doc: &Document, selection: Range) -> Vec<CodeAction> {
    let Some(raw) = doc.text.lines().nth(selection.start.line as usize) else { return Vec::new() };
    let Some(l) = parse_line(raw) else { return Vec::new() };
    if l.indent != 0 || split_kv(l.body) != Some(("autofields", "true")) {
        return Vec::new();
    }
    let colon = raw.find(':').unwrap_or(0);
    let from = colon + 1 + raw[colon + 1..].find("true").unwrap_or(0);
    vec![CodeAction {
        title: "Set autofields: false".into(),
        kind: Some("quickfix".into()),
        preferred: true,
        edits: vec![(
            doc.path.clone(),
            vec![TextEdit { range: range_of(selection.start.line as usize, from, from + 4), text: "false".into() }],
        )],
        data: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    const BOOK: &str = "package com.acme.domain;\npublic class Book extends BaseEntity {\n    private String title;\n    private Author author;\n    private List<Review> reviews;\n}\n";
    const AUTHOR: &str = "package com.acme.domain;\npublic class Author {\n    private String name;\n    private Country country;\n}\n";
    const COUNTRY: &str = "package com.acme.domain;\npublic class Country {\n    private String code;\n}\n";

    fn setup() -> MockHost {
        let host = MockHost::install();
        host.add_file("src/main/java/com/acme/domain/Book.java", BOOK);
        host.add_file("src/main/java/com/acme/domain/Author.java", AUTHOR);
        host.add_file("src/main/java/com/acme/domain/Country.java", COUNTRY);
        host.add_file("pom.xml", "<project/>");
        host
    }

    fn doc(text: &str) -> Document {
        Document {
            path: "/project/src/main/resources/META-INF/descriptors/BookForm.yml".into(),
            language: "yaml".into(),
            version: 1,
            text: text.into(),
        }
    }

    /// Completion labels at the end of the last line of `text`.
    fn at_end(text: &str) -> Vec<String> {
        let last = text.lines().count() - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        complete(&doc(text), Position::new(last as u32, col)).into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn crud_tree_keys_complete_and_are_not_reported() {
        let h = setup();
        h.add_file(
            "src/main/java/com/acme/domain/Category.java",
            "package com.acme.domain;\npublic class Category {\n    private String name;\n    private Category parent;\n}\n",
        );
        let keys = at_end("view: crud\nda");
        for want in ["dataSetView", "parentName", "formView"] {
            assert!(keys.contains(&want.to_string()), "{want} in {keys:?}");
        }
        assert!(at_end("view: crud\ndataSetView: ").contains(&"tree".to_string()));
        assert_eq!(at_end("view: crud\nbeanClass: com.acme.domain.Category\nparentName: "), ["parent"]);
        let found = diagnostics(&doc("view: crud\nbeanClass: com.acme.domain.Category\ndataSetView: tree\nparentName: parent\n"));
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn crudview_fields_complete_their_params_and_need_a_collection() {
        let h = setup();
        h.add_file(
            "src/main/java/com/acme/domain/Review.java",
            "package com.acme.domain;\npublic class Review {\n    private Book book;\n    private String text;\n}\n",
        );
        let head = "view: form\nbeanClass: com.acme.domain.Book\nfields:\n  reviews:\n    component: crudview\n    params:\n      ";
        assert!(at_end(&format!("{head}in")).contains(&"inplace".to_string()));
        assert!(at_end(&format!("{head}inplace: ")).contains(&"true".to_string()));
        assert_eq!(at_end(&format!("{head}parentName: ")), ["book"]);
        assert!(!at_end("view: form\nfields:\n  title:\n    params:\n      in").contains(&"inplace".to_string()));
        let codes = |field: &str, extra: &str| {
            let text = format!("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  {field}:\n    component: crudview\n{extra}");
            diagnostics(&doc(&text)).len()
        };
        assert_eq!(codes("reviews", ""), 0);
        assert_eq!(codes("title", ""), 1);
        assert_eq!(codes("title", "    params:\n      genericType: com.acme.domain.Review\n"), 0);
    }

    #[test]
    fn params_offer_the_settable_properties_of_the_component() {
        let h = setup();
        h.add_file(
            "src/main/java/com/acme/ui/Stars.java",
            "package com.acme.ui;\nimport org.zkoss.zul.Div;\npublic class Stars extends Div {\n    public void setMax(int max) {}\n    public void setHalf(boolean half) {}\n}\n",
        );
        let head = |line: &str| format!("view: form\nfields:\n  title:\n    {line}\n    params:\n      ");
        for line in ["componentClass: com.acme.ui.Stars", "component: Stars"] {
            let keys = at_end(&format!("{}m", head(line)));
            for want in ["max", "half", "sclass", "span"] {
                assert!(keys.contains(&want.to_string()), "{line}: {want} in {keys:?}");
            }
        }
        assert_eq!(at_end(&format!("{}half: ", head("component: Stars"))), ["true", "false"]);
        let zk = at_end(&format!("{}m", head("component: textbox")));
        assert!(zk.contains(&"maxlength".to_string()) && !zk.contains(&"onChange".to_string()), "{zk:?}");
        let dynamia = at_end(&format!("{}m", head("component: entityrefpicker")));
        assert!(dynamia.len() > 20, "{dynamia:?}");
    }

    #[test]
    fn top_level_keys_and_view_values() {
        let _h = setup();
        assert!(at_end("vi").contains(&"view".to_string()));
        assert!(at_end("view: ").contains(&"form".to_string()));
    }

    #[test]
    fn fields_offers_the_bean_properties_and_inherited_ones() {
        let _h = setup();
        let labels = at_end("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  ");
        for want in ["title", "author", "reviews", "id", "creationDate"] {
            assert!(labels.contains(&want.to_string()), "{want} in {labels:?}");
        }
        assert!(labels.contains(&"author.".to_string()), "reference fields offer their sub-properties");
        let kinds: std::collections::HashMap<_, _> = complete(
            &doc("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  "),
            Position::new(3, 2),
        )
        .into_iter()
        .map(|i| (i.label, i.kind))
        .collect();
        assert_eq!(kinds["title"], Some(CompletionKind::Text));
        assert_eq!(kinds["author"], Some(CompletionKind::Class));
        assert_eq!(kinds["reviews"], Some(CompletionKind::Interface));
        assert_eq!(kinds["creationDate"], Some(CompletionKind::Event));
        assert_eq!(kinds["id"], Some(CompletionKind::Unit));
        assert!(!labels.contains(&"title.".to_string()));
    }

    #[test]
    fn dotted_paths_walk_sub_properties() {
        let _h = setup();
        let labels = at_end("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  author.");
        assert!(labels.contains(&"author.name".to_string()), "{labels:?}");
        assert!(labels.contains(&"author.country.".to_string()), "{labels:?}");
        let deeper = at_end("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  author.country.");
        assert!(deeper.contains(&"author.country.code".to_string()), "{deeper:?}");
    }

    #[test]
    fn field_keys_values_and_no_bean_class() {
        let _h = setup();
        let keys = at_end("view: form\nbeanClass: Book\nfields:\n  title:\n    ");
        assert!(keys.contains(&"component".to_string()) && keys.contains(&"params".to_string()));
        assert!(at_end("view: form\nbeanClass: Book\nfields:\n  title:\n    component: ").contains(&"entityrefpicker".to_string()));
        assert!(at_end("view: form\nfields:\n  ").is_empty(), "no beanClass: nothing to offer");
    }

    #[test]
    fn bean_class_completes_project_classes() {
        let _h = setup();
        let labels = at_end("view: form\nbeanClass: ");
        assert!(labels.contains(&"com.acme.domain.Book".to_string()), "{labels:?}");
    }

    fn codes(text: &str) -> Vec<String> {
        diagnostics(&doc(text)).into_iter().filter_map(|d| d.code).collect()
    }

    #[test]
    fn checks_keys_views_autofields_and_properties() {
        let _h = setup();
        assert!(codes("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  title:\n").is_empty());
        let c = codes("view: forma\nbeanClass: com.acme.domain.Book\nautofields: true\nlabl: x\nfields:\n  nope:\n  title:\n    colour: red\n");
        for want in ["unknown-view", "autofields", "unknown-key", "unknown-property"] {
            assert!(c.contains(&want.to_string()), "{want} in {c:?}");
        }
        assert_eq!(c.iter().filter(|x| *x == "unknown-key").count(), 2);
        assert!(codes("beanClass: com.acme.domain.Book\n").contains(&"missing-view".to_string()));
        assert!(codes("view: form\n").contains(&"missing-bean-class".to_string()));
        assert!(!codes("view: form\nextends: parent\n").contains(&"missing-bean-class".to_string()));
        assert!(codes("view: form\nbeanClass: com.acme.Missing\n").contains(&"bean-class-not-found".to_string()));
        let d = diagnostics(&doc("view: form\nbeanClass: com.acme.domain.Book\nfields:\n  author.age:\n"));
        assert!(d.iter().any(|d| d.message.contains("'age' is not a property of Author")), "{d:?}");
    }

    #[test]
    fn the_autofields_quick_fix_edits_the_value() {
        let d = doc("view: form\nautofields: true\n");
        let actions = code_actions(&d, Range::new(Position::new(1, 0), Position::new(1, 0)));
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].edits[0].1[0].range, range_of(1, 12, 16));
        assert!(code_actions(&d, Range::new(Position::new(0, 0), Position::new(0, 0))).is_empty());
        // `true` in a trailing comment is left alone.
        let d = doc("autofields: true # keep true\n");
        let a = code_actions(&d, Range::new(Position::new(0, 0), Position::new(0, 0)));
        assert_eq!(a[0].edits[0].1[0].range, range_of(0, 12, 16));
    }

    #[test]
    fn no_completion_in_comments_and_on_an_empty_last_line() {
        let _h = setup();
        assert!(at_end("# vi").is_empty());
        let labels = complete(&doc("view: form\n"), Position::new(1, 0));
        assert!(labels.iter().any(|i| i.label == "beanClass"));
    }

    #[test]
    fn class_names_with_glob_characters_are_refused() {
        let _h = setup();
        let project = java::project_for("/project/x.yml").unwrap();
        assert!(java::find_class(&project, "com.acme.*").is_none());
        assert!(java::find_class(&project, "com.acme.{Book,Author}").is_none());
        assert!(java::find_class(&project, "com.acme.domain.Book").is_some());
    }

    fn def_at(text: &str) -> Vec<(String, u32)> {
        let (before, after) = text.split_once('|').unwrap();
        let line = before.matches('\n').count() as u32;
        let col = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
        definition(&doc(&format!("{before}{after}")), Position::new(line, col))
            .into_iter()
            .map(|l| (l.path, l.range.start.line))
            .collect()
    }

    #[test]
    fn customizers_and_component_classes_complete_with_the_matching_names_first() {
        let h = setup();
        h.add_file("src/main/java/com/acme/BookFormViewCustomizer.java", "package com.acme;\npublic class BookFormViewCustomizer {}\n");
        h.add_file("src/main/java/com/acme/StarComponent.java", "package com.acme;\npublic class StarComponent {}\n");
        let d = doc("view: form\ncustomizer: ");
        let items = complete(&d, Position::new(1, 12));
        let c = items.iter().find(|i| i.label == "com.acme.BookFormViewCustomizer").unwrap();
        let other = items.iter().find(|i| i.label == "com.acme.StarComponent").unwrap();
        assert!(c.sort_text < other.sort_text, "Customizer names come first");
        let d = doc("view: form\nbeanClass: Book\nfields:\n  title:\n    componentClass: ");
        let items = complete(&d, Position::new(4, 20));
        let star = items.iter().find(|i| i.label == "com.acme.StarComponent").unwrap();
        let cust = items.iter().find(|i| i.label == "com.acme.BookFormViewCustomizer").unwrap();
        assert!(star.sort_text < cust.sort_text, "Component names come first");
    }

    #[test]
    fn ctrl_click_goes_to_classes_and_fields() {
        let h = setup();
        h.add_file("src/main/java/com/acme/BookFormViewCustomizer.java", "package com.acme;\n\npublic class BookFormViewCustomizer {}\n");
        let book = "/project/src/main/java/com/acme/domain/Book.java";
        let author = "/project/src/main/java/com/acme/domain/Author.java";
        let country = "/project/src/main/java/com/acme/domain/Country.java";
        assert_eq!(def_at("view: form\nbeanClass: com.acme.domain.Bo|ok\n"), [(book.into(), 1)]);
        assert_eq!(
            def_at("view: form\nbeanClass: com.acme.domain.Book\ncustomizer: com.acme.BookFormViewCusto|mizer\n"),
            [("/project/src/main/java/com/acme/BookFormViewCustomizer.java".into(), 2)]
        );
        let head = "view: form\nbeanClass: com.acme.domain.Book\nfields:\n";
        assert_eq!(def_at(&format!("{head}  ti|tle:\n")), [(book.into(), 2)]);
        assert_eq!(def_at(&format!("{head}  author.cou|ntry.code:\n")), [(author.into(), 3)]);
        assert_eq!(def_at(&format!("{head}  author.country.co|de:\n")), [(country.into(), 2)]);
        assert_eq!(def_at(&format!("{head}  au|thor.country.code:\n")), [(book.into(), 3)]);
        assert!(def_at(&format!("{head}  nope|:\n")).is_empty());
        assert!(def_at("view: fo|rm\n").is_empty());
    }

    const GROUPED: &str = "view: form\nbeanClass: com.acme.domain.Book\nfields:\n  title:\n  price:\n    params: { span: 2 }\n  buyDate:\ngroups:\n  details:\n    label: Book Details\n";

    #[test]
    fn group_fields_complete_from_the_declared_fields() {
        let _h = setup();
        let labels = at_end(&format!("{GROUPED}    fields: [ "));
        assert_eq!(labels, ["title", "price", "buyDate"], "declared fields only, not their params");
        let after_one = at_end(&format!("{GROUPED}    fields: [ buyDate, pr"));
        assert_eq!(after_one, ["title", "price"], "names already in the list are left out");
        let text = format!("{GROUPED}    fields: [ buyDate, pr");
        let last = text.lines().count() as u32 - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        let items = complete(&doc(&text), Position::new(last, col));
        assert_eq!(items[0].replace.unwrap().start.character, col - 2, "replaces what was typed after the comma");
        // block list, hidden and sortFields
        assert_eq!(at_end(&format!("{GROUPED}    fields:\n      - ")), ["title", "price", "buyDate"]);
        assert_eq!(at_end(&format!("{}hidden: [ ", "view: form\nfields:\n  a:\n  b:\n")), ["a", "b"]);
        assert_eq!(at_end("view: form\nfields:\n  a:\n  b:\nsortFields:\n  - "), ["a", "b"]);
        assert!(at_end("view: form\ngroups:\n  g:\n    fields: [ ").is_empty(), "nothing declared");
    }

    #[test]
    fn group_fields_must_be_declared() {
        let _h = setup();
        let c = |t: &str| diagnostics(&doc(t)).into_iter().filter(|d| d.code.as_deref() == Some("group-unknown-field")).collect::<Vec<_>>();
        assert!(c(&format!("{GROUPED}    fields: [ title, price ]\n")).is_empty());
        let d = c(&format!("{GROUPED}    fields: [ title, nope ]\n"));
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("'nope'"));
        assert_eq!((d[0].range.start.line, d[0].range.start.character), (10, 21));
        let block = c(&format!("{GROUPED}    fields:\n      - title\n      - ghost\n"));
        assert_eq!(block.len(), 1);
        assert!(block[0].message.contains("'ghost'"));
        // inherited or auto fields can name fields the file does not declare
        assert!(c(&format!("extends: parent\n{GROUPED}    fields: [ nope ]\n")).is_empty());
    }
}

