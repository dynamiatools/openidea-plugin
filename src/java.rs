//! A small Java scanner: the properties of a bean class (fields and getters), its superclass,
//! and lookup of classes in the open project. Enough for descriptor completion, not a parser.
// shortcut: no generics resolution beyond collection element types, no Lombok, no records;
// revisit when a project needs them (or when the IDE exposes its symbol index to plugins).

use openidea_plugin::{Location, Position, Project, Range, host};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prop {
    pub name: String,
    /// Simple or qualified type as written, collection wrappers already removed.
    pub ty: String,
    /// A `List<T>`, `Set<T>`, `Map<K, V>` or array: `ty` is the element type.
    pub many: bool,
}

/// Whether `ty` as written is a collection, a map or an array.
fn is_many(ty: &str) -> bool {
    let ty = ty.trim();
    ty.ends_with("[]")
        || ty.find('<').is_some_and(|a| {
            matches!(&ty[..a], "List" | "Set" | "Collection" | "Map" | "SortedSet" | "Iterable")
        })
}

/// A ZK MVVM command: a method annotated `@Command` or `@GlobalCommand`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub global: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaClass {
    pub package: String,
    pub name: String,
    pub extends: Option<String>,
    pub props: Vec<Prop>,
    pub commands: Vec<Command>,
    /// `public void setXxx(T x)`: the attributes a ZK component accepts.
    pub setters: Vec<Prop>,
    /// The file's text, for locating declarations.
    pub source: String,
}

/// Properties inherited from the framework's base entities, which live in jars.
fn framework_props(class: &str) -> Vec<Prop> {
    let p = |n: &str, t: &str| Prop { name: n.into(), ty: t.into(), many: false };
    match class.rsplit('.').next().unwrap_or(class) {
        "BaseEntity" | "BaseEntityWithJavaTimes" | "SimpleEntity" => vec![
            p("id", "Long"),
            p("remoteId", "Long"),
            p("version", "int"),
            p("creationDate", "LocalDate"),
            p("creationTime", "LocalTime"),
            p("creationTimestamp", "LocalDateTime"),
            p("creator", "String"),
            p("lastUpdate", "LocalDateTime"),
            p("lastUpdater", "String"),
        ],
        "BaseEntityUuid" | "SimpleEntityUuid" | "BaseEntityUuidWithJavaTimes" => {
            vec![p("id", "String"), p("creationTimestamp", "LocalDateTime"), p("creator", "String")]
        }
        _ => Vec::new(),
    }
}

const MODIFIERS: [&str; 9] =
    ["private", "public", "protected", "final", "transient", "volatile", "abstract", "synchronized", "default"];

/// Source text without comments, string and char literal contents.
fn blank(text: &str) -> String {
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            out.push(' ');
        } else if c == '"' || c == '\'' {
            out.push(c);
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            out.push(c);
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Removes `@Annotation(...)` (balanced) and `@Annotation`.
fn strip_annotations(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '@' && !b.get(i + 1).is_some_and(|c| c.is_whitespace()) {
            i += 1;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '.') {
                i += 1;
            }
            let mut j = i;
            while j < b.len() && b[j].is_whitespace() {
                j += 1;
            }
            if b.get(j) == Some(&'(') {
                let mut depth = 0;
                while j < b.len() {
                    if b[j] == '(' {
                        depth += 1;
                    } else if b[j] == ')' {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    j += 1;
                }
                i = j;
            }
            out.push(' ');
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// `List<Order>` → `Order`; `Map<K,V>` and arrays keep their last argument or element.
pub fn element_type(ty: &str) -> String {
    let ty = ty.trim().trim_end_matches("[]");
    match (ty.find('<'), ty.rfind('>')) {
        (Some(a), Some(z)) if z > a => {
            let outer = &ty[..a];
            let inner = ty[a + 1..z].rsplit(',').next().unwrap_or("").trim();
            if matches!(outer, "Optional" | "List" | "Set" | "Collection" | "Map" | "SortedSet" | "Iterable") {
                element_type(inner)
            } else {
                outer.to_owned()
            }
        }
        _ => ty.to_owned(),
    }
}

fn decapitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) if !c.clone().next().is_some_and(|n| n.is_uppercase()) => f.to_lowercase().collect::<String>() + c.as_str(),
        _ => s.to_owned(),
    }
}

pub fn parse(text: &str) -> JavaClass {
    let text = blank(text);
    let mut class = JavaClass::default();
    let mut depth = 0usize;
    let mut stmt = String::new();
    let mut header = String::new();
    let mut seen_class = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if depth == 0 && !seen_class {
                    let h = strip_annotations(&header);
                    if let Some(at) = h.find("class ").or_else(|| h.find("interface ")) {
                        let rest = &h[at..];
                        let mut words = rest.split_whitespace();
                        words.next();
                        class.name = words.next().unwrap_or("").split('<').next().unwrap_or("").to_owned();
                        if let Some(x) = rest.find(" extends ") {
                            class.extends = rest[x + 9..]
                                .split_whitespace()
                                .next()
                                .map(|n| n.split('<').next().unwrap_or(n).to_owned());
                        }
                        seen_class = true;
                    }
                    header.clear();
                } else if depth == 1 && is_method(&stmt) {
                    // Method with a body: a getter is recognised by its signature.
                    note_command(&stmt, &mut class);
                    note_setter(&strip_annotations(&stmt), &mut class);
                    note_method(&strip_annotations(&stmt), &mut class);
                    stmt.clear();
                } else if depth == 1 {
                    stmt.clear();
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    stmt.clear();
                }
            }
            ';' => {
                if depth == 0 {
                    if let Some(p) = header.trim().strip_prefix("package ") {
                        class.package = p.trim().to_owned();
                    }
                    header.clear();
                } else if depth == 1 {
                    if is_method(&stmt) {
                        note_method(&strip_annotations(&stmt), &mut class);
                    } else {
                        note_field(&stmt, &mut class);
                    }
                    stmt.clear();
                }
            }
            _ => {
                if depth == 0 {
                    header.push(c);
                } else if depth == 1 {
                    stmt.push(c);
                }
            }
        }
    }
    class
}

/// A declaration with `(` before any `=` once annotations are removed (`@Column(x) T f = g()` is a field).
fn is_method(stmt: &str) -> bool {
    strip_annotations(stmt).split('=').next().unwrap_or("").contains('(')
}

fn words(stmt: &str) -> Vec<String> {
    // Keep generics together: `Map<String, Order> m` is one type token.
    let s = strip_annotations(stmt);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut angle = 0;
    for c in s.chars() {
        match c {
            '<' => {
                angle += 1;
                cur.push(c);
            }
            '>' => {
                angle -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && angle == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c if c.is_whitespace() => {}
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn note_field(stmt: &str, class: &mut JavaClass) {
    let clean = strip_annotations(stmt);
    let decl = clean.split('=').next().unwrap_or("");
    let w = words(decl);
    if w.iter().any(|t| t == "static") {
        return;
    }
    let w: Vec<&String> = w.iter().filter(|t| !MODIFIERS.contains(&t.as_str())).collect();
    if w.len() == 2 {
        let name = w[1].trim_end_matches(',').to_owned();
        let ty = element_type(w[0]);
        let many = is_many(w[0]);
        if name.chars().all(|c| c.is_alphanumeric() || c == '_') && !class.props.iter().any(|p| p.name == name) {
            class.props.push(Prop { name, ty, many });
        }
    }
}

// shortcut: a command's alias (`@Command("alias")`) is not read (literals are blanked); the method
// name is offered, which is what ZK binds when there is no alias.
fn note_command(stmt: &str, class: &mut JavaClass) {
    let global = stmt.contains("@GlobalCommand");
    if !global && !stmt.contains("@Command") {
        return;
    }
    let clean = strip_annotations(stmt);
    let head = clean.split('(').next().unwrap_or("");
    let w = words(head);
    if let Some(name) = w.iter().rev().find(|t| !MODIFIERS.contains(&t.as_str())) {
        if name.chars().all(|c| c.is_alphanumeric() || c == '_') && !class.commands.iter().any(|c| c.name == *name) {
            class.commands.push(Command { name: name.clone(), global });
        }
    }
}

/// The label ZUL docs use for a Java type: `String` → `string`, `int` → `integer`…
pub fn type_label(ty: &str) -> String {
    let simple = ty.split('<').next().unwrap_or(ty).rsplit('.').next().unwrap_or(ty);
    match simple {
        "String" => "string".into(),
        "boolean" | "Boolean" => "boolean".into(),
        "int" | "Integer" | "long" | "Long" | "short" | "Short" | "byte" | "Byte" => "integer".into(),
        "double" | "Double" | "float" | "Float" | "BigDecimal" => "decimal".into(),
        "Class" => "class".into(),
        other => other.to_owned(),
    }
}

fn note_setter(stmt: &str, class: &mut JavaClass) {
    let head = stmt.split('(').next().unwrap_or("");
    let args = stmt.split('(').nth(1).unwrap_or("").split(')').next().unwrap_or("");
    let w = words(head);
    if w.iter().any(|t| t == "static") || !w.iter().any(|t| t == "public") {
        return;
    }
    let w: Vec<&String> = w.iter().filter(|t| !MODIFIERS.contains(&t.as_str())).collect();
    if w.len() != 2 || w[0] != "void" {
        return;
    }
    let Some(attr) = w[1].strip_prefix("set").filter(|r| r.chars().next().is_some_and(|c| c.is_uppercase())) else {
        return;
    };
    let param: Vec<String> = words(args).into_iter().filter(|t| t != "final").collect();
    if param.len() != 2 {
        return;
    }
    let name = decapitalize(attr);
    if !class.setters.iter().any(|p| p.name == name) {
        class.setters.push(Prop { name, ty: type_label(&param[0]), many: false });
    }
}

fn note_method(stmt: &str, class: &mut JavaClass) {
    let head = stmt.split('(').next().unwrap_or("");
    let args = stmt.split('(').nth(1).unwrap_or("").split(')').next().unwrap_or("");
    if !args.trim().is_empty() {
        return;
    }
    let w = words(head);
    if w.iter().any(|t| t == "static") {
        return;
    }
    let w: Vec<&String> = w.iter().filter(|t| !MODIFIERS.contains(&t.as_str())).collect();
    if w.len() != 2 {
        return;
    }
    let (ty, m) = (w[0], w[1]);
    let prop = m.strip_prefix("get").or_else(|| m.strip_prefix("is")).filter(|r| r.chars().next().is_some_and(|c| c.is_uppercase()));
    if let Some(rest) = prop {
        let name = decapitalize(rest);
        if ty != "void" && !class.props.iter().any(|p| p.name == name) {
            class.props.push(Prop { name, ty: element_type(ty), many: is_many(ty) });
        }
    }
}

fn project_of(path: &str) -> Option<Project> {
    host::projects()
        .ok()?
        .into_iter()
        .filter(|p| p.root().is_ok_and(|r| is_under(path, &r)))
        .max_by_key(|p| p.root().map(|r| r.len()).unwrap_or(0))
}

fn is_under(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || root.ends_with(['/', '\\']) || rest.starts_with(['/', '\\']))
}

pub fn project_for(doc_path: &str) -> Option<Project> {
    project_of(doc_path)
}

thread_local! {
    /// Classes already looked up during one provider call (cleared by [`clear_cache`]).
    static CACHE: std::cell::RefCell<std::collections::HashMap<String, Option<(String, JavaClass)>>> = Default::default();
}

/// Forget the classes read by the previous call; the project may have changed since.
pub fn clear_cache() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// The class named `name` (simple or qualified), searched in the project.
pub fn find_class(project: &Project, name: &str) -> Option<(String, JavaClass)> {
    if let Some(hit) = CACHE.with(|c| c.borrow().get(name).cloned()) {
        return hit;
    }
    let found = find_class_uncached(project, name);
    CACHE.with(|c| c.borrow_mut().insert(name.to_owned(), found.clone()));
    found
}

fn find_class_uncached(project: &Project, name: &str) -> Option<(String, JavaClass)> {
    let simple = name.rsplit('.').next()?;
    // The name comes from a YAML file and goes into a glob: letters, digits, `_` and `$` only.
    if simple.is_empty() || !simple.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
        return None;
    }
    let qualified = name.contains('.');
    let wanted = name.replace('.', "/") + ".java";
    let files = project.find_files(&format!("**/{simple}.java"), 20).ok()?;
    let path = files.iter().find(|f| qualified && f.replace('\\', "/").ends_with(&wanted)).or_else(|| files.first())?;
    let text = project.read_file(path).ok()?;
    let mut class = parse(&text);
    class.source = text;
    Some((path.clone(), class))
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn utf16(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

/// Where `name` is declared in `text`: a field (`call` false: followed by `;`, `=` or `,`) or a
/// method (`call` true: followed by `(`), after a type, in the first such place.
// shortcut: first textual match after a type token; overloads and fields named like local
// variables declared earlier in the file can win. Revisit with the IDE's Java symbol index.
fn declaration_range(text: &str, name: &str, call: bool) -> Option<Range> {
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        let mut from = 0;
        while let Some(i) = line[from..].find(name) {
            let (s, e) = (from + i, from + i + name.len());
            from = e;
            if line[..s].chars().next_back().is_some_and(is_ident) || line[e..].chars().next().is_some_and(is_ident) {
                continue;
            }
            let rest = line[e..].trim_start();
            let follows = if call { rest.starts_with('(') } else { rest.starts_with([';', '=', ',']) };
            let prev = line[..s].trim_end();
            let typed = prev.ends_with(|c: char| is_ident(c) || c == '>' || c == ']');
            let keyword = ["return", "new", "throw", "else"].iter().any(|k| prev.ends_with(k));
            if follows && typed && !keyword {
                let (a, b) = (utf16(&line[..s]), utf16(&line[..e]));
                return Some(Range::new(Position::new(n as u32, a), Position::new(n as u32, b)));
            }
        }
    }
    None
}

fn class_range(text: &str, name: &str) -> Range {
    for (n, line) in text.lines().enumerate() {
        for kw in ["class", "interface", "enum", "record"] {
            let marker = format!("{kw} {name}");
            if let Some(i) = line.find(&marker) {
                let s = i + kw.len() + 1;
                let e = s + name.len();
                if !line[e..].chars().next().is_some_and(is_ident) {
                    return Range::new(Position::new(n as u32, utf16(&line[..s])), Position::new(n as u32, utf16(&line[..e])));
                }
            }
        }
    }
    Range::default()
}

fn absolute(project: &Project, relative: &str) -> String {
    let root = project.root().unwrap_or_default();
    if relative.starts_with('/') || root.is_empty() {
        relative.to_owned()
    } else {
        format!("{}/{}", root.trim_end_matches(['/', '\\']), relative)
    }
}

/// The declaration of the class `name`.
pub fn locate_class(project: &Project, name: &str) -> Option<Location> {
    let (path, class) = find_class(project, name)?;
    Some(Location { path: absolute(project, &path), range: class_range(&class.source, &class.name) })
}

/// The class in the chain of `name` that declares property `seg`, with its declaration.
fn property_in_chain(project: &Project, name: &str, seg: &str) -> Option<(Location, Prop)> {
    let mut current = name.to_owned();
    for _ in 0..6 {
        let (path, class) = find_class(project, &current)?;
        if let Some(p) = class.props.iter().find(|p| p.name == seg) {
            let cap = seg[..1].to_uppercase() + &seg[1..];
            let range = declaration_range(&class.source, seg, false)
                .or_else(|| declaration_range(&class.source, &format!("get{cap}"), true))
                .or_else(|| declaration_range(&class.source, &format!("is{cap}"), true))
                .unwrap_or_default();
            return Some((Location { path: absolute(project, &path), range }, p.clone()));
        }
        current = class.extends.clone()?;
    }
    None
}

/// The declaration of the property reached by `path` from `class` (`["author", "name"]`).
pub fn locate_property(project: &Project, class: &str, path: &[&str]) -> Option<Location> {
    let mut ty = class.to_owned();
    let mut found = None;
    for seg in path.iter().filter(|s| !s.is_empty()) {
        let (loc, prop) = property_in_chain(project, &ty, seg)?;
        found = Some(loc);
        ty = prop.ty;
    }
    found
}

/// The declaration of the `@Command` method `name` in `class` or a superclass.
pub fn locate_command(project: &Project, class: &str, name: &str) -> Option<Location> {
    let mut current = class.to_owned();
    for _ in 0..6 {
        let (path, c) = find_class(project, &current)?;
        if c.commands.iter().any(|m| m.name == name) {
            let range = declaration_range(&c.source, name, true).unwrap_or_default();
            return Some(Location { path: absolute(project, &path), range });
        }
        current = c.extends.clone()?;
    }
    None
}

/// All properties of `name`, including inherited ones (own first), at most `depth` levels up.
pub fn properties(project: &Project, name: &str, depth: usize) -> Vec<Prop> {
    let mut out = Vec::new();
    let mut current = name.to_owned();
    for _ in 0..depth {
        match find_class(project, &current) {
            Some((_, class)) => {
                for p in class.props {
                    if !out.iter().any(|o: &Prop| o.name == p.name) {
                        out.push(p);
                    }
                }
                match class.extends {
                    Some(parent) => current = parent,
                    None => break,
                }
            }
            None => {
                for p in framework_props(&current) {
                    if !out.iter().any(|o: &Prop| o.name == p.name) {
                        out.push(p);
                    }
                }
                break;
            }
        }
    }
    out
}

/// The commands of `name` and its superclasses.
pub fn commands(project: &Project, name: &str, depth: usize) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::new();
    let mut current = name.to_owned();
    for _ in 0..depth {
        let Some((_, class)) = find_class(project, &current) else { break };
        for c in class.commands {
            if !out.iter().any(|o| o.name == c.name) {
                out.push(c);
            }
        }
        match class.extends {
            Some(parent) => current = parent,
            None => break,
        }
    }
    out
}

/// The setters of `name` and its superclasses in the project, and the first superclass whose
/// source is not in the project (a ZK or library class), as written.
pub fn setters_chain(project: &Project, name: &str) -> (Vec<Prop>, Option<String>) {
    let mut out: Vec<Prop> = Vec::new();
    let mut current = name.to_owned();
    for _ in 0..8 {
        let Some((_, class)) = find_class(project, &current) else { return (out, Some(current)) };
        for p in class.setters {
            if !out.iter().any(|o| o.name == p.name) {
                out.push(p);
            }
        }
        match class.extends {
            Some(parent) => current = parent,
            None => return (out, None),
        }
    }
    (out, None)
}

/// The type reached by `path` from `class` (`["selected", "author"]` → `Author`); `class` itself
/// for an empty path. Collections give their element type.
pub fn type_of_path(project: &Project, class: &str, path: &[&str]) -> Option<String> {
    let mut ty = class.to_owned();
    for seg in path.iter().filter(|s| !s.is_empty()) {
        ty = properties(project, &ty, 6).into_iter().find(|p| p.name == *seg)?.ty;
    }
    Some(ty)
}

/// Resolves `a.b.c` from `class`, returning the properties of the type reached after the
/// last complete segment (`customer.` → properties of Customer).
pub fn properties_at(project: &Project, class: &str, path: &[&str]) -> Option<Vec<Prop>> {
    let mut ty = class.to_owned();
    for seg in path {
        let props = properties(project, &ty, 6);
        ty = props.into_iter().find(|p| p.name == *seg)?.ty;
    }
    Some(properties(project, &ty, 6))
}

/// Fully qualified names of the project's Java classes, from their paths.
pub fn class_names(project: &Project, limit: u32) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for f in project.find_files("**/*.java", limit).unwrap_or_default() {
        let f = f.replace('\\', "/");
        let stem = f.rsplit('/').next().unwrap_or("").trim_end_matches(".java").to_owned();
        if stem.is_empty() || stem == "package-info" || stem == "module-info" {
            continue;
        }
        let fqn = ["src/main/java/", "src/test/java/", "src/"]
            .iter()
            .find_map(|root| f.split_once(root).map(|(_, rest)| rest.trim_end_matches(".java").replace('/', ".")))
            .unwrap_or_else(|| stem.clone());
        out.push((stem, fqn));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOK: &str = r#"
package com.acme.domain;

import jakarta.persistence.*;
import java.util.List;

@Entity
@Table(name = "books")
public class Book extends BaseEntity {
    private static final long serialVersionUID = 1L;

    @NotNull
    @Column(length = 100)
    private String title; // a comment with ; and { inside
    private Author author;
    @OneToMany(mappedBy = "book")
    private List<Review> reviews = new ArrayList<>();
    private Map<String, Tag> tags;

    public String getTitle() { return title; }
    public boolean isActive() { return true; }
    public String getDisplayName() { return "x{"; }
    public void setTitle(String t) { this.title = t; }
    public static Book of() { return null; }
}
"#;

    #[test]
    fn scans_fields_getters_and_the_superclass() {
        let c = parse(BOOK);
        assert_eq!((c.package.as_str(), c.name.as_str(), c.extends.as_deref()), ("com.acme.domain", "Book", Some("BaseEntity")));
        let names: Vec<_> = c.props.iter().map(|p| (p.name.as_str(), p.ty.as_str())).collect();
        assert_eq!(
            names,
            [("title", "String"), ("author", "Author"), ("reviews", "Review"), ("tags", "Tag"), ("active", "boolean"), ("displayName", "String")]
        );
    }

    #[test]
    fn finds_setters() {
        let c = parse("package a;\npublic class Box extends Div {\n  public void setTitle(String t) {}\n  public void setMaxLength(final int n) {}\n  public static void setDefault(String d) {}\n  public void setBoth(String a, int b) {}\n  void setHidden(String h) {}\n  public String getTitle() { return null; }\n}\n");
        assert_eq!(c.setters.iter().map(|p| (p.name.as_str(), p.ty.as_str())).collect::<Vec<_>>(), [("title", "string"), ("maxLength", "integer")]);
    }

    #[test]
    fn finds_zk_commands() {
        let c = parse("package a;\npublic class VM {\n  @Command\n  @NotifyChange(\"messages\")\n  public void send(@BindingParam(\"m\") String m) { }\n  @GlobalCommand public void refresh() {}\n  public void plain() {}\n}\n");
        assert_eq!(
            c.commands,
            [Command { name: "send".into(), global: false }, Command { name: "refresh".into(), global: true }]
        );
    }

    #[test]
    fn collection_wrappers_are_unwrapped() {
        assert_eq!(element_type("List<Order>"), "Order");
        assert_eq!(element_type("Map<String, Tag>"), "Tag");
        assert_eq!(element_type("Optional<List<Item>>"), "Item");
        assert_eq!(element_type("Order[]"), "Order");
        assert_eq!(element_type("Page<Order>"), "Page");
    }
}
