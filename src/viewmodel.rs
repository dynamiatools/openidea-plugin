//! ZK MVVM in ZUL files: `viewModel="@id('vm') @init('pkg.MyViewModel')"` binds the id `vm` to a
//! class. Inside attribute values this completes the class in `@init('…')`, the ViewModel's
//! properties and sub-properties after `vm.` (`@bind(vm.messages)`), and the command names in
//! `@command('…')` and `@global-command('…')`.
// shortcut: text scan of attribute values (no XML parser); only `viewModel=` declares ids, so a
// `form="@id('fx')"` or a `var`/`each` variable is not resolved. Revisit with a ZUL parser.

use crate::descriptor::property_kind;
use crate::java;
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document};
use openidea_plugin::{Location, Position, Range};

/// Byte offset of `at` (UTF-16 column) in `text`, if the line exists.
pub(crate) fn offset_of(text: &str, at: Position) -> Option<usize> {
    let mut start = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n as u32 == at.line {
            let mut units = 0;
            for (i, c) in line.char_indices() {
                if units >= at.character {
                    return Some(start + i);
                }
                units += c.len_utf16() as u32;
            }
            return Some(start + line.trim_end_matches(['\n', '\r']).len());
        }
        start += line.len();
    }
    (at.line as usize == text.split_inclusive('\n').count() && at.character == 0).then_some(text.len())
}

/// The attribute value the cursor is inside: the text of the value before the cursor.
fn value_before_cursor(text: &str, offset: usize) -> Option<String> {
    let head = &text[..offset];
    let tag = &head[head.rfind('<')?..];
    let mut quote: Option<char> = None;
    let mut value_start = 0;
    for (i, c) in tag.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    value_start = i + 1;
                }
                '>' => return None,
                _ => {}
            },
        }
    }
    quote?;
    tag[..value_start - 1].trim_end().strip_suffix('=')?;
    Some(tag[value_start..].to_owned())
}

/// `(id, class)` of every `viewModel="@id('vm') @init('pkg.Class')"` with the offset where it starts.
fn view_models(text: &str) -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("viewModel=") {
        let at = from + i;
        from = at + "viewModel=".len();
        let rest = &text[from..];
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let value = &rest[1..];
        let value = &value[..value.find(q).unwrap_or(value.len())];
        if let (Some(id), Some(class)) = (quoted_arg(value, "@id("), quoted_arg(value, "@init(")) {
            out.push((id, class, at));
        }
    }
    out
}

/// The quoted argument of `call` in `value`: `@id('vm')` → `vm`.
fn quoted_arg(value: &str, call: &str) -> Option<String> {
    let rest = value[value.find(call)? + call.len()..].trim_start();
    let rest = rest.strip_prefix(['\'', '"'])?;
    let end = rest.find(['\'', '"'])?;
    Some(rest[..end].to_owned())
}

/// The partial word being typed inside `call('…`, with no closing quote yet.
fn open_arg<'a>(value: &'a str, call: &str) -> Option<&'a str> {
    let rest = value[value.rfind(call)? + call.len()..].trim_start();
    let rest = rest.strip_prefix(['\'', '"'])?;
    rest.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '-')).then_some(rest)
}

fn utf16(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

fn replacing(items: Vec<CompletionItem>, partial: &str, at: Position) -> Vec<CompletionItem> {
    let range = Range::new(Position::new(at.line, at.character.saturating_sub(utf16(partial))), at);
    items
        .into_iter()
        .map(|mut i| {
            i.replace = Some(range);
            i.filter_text = Some(i.label.clone());
            i
        })
        .collect()
}

/// ZK binding annotations: (name, snippet, what it does).
const ANNOTATIONS: &[(&str, &str, &str)] = &[
    ("@bind", "@bind($1)", "two-way binding (load and save)"),
    ("@load", "@load($1)", "one-way binding, ViewModel to component"),
    ("@save", "@save($1)", "one-way binding, component to ViewModel"),
    ("@command", "@command('$1')", "run a @Command method"),
    ("@global-command", "@global-command('$1')", "run a @GlobalCommand method"),
    ("@init", "@init($1)", "create the ViewModel / initialize a binding"),
    ("@id", "@id('$1')", "name of the ViewModel or form"),
    ("@validator", "@validator($1)", "validate before saving"),
    ("@converter", "@converter($1)", "convert between model and component"),
    ("@template", "@template($1)", "template chosen per item"),
    ("@ref", "@ref($1)", "reference to a binding expression"),
    ("@global-bind", "@global-bind($1)", "two-way binding to a global value"),
];

/// Parameters that follow the expression of a binding annotation: `@save(vm.x, before='cmd')`.
const BINDING_PARAMS: &[&str] = &["before", "after", "validator", "converter"];

/// A loop variable in scope: its name and the class of one item.
struct LoopVar {
    name: String,
    class: String,
}

/// `forEach="@load(vm.items)"` or `model="@load(vm.items)"` before the cursor defines the items;
/// the variable is the `var` of a `<template>` after it, or ZK's default `each`.
// shortcut: the nearest preceding attribute wins; closed elements are not tracked, so a loop that
// ended earlier in the file can still be taken for the one in scope.
fn loop_var(before: &str, project: &openidea_plugin::Project, models: &[(String, String, usize)]) -> Option<LoopVar> {
    let mut best: Option<(usize, usize)> = None;
    for pat in ["forEach=\"@load(", "forEach='@load(", "model=\"@load(", "model=\"@bind(", "model='@load(", "model='@bind("] {
        if let Some(i) = before.rfind(pat) {
            if best.is_none_or(|(b, _)| i > b) {
                best = Some((i, i + pat.len()));
            }
        }
    }
    let (at, args) = best?;
    let expr = before[args..].split(')').next()?.trim();
    let segments: Vec<&str> = expr.split('.').collect();
    let (_, class, _) = models.iter().find(|m| m.0 == segments[0])?;
    let item = java::type_of_path(project, class, &segments[1..])?;
    let name = before[at..]
        .find("<template")
        .and_then(|t| {
            let tag = &before[at + t..];
            let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
            quoted_after(tag, "var=")
        })
        .unwrap_or_else(|| "each".to_owned());
    Some(LoopVar { name, class: item })
}

fn quoted_after(text: &str, key: &str) -> Option<String> {
    let rest = text[text.find(key)? + key.len()..].strip_prefix(['"', '\''])?;
    Some(rest[..rest.find(['"', '\''])?].to_owned())
}

/// The class a root name (`vm`, `each`, a template `var`) stands for.
fn root_class(
    name: &str,
    models: &[(String, String, usize)],
    looped: &Option<LoopVar>,
) -> Option<String> {
    if let Some(l) = looped {
        if l.name == name {
            return Some(l.class.clone());
        }
    }
    models.iter().find(|m| m.0 == name).map(|m| m.1.clone())
}

/// The binding annotation the cursor is inside, and the arguments typed after its `(`.
fn enclosing_call(value: &str) -> Option<(&str, &str)> {
    let at = value.rfind('@')?;
    let open = at + value[at..].find('(')?;
    let name = &value[at..open];
    let args = &value[open + 1..];
    let depth = args.matches('(').count() as i64 - args.matches(')').count() as i64;
    (depth >= 0 && !args.contains(')') || depth > 0).then_some((name, args))
}

pub fn complete(doc: &Document, at: Position) -> Vec<CompletionItem> {
    let Some(offset) = offset_of(&doc.text, at) else { return Vec::new() };
    let Some(value) = value_before_cursor(&doc.text, offset) else { return Vec::new() };
    java::clear_cache();

    // `@bi|`: the binding annotations (no project needed).
    if let Some(i) = value.rfind('@') {
        let partial = &value[i..];
        if partial[1..].chars().all(|c| c.is_alphanumeric() || c == '-') {
            let items = ANNOTATIONS
                .iter()
                .map(|(name, snippet, what)| {
                    let mut item = CompletionItem::new(name, CompletionKind::Keyword);
                    item.insert_text = (*snippet).into();
                    item.snippet = true;
                    item.detail = Some((*what).into());
                    item
                })
                .collect();
            return replacing(items, partial, at);
        }
    }

    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    let models = view_models(&doc.text);

    // @init('pkg.Cl|': the project's classes, ViewModels first.
    if let Some(partial) = open_arg(&value, "@init(") {
        let items = java::class_names(&project, 2000)
            .into_iter()
            .map(|(simple, fqn)| {
                let mut i = CompletionItem::new(&fqn, CompletionKind::Class);
                i.detail = Some(simple.clone());
                let first = if simple.ends_with("ViewModel") || simple.ends_with("VM") { "0" } else { "1" };
                i.sort_text = Some(format!("{first}{fqn}"));
                i
            })
            .collect();
        return replacing(items, partial, at);
    }

    // The ViewModel in scope: the nearest viewModel= before the cursor, or the first one.
    let model = models.iter().rev().find(|m| m.2 < offset).or(models.first());

    // @command('sen|' and @global-command('…'.
    for (call, global) in [("@command(", false), ("@global-command(", true)] {
        if let Some(partial) = open_arg(&value, call) {
            let Some((_, class, _)) = model else { return Vec::new() };
            let items = java::commands(&project, class, 6)
                .into_iter()
                .filter(|c| c.global == global)
                .map(|c| {
                    let mut i = CompletionItem::new(&c.name, CompletionKind::Method);
                    i.detail = Some(if global { "@GlobalCommand" } else { "@Command" }.into());
                    i
                })
                .collect();
            return replacing(items, partial, at);
        }
    }

    let looped = loop_var(&doc.text[..offset], &project, &models);

    // The word being typed: `vm`, `vm.sel`, `each.na`.
    let start = value.rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '$'))).map_or(0, |i| {
        i + value[i..].chars().next().map_or(1, char::len_utf8)
    });
    let expr = &value[start..];
    let segments: Vec<&str> = expr.split('.').collect();

    if segments.len() == 1 {
        let Some((call, args)) = enclosing_call(&value) else { return Vec::new() };
        if !matches!(call, "@bind" | "@load" | "@save" | "@global-bind" | "@ref") {
            return Vec::new();
        }
        let mut items: Vec<CompletionItem> = Vec::new();
        if args.contains(',') {
            // `@save(vm.x, be|`: the parameters of a binding.
            items.extend(BINDING_PARAMS.iter().map(|p| {
                let mut i = CompletionItem::new(p, CompletionKind::Property);
                i.insert_text = format!("{p}='$1'");
                i.snippet = true;
                i
            }));
        } else {
            // `@bind(v|`: the names an expression can start with.
            for (id, class, _) in &models {
                let mut i = CompletionItem::new(id, CompletionKind::Variable);
                i.detail = Some(class.rsplit('.').next().unwrap_or(class).to_owned());
                items.push(i);
            }
            if let Some(l) = &looped {
                let mut i = CompletionItem::new(&l.name, CompletionKind::Variable);
                i.detail = Some(l.class.rsplit('.').next().unwrap_or(&l.class).to_owned());
                items.push(i);
            }
        }
        return replacing(items, segments[0], at);
    }

    // vm.mess| and vm.selected.na|: the properties of the class bound to `vm` (or a loop variable).
    let Some(class) = root_class(segments[0], &models, &looped) else { return Vec::new() };
    let partial = segments[segments.len() - 1];
    let Some(props) = java::properties_at(&project, &class, &segments[1..segments.len() - 1]) else {
        return Vec::new();
    };
    let items = props
        .into_iter()
        .map(|p| {
            let mut i = CompletionItem::new(&p.name, property_kind(&p));
            i.detail = Some(if p.many { format!("{}[]", p.ty) } else { p.ty.clone() });
            i
        })
        .collect();
    replacing(items, partial, at)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$')
}

/// Go to Definition: the class in `@init('…')`, the class of `vm`, the declaration of the
/// property under the cursor in `vm.a.b`, or the method of `@command('…')`.
pub fn definition(doc: &Document, at: Position) -> Vec<Location> {
    let Some(offset) = offset_of(&doc.text, at) else { return Vec::new() };
    let Some(value) = value_before_cursor(&doc.text, offset) else { return Vec::new() };
    java::clear_cache();
    let Some(project) = java::project_for(&doc.path) else { return Vec::new() };
    let left = &value[value.rfind(|c: char| !is_word(c)).map_or(0, |i| i + value[i..].chars().next().map_or(1, char::len_utf8))..];
    let right: String = doc.text[offset..].chars().take_while(|c| is_word(*c)).collect();
    let token = format!("{left}{right}");
    if token.is_empty() {
        return Vec::new();
    }
    let prefix = value[..value.len() - left.len()].trim_end();
    let before_quote = prefix.strip_suffix(['\'', '"']).unwrap_or("").trim_end();
    let models = view_models(&doc.text);
    let model = models.iter().rev().find(|m| m.2 < offset).or(models.first());
    if before_quote.ends_with("@init(") {
        return java::locate_class(&project, &token).into_iter().collect();
    }
    if before_quote.ends_with("@command(") || before_quote.ends_with("@global-command(") {
        let Some((_, class, _)) = model else { return Vec::new() };
        return java::locate_command(&project, class, &token).into_iter().collect();
    }
    let segments: Vec<&str> = token.split('.').collect();
    let looped = loop_var(&doc.text[..offset], &project, &models);
    let Some(class) = root_class(segments[0], &models, &looped) else { return Vec::new() };
    let index = left.matches('.').count().min(segments.len() - 1);
    if index == 0 {
        return java::locate_class(&project, &class).into_iter().collect();
    }
    java::locate_property(&project, &class, &segments[1..=index]).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    const VM: &str = "package mybookstore.viewmodel;\n\npublic class PushTestViewModel extends BaseViewModel {\n    private List<Message> messages;\n    private Message selected;\n    private String status;\n\n    @Command\n    @NotifyChange(\"messages\")\n    public void send(@BindingParam(\"text\") String text) { }\n\n    @GlobalCommand\n    public void refresh() { }\n\n    public List<Message> getMessages() { return messages; }\n}\n";
    const BASE: &str = "package mybookstore.viewmodel;\npublic class BaseViewModel {\n    private boolean busy;\n    @Command public void reset() {}\n}\n";
    const MESSAGE: &str = "package mybookstore.domain;\npublic class Message {\n    private String text;\n    private Author author;\n}\n";
    const AUTHOR: &str = "package mybookstore.domain;\npublic class Author {\n    private String name;\n}\n";

    fn setup() -> MockHost {
        let h = MockHost::install();
        h.add_file("src/main/java/mybookstore/viewmodel/PushTestViewModel.java", VM);
        h.add_file("src/main/java/mybookstore/viewmodel/BaseViewModel.java", BASE);
        h.add_file("src/main/java/mybookstore/domain/Message.java", MESSAGE);
        h.add_file("src/main/java/mybookstore/domain/Author.java", AUTHOR);
        h.add_file("pom.xml", "<project/>");
        h
    }

    /// Completion labels at the `|` of `text`.
    fn at_bar(text: &str) -> Vec<String> {
        let (before, after) = text.split_once('|').unwrap();
        let line = before.matches('\n').count() as u32;
        let col = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
        let doc = Document {
            path: "/project/src/main/resources/web/push.zul".into(),
            language: "zul".into(),
            version: 1,
            text: format!("{before}{after}"),
        };
        complete(&doc, Position::new(line, col)).into_iter().map(|i| i.label).collect()
    }

    const HEAD: &str = "<window viewModel=\"@id('vm') @init('mybookstore.viewmodel.PushTestViewModel')\">\n";

    #[test]
    fn init_completes_project_classes_with_view_models_first() {
        let _h = setup();
        let labels = at_bar("<window viewModel=\"@id('vm') @init('mybook|\">");
        assert!(labels.contains(&"mybookstore.viewmodel.PushTestViewModel".to_string()), "{labels:?}");
        let doc = Document {
            path: "/project/a.zul".into(),
            language: "zul".into(),
            version: 1,
            text: "<window viewModel=\"@init('PushTest\">".into(),
        };
        let items = complete(&doc, Position::new(0, 34));
        let vm = items.iter().find(|i| i.label.ends_with("PushTestViewModel")).unwrap();
        assert!(vm.sort_text.as_deref().unwrap().starts_with('0'));
        assert_eq!(vm.replace.unwrap().start.character, 26, "replaces what was typed after the quote");
    }

    #[test]
    fn vm_dot_offers_the_view_model_properties_including_inherited() {
        let _h = setup();
        let labels = at_bar(&format!("{HEAD}  <label value=\"@bind(vm.|)\"/>"));
        for want in ["messages", "selected", "status", "busy"] {
            assert!(labels.contains(&want.to_string()), "{want} in {labels:?}");
        }
    }

    #[test]
    fn sub_properties_follow_the_property_types() {
        let _h = setup();
        let labels = at_bar(&format!("{HEAD}  <label value=\"@load(vm.selected.|)\"/>"));
        assert!(labels.contains(&"text".to_string()) && labels.contains(&"author".to_string()), "{labels:?}");
        let deeper = at_bar(&format!("{HEAD}  <label value=\"@load(vm.selected.author.na|)\"/>"));
        assert!(deeper.contains(&"name".to_string()), "{deeper:?}");
        let through_list = at_bar(&format!("{HEAD}  <label value=\"@bind(vm.messages.|)\"/>"));
        assert!(through_list.contains(&"text".to_string()), "{through_list:?}");
    }

    #[test]
    fn commands_are_split_by_kind_and_include_inherited() {
        let _h = setup();
        let c = at_bar(&format!("{HEAD}  <button onClick=\"@command('|')\"/>"));
        assert!(c.contains(&"send".to_string()) && c.contains(&"reset".to_string()), "{c:?}");
        assert!(!c.contains(&"refresh".to_string()));
        let g = at_bar(&format!("{HEAD}  <button onClick=\"@global-command('|')\"/>"));
        assert_eq!(g, ["refresh"]);
    }

    #[test]
    fn nothing_for_unknown_ids_plain_text_or_outside_a_value() {
        let _h = setup();
        assert!(at_bar(&format!("{HEAD}  <label value=\"@bind(other.|)\"/>")).is_empty());
        assert!(at_bar(&format!("{HEAD}  <label value=\"vm.|\"/>")).len() > 0, "any expression after vm.");
        assert!(at_bar(&format!("{HEAD}  <label |/>")).is_empty());
        assert!(at_bar("<label value=\"@bind(vm.|)\"/>").is_empty(), "no viewModel declared");
    }

    fn def_at(text: &str) -> Vec<(String, u32)> {
        let (before, after) = text.split_once('|').unwrap();
        let line = before.matches('\n').count() as u32;
        let col = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
        let doc = Document {
            path: "/project/src/main/resources/web/push.zul".into(),
            language: "zul".into(),
            version: 1,
            text: format!("{before}{after}"),
        };
        definition(&doc, Position::new(line, col)).into_iter().map(|l| (l.path, l.range.start.line)).collect()
    }

    #[test]
    fn ctrl_click_goes_to_classes_properties_and_commands() {
        let _h = setup();
        let vm = "/project/src/main/java/mybookstore/viewmodel/PushTestViewModel.java";
        assert_eq!(def_at("<window viewModel=\"@id('vm') @init('mybookstore.viewmodel.Push|TestViewModel')\">"), [(vm.into(), 2)]);
        assert_eq!(def_at(&format!("{HEAD}<label value=\"@bind(vm.mess|ages)\"/>")), [(vm.into(), 3)]);
        assert_eq!(def_at(&format!("{HEAD}<label value=\"@bind(v|m.messages)\"/>")), [(vm.into(), 2)]);
        assert_eq!(def_at(&format!("{HEAD}<button onClick=\"@command('se|nd')\"/>")), [(vm.into(), 9)]);
        let msg = "/project/src/main/java/mybookstore/domain/Message.java";
        let author = "/project/src/main/java/mybookstore/domain/Author.java";
        assert_eq!(def_at(&format!("{HEAD}<label value=\"@load(vm.selected.author|.name)\"/>")), [(msg.into(), 3)]);
        assert_eq!(def_at(&format!("{HEAD}<label value=\"@load(vm.selected.author.na|me)\"/>")), [(author.into(), 2)]);
        // an inherited property goes to the superclass
        assert_eq!(
            def_at(&format!("{HEAD}<label value=\"@bind(vm.bu|sy)\"/>")),
            [("/project/src/main/java/mybookstore/viewmodel/BaseViewModel.java".into(), 2)]
        );
        assert!(def_at(&format!("{HEAD}<label value=\"@bind(vm.nope|)\"/>")).is_empty());
    }

    #[test]
    fn annotations_complete_with_snippets_and_replace_the_at_sign() {
        let _h = setup();
        let doc = Document {
            path: "/project/a.zul".into(),
            language: "zul".into(),
            version: 1,
            text: "<label value=\"@bi\"/>".into(),
        };
        let items = complete(&doc, Position::new(0, 16));
        let bind = items.iter().find(|i| i.label == "@bind").unwrap();
        assert_eq!((bind.insert_text.as_str(), bind.snippet), ("@bind($1)", true));
        assert_eq!(bind.replace.unwrap().start.character, 14, "the range starts at the @");
        for want in ["@load", "@save", "@command", "@global-command", "@init", "@id", "@validator", "@converter"] {
            assert!(items.iter().any(|i| i.label == want), "{want}");
        }
        let cmd = items.iter().find(|i| i.label == "@command").unwrap();
        assert_eq!(cmd.insert_text, "@command('$1')");
        // also at the start of the value, with nothing else typed
        assert!(at_bar("<button onClick=\"@|\"/>").contains(&"@command".to_string()));
    }

    #[test]
    fn expressions_start_with_the_ids_and_continue_with_binding_parameters() {
        let _h = setup();
        let ids = at_bar(&format!("{HEAD}<label value=\"@bind(v|)\"/>"));
        assert_eq!(ids, ["vm"]);
        let params = at_bar(&format!("{HEAD}<textbox value=\"@save(vm.status, be|)\"/>"));
        for want in ["before", "after", "validator", "converter"] {
            assert!(params.contains(&want.to_string()), "{want} in {params:?}");
        }
        assert!(at_bar(&format!("{HEAD}<label value=\"@command(|)\"/>")).is_empty(), "not a binding annotation");
        assert!(at_bar(&format!("{HEAD}<label value=\"plain v|\"/>")).is_empty());
    }

    const LIST: &str = "<window viewModel=\"@id('vm') @init('mybookstore.viewmodel.PushTestViewModel')\">\n  <listbox model=\"@load(vm.messages)\">\n    <template name=\"model\" var=\"msg\">\n      <listitem><listcell label=\"@load(";

    #[test]
    fn loop_variables_expose_the_properties_of_one_item() {
        let _h = setup();
        let labels = at_bar(&format!("{LIST}msg.|)\"/>"));
        assert!(labels.contains(&"text".to_string()) && labels.contains(&"author".to_string()), "{labels:?}");
        let ids = at_bar(&format!("{LIST}m|)\"/>"));
        assert!(ids.contains(&"msg".to_string()) && ids.contains(&"vm".to_string()), "{ids:?}");
        let deeper = at_bar(&format!("{LIST}msg.author.na|)\"/>"));
        assert!(deeper.contains(&"name".to_string()), "{deeper:?}");
        // forEach without a template uses ZK's default variable
        let each = at_bar("<window viewModel=\"@id('vm') @init('mybookstore.viewmodel.PushTestViewModel')\"><label forEach=\"@load(vm.messages)\" value=\"@load(each.|)\"/>");
        assert!(each.contains(&"text".to_string()), "{each:?}");
        assert_eq!(
            def_at(&format!("{LIST}msg.te|xt)\"/>")),
            [("/project/src/main/java/mybookstore/domain/Message.java".into(), 2)]
        );
    }
}

