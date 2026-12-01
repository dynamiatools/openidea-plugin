//! The ZK components a project can use in ZUL files, beyond the standard ones in `zul.xsd`.
//!
//! ZK add-ons register components in `metainfo/zk/lang-addon.xml`. They are found in three places:
//! 1. the table generated from the Dynamia Platform checkout (`dynamia_data.rs`), always there;
//! 2. the project's own sources, `**/metainfo/zk/lang-addon.xml`, with the component classes'
//!    setters read from their `.java` files;
//! 3. the jars of the project's dependencies (the classpath): each candidate jar is opened, its
//!    `lang-addon.xml` read, and the component class files parsed for their setters. This needs
//!    the optional `build.read` (the resolved dependency graph) and `fs.read` on the Maven and
//!    Gradle caches; without them only 1 and 2 apply.
//!
//! Discovery runs on activation and when the build files or a `lang-addon.xml` change, never on
//! the editing path: completion, hover and highlighting only read what was found.
// shortcut: jars are picked by name (`zk` or `dynamia` in the group or artifact, not ZK's own core
// jars) and capped at 80; every other dependency is skipped. A component's Javadoc is only known
// for the generated table. Revisit with a classpath index from the IDE.

#[path = "dynamia_data.rs"]
mod dynamia_data;

use crate::classfile;
use crate::java;
use crate::zip::Zip;
use crate::zul;
use openidea_plugin::{DependencyStatus, FileKind, Project, host};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    pub ty: String,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comp {
    pub name: String,
    pub class: String,
    /// The ZUL element it behaves like; its attributes are added to the component's own.
    pub base: String,
    pub doc: String,
    pub attrs: Vec<Attr>,
    /// Where it was found, for the completion detail.
    pub origin: String,
}

/// The components of the Dynamia Platform checkout the plugin was generated from.
pub fn baked() -> Vec<Comp> {
    dynamia_data::COMPONENTS
        .iter()
        .map(|c| Comp {
            name: c.name.into(),
            class: c.class.into(),
            base: c.base.into(),
            doc: c.doc.trim_start_matches(['/', ' ']).into(),
            attrs: c.attrs.iter().map(|(n, t, d)| Attr { name: (*n).into(), ty: (*t).into(), doc: d.trim_start_matches(['/', ' ']).into() }).collect(),
            origin: "Dynamia Tools".into(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    pub class: String,
    pub extends: Option<String>,
    pub widget: Option<String>,
}

fn strip_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find("-->") {
            Some(e) => &rest[i + e + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = block.find(&open)? + open.len();
    let end = start + block[start..].find(&format!("</{tag}>"))?;
    let text = block[start..end].trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The `<component>` entries of a `lang-addon.xml`.
pub fn parse_lang_addon(xml: &str) -> Vec<Declared> {
    let xml = strip_comments(xml);
    let mut out = Vec::new();
    let mut rest = xml.as_str();
    while let Some(i) = rest.find("<component>") {
        let after = &rest[i + "<component>".len()..];
        let end = after.find("</component>").unwrap_or(after.len());
        let block = &after[..end];
        if let (Some(name), Some(class)) = (tag_text(block, "component-name"), tag_text(block, "component-class")) {
            out.push(Declared { name, class, extends: tag_text(block, "extends"), widget: tag_text(block, "widget-class") });
        }
        rest = &after[end..];
    }
    out
}

/// The ZUL element a component behaves like: its ZK superclass, `<extends>` or `<widget-class>`.
fn base_for(zk_super: Option<&str>, d: &Declared) -> String {
    let simple = |s: &str| s.rsplit(['.', '$']).next().unwrap_or(s).to_lowercase();
    [zk_super.map(simple), d.extends.as_deref().map(simple), d.widget.as_deref().map(simple)]
        .into_iter()
        .flatten()
        .find(|name| zul::has_element(name))
        .unwrap_or_else(|| "div".into())
}

fn sorted_attrs(mut attrs: Vec<Attr>) -> Vec<Attr> {
    attrs.sort_by(|a, b| a.name.cmp(&b.name));
    attrs.dedup_by(|a, b| a.name == b.name);
    attrs
}

/// A component whose class is in the project's sources.
fn from_source(project: &Project, d: &Declared, origin: &str) -> Comp {
    let (setters, top) = java::setters_chain(project, &d.class);
    let attrs = sorted_attrs(setters.into_iter().map(|p| Attr { name: p.name, ty: p.ty, doc: String::new() }).collect());
    Comp { name: d.name.clone(), class: d.class.clone(), base: base_for(top.as_deref(), d), doc: String::new(), attrs, origin: origin.into() }
}

/// A component whose class is in one of the opened jars: setters and superclass from class files.
fn from_jars(d: &Declared, zips: &[Zip], origin: &str) -> Comp {
    let mut attrs = Vec::new();
    let mut zk_super = None;
    let mut name = d.class.clone();
    for _ in 0..8 {
        let entry = format!("{}.class", name.replace('.', "/"));
        let Some(bytes) = zips.iter().find(|z| z.contains(&entry)).and_then(|z| z.read(&entry)) else { break };
        let Some(info) = classfile::parse(&bytes) else { break };
        attrs.extend(info.setters.into_iter().map(|(name, ty)| Attr { name, ty, doc: String::new() }));
        match info.super_name {
            Some(s) if s.starts_with("org.zkoss.") => {
                zk_super = Some(s);
                break;
            }
            Some(s) => name = s,
            None => break,
        }
    }
    Comp { name: d.name.clone(), class: d.class.clone(), base: base_for(zk_super.as_deref(), d), doc: String::new(), attrs: sorted_attrs(attrs), origin: origin.into() }
}

// ----- discovery -----------------------------------------------------------------------------

/// How long one discovery may read jars: activation has a few seconds.
const BUDGET: Duration = Duration::from_millis(2500);
const MAX_JARS: usize = 80;

thread_local! {
    /// The merged registry of each project root.
    static REGISTRY: RefCell<HashMap<String, Rc<Vec<Comp>>>> = Default::default();
    /// Components already read from a jar (`group:artifact:version`); jars never change.
    static JARS: RefCell<HashMap<String, Vec<Comp>>> = Default::default();
    static HOME: RefCell<String> = RefCell::new("~".into());
    static BAKED: Rc<Vec<Comp>> = Rc::new(baked());
}

/// The home directory the Maven and Gradle caches are looked up under (`~` unless a test sets it).
#[cfg(test)]
pub fn set_home(home: &str) {
    HOME.with(|h| *h.borrow_mut() = home.into());
    JARS.with(|j| j.borrow_mut().clear());
    REGISTRY.with(|r| r.borrow_mut().clear());
}

fn home() -> String {
    HOME.with(|h| h.borrow().clone())
}

fn candidate(group: &str, artifact: &str) -> bool {
    let hay = format!("{group}:{artifact}").to_lowercase();
    (hay.contains("zk") || hay.contains("dynamia")) && group != "org.zkoss.zk" && group != "org.zkoss.common"
}

fn jar_bytes(group: &str, artifact: &str, version: &str) -> Option<Vec<u8>> {
    let home = home();
    let maven = format!("{home}/.m2/repository/{}/{artifact}/{version}/{artifact}-{version}.jar", group.replace('.', "/"));
    if let Ok(bytes) = host::fs::read_bytes(&maven) {
        return Some(bytes);
    }
    // Gradle keeps each file in a directory named after its hash.
    let base = format!("{home}/.gradle/caches/modules-2/files-2.1/{group}/{artifact}/{version}");
    for dir in host::fs::read_dir(&base).ok()? {
        if dir.kind == FileKind::Directory {
            if let Ok(bytes) = host::fs::read_bytes(&format!("{base}/{}/{artifact}-{version}.jar", dir.name)) {
                return Some(bytes);
            }
        }
    }
    None
}

fn discover_sources(project: &Project) -> Vec<Comp> {
    let mut out = Vec::new();
    for rel in project.find_files("**/metainfo/zk/lang-addon.xml", 20).unwrap_or_default() {
        let norm = rel.replace('\\', "/");
        // Build output copies the sources: skip them.
        if ["/target/", "/build/", "/node_modules/", "/out/"].iter().any(|d| norm.contains(d)) {
            continue;
        }
        let Ok(xml) = project.read_file(&rel) else { continue };
        out.extend(parse_lang_addon(&xml).iter().map(|d| from_source(project, d, &format!("project · {norm}"))));
    }
    out
}

fn discover_jars(project: &Project, deadline: Instant) -> Vec<Comp> {
    // Without `build.read` (or in a restricted project) there is no graph and nothing to open.
    let Ok(deps) = project.build_dependencies(None) else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for d in deps.iter().filter(|d| d.parent.is_some() && d.scope != "test" && !d.version.is_empty()) {
        let usable = matches!(d.status, DependencyStatus::Resolved | DependencyStatus::VersionManaged);
        if usable && candidate(&d.group, &d.artifact) && seen.insert((d.group.clone(), d.artifact.clone(), d.version.clone())) {
            wanted.push((d.group.clone(), d.artifact.clone(), d.version.clone()));
        }
    }
    wanted.truncate(MAX_JARS);
    let mut out = Vec::new();
    let mut loaded: Vec<(String, Vec<u8>)> = Vec::new();
    for (group, artifact, version) in wanted {
        let key = format!("{group}:{artifact}:{version}");
        if let Some(cached) = JARS.with(|j| j.borrow().get(&key).cloned()) {
            out.extend(cached);
            continue;
        }
        if Instant::now() >= deadline {
            break; // the rest is read by the next refresh
        }
        let Some(bytes) = jar_bytes(&group, &artifact, &version) else { continue };
        if Zip::open(&bytes).is_some_and(|z| z.contains("metainfo/zk/lang-addon.xml")) {
            loaded.push((key, bytes));
        } else {
            JARS.with(|j| j.borrow_mut().insert(key, Vec::new()));
        }
    }
    let zips: Vec<(&String, Zip)> = loaded.iter().filter_map(|(k, b)| Zip::open(b).map(|z| (k, z))).collect();
    let all: Vec<Zip> = loaded.iter().filter_map(|(_, b)| Zip::open(b)).collect();
    for (key, zip) in &zips {
        let Some(xml) = zip.read("metainfo/zk/lang-addon.xml") else { continue };
        let xml = String::from_utf8_lossy(&xml);
        let comps: Vec<Comp> = parse_lang_addon(&xml).iter().map(|d| from_jars(d, &all, &format!("ZK add-on · {key}"))).collect();
        JARS.with(|j| j.borrow_mut().insert((*key).clone(), comps.clone()));
        out.extend(comps);
    }
    out
}

/// Dynamic components override the generated ones of the same name.
fn merge(base: Vec<Comp>, found: Vec<Comp>) -> Vec<Comp> {
    let mut all = base;
    for c in found {
        match all.iter_mut().find(|x| x.name == c.name) {
            Some(slot) => *slot = c,
            None => all.push(c),
        }
    }
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    all
}

/// Rediscovers the components of one project and replaces its registry.
pub fn refresh(project: &Project) {
    let Ok(root) = project.root() else { return };
    let deadline = Instant::now() + BUDGET;
    let mut found = discover_sources(project);
    found.extend(discover_jars(project, deadline));
    let all = Rc::new(merge(baked(), found));
    REGISTRY.with(|r| r.borrow_mut().insert(root, all));
}

pub fn refresh_all() {
    for project in host::projects().unwrap_or_default() {
        refresh(&project);
    }
}

/// The components usable in the file at `path`: what the last discovery found for its project, or
/// the generated table. Never discovers: this is called on the editing path.
pub fn components(path: &str) -> Rc<Vec<Comp>> {
    let root = java::project_for(path).and_then(|p| p.root().ok());
    root.and_then(|r| REGISTRY.with(|reg| reg.borrow().get(&r).cloned())).unwrap_or_else(|| BAKED.with(Rc::clone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::{DependencyNode, host};

    const ADDON: &str = r#"<?xml version="1.0"?>
<language-addon>
    <addon-name>acme</addon-name>
    <!-- <component><component-name>ghost</component-name><component-class>a.Ghost</component-class></component> -->
    <component>
        <component-name>stars</component-name>
        <component-class>com.acme.zk.Stars</component-class>
        <widget-class>zul.wgt.Div</widget-class>
        <annotation><annotation-name>default-bind</annotation-name></annotation>
    </component>
    <component>
        <component-name>pickbox</component-name>
        <component-class>com.acme.zk.PickBox</component-class>
        <extends>span</extends>
    </component>
</language-addon>"#;

    #[test]
    fn parses_components_and_skips_comments() {
        let c = parse_lang_addon(ADDON);
        assert_eq!(c.iter().map(|c| (c.name.as_str(), c.class.as_str())).collect::<Vec<_>>(), [("stars", "com.acme.zk.Stars"), ("pickbox", "com.acme.zk.PickBox")]);
        assert_eq!(c[0].widget.as_deref(), Some("zul.wgt.Div"));
        assert_eq!(c[1].extends.as_deref(), Some("span"));
        // the real table has the Dynamia components
        let b = baked();
        let viewer = b.iter().find(|c| c.name == "viewer").unwrap();
        assert_eq!(viewer.class, "tools.dynamia.zk.viewers.ui.Viewer");
        assert!(viewer.attrs.iter().any(|a| a.name == "beanClass"));
    }

    #[test]
    fn project_lang_addons_read_setters_from_the_sources() {
        let h = MockHost::install();
        h.add_file("src/main/resources/metainfo/zk/lang-addon.xml", ADDON);
        h.add_file("target/classes/metainfo/zk/lang-addon.xml", "<language-addon><component><component-name>copy</component-name><component-class>x.Copy</component-class></component></language-addon>");
        h.add_file(
            "src/main/java/com/acme/zk/Stars.java",
            "package com.acme.zk;\npublic class Stars extends Base {\n  public void setCount(int n) {}\n  public void setLabel(String s) {}\n}\n",
        );
        h.add_file("src/main/java/com/acme/zk/Base.java", "package com.acme.zk;\npublic class Base extends Div {\n  public void setReadonly(boolean r) {}\n}\n");
        let found = discover_sources(&host::projects().unwrap()[0]);
        assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["stars", "pickbox"], "the build copy is skipped");
        let stars = &found[0];
        assert_eq!(stars.base, "div", "from the Div superclass of Base");
        assert_eq!(stars.attrs.iter().map(|a| (a.name.as_str(), a.ty.as_str())).collect::<Vec<_>>(), [("count", "integer"), ("label", "string"), ("readonly", "boolean")]);
        assert_eq!(found[1].base, "span");
        assert!(found[1].attrs.is_empty(), "no source: only the base element's attributes");
    }

    fn node(group: &str, artifact: &str, version: &str, parent: Option<u32>) -> DependencyNode {
        DependencyNode {
            group: group.into(),
            artifact: artifact.into(),
            version: version.into(),
            scope: if parent.is_some() { "compile".into() } else { String::new() },
            status: DependencyStatus::Resolved,
            requested_version: None,
            parent,
        }
    }

    /// The `Label` class of ZK's own jar, when the local Maven repository has it.
    fn label_class() -> Option<Vec<u8>> {
        let home = std::env::var("HOME").ok()?;
        let jar = std::fs::read(format!("{home}/.m2/repository/org/zkoss/zk/zul/10.3.0.1-jakarta/zul-10.3.0.1-jakarta.jar")).ok()?;
        Zip::open(&jar)?.read("org/zkoss/zul/Label.class")
    }

    #[test]
    fn jars_on_the_classpath_register_their_components() {
        let Some(label) = label_class() else { return };
        let addon = "<language-addon><component><component-name>fancylabel</component-name><component-class>org.zkoss.zul.Label</component-class><widget-class>zul.wgt.Label</widget-class></component></language-addon>";
        let jar = crate::zip::tests::stored_zip(&[("metainfo/zk/lang-addon.xml", addon.as_bytes()), ("org/zkoss/zul/Label.class", &label)]);
        let h = MockHost::install().with_capabilities(&[
            "project.read",
            "build.read",
            "fs.read:/home/u/.m2/repository",
            // the mock has no file system: a directory exists when a grant names it
            "fs.write:/home/u/.m2/repository/org/acme/zk-fancy/1.0",
            "fs.write:/home/u/.m2/repository/org/acme/zk-plain/2.0",
        ]);
        set_home("/home/u");
        host::fs::write_bytes("/home/u/.m2/repository/org/acme/zk-fancy/1.0/zk-fancy-1.0.jar", &jar).unwrap();
        let other = crate::zip::tests::stored_zip(&[("a.txt", b"x")]);
        host::fs::write_bytes("/home/u/.m2/repository/org/acme/zk-plain/2.0/zk-plain-2.0.jar", &other).unwrap();
        h.set_build_dependencies(vec![
            node("org.acme", "app", "1", None),
            node("org.acme", "zk-fancy", "1.0", Some(0)),
            node("org.acme", "zk-plain", "2.0", Some(0)),
            node("org.acme", "unrelated", "1.0", Some(0)),
            node("org.zkoss.zk", "zul", "10.3.0.1-jakarta", Some(0)),
        ]);
        let project = &host::projects().unwrap()[0];
        let found = discover_jars(project, Instant::now() + Duration::from_secs(5));
        assert_eq!(found.len(), 1, "{found:?}");
        let c = &found[0];
        assert_eq!((c.name.as_str(), c.class.as_str(), c.base.as_str()), ("fancylabel", "org.zkoss.zul.Label", "label"));
        assert!(c.attrs.iter().any(|a| (a.name.as_str(), a.ty.as_str()) == ("value", "string")), "{:?}", c.attrs);
        assert!(c.origin.contains("org.acme:zk-fancy:1.0"));
        // a second discovery is served from the cache (the jar can be gone)
        let _ = host::fs::write_bytes("/home/u/.m2/repository/org/acme/zk-fancy/1.0/zk-fancy-1.0.jar", b"gone");
        assert_eq!(discover_jars(project, Instant::now() + Duration::from_secs(5)).len(), 1);
    }

    #[test]
    fn without_the_grants_only_the_generated_table_remains() {
        let h = MockHost::install().with_capabilities(&["project.read"]);
        set_home("/home/u");
        h.set_build_dependencies(vec![node("org.acme", "app", "1", None), node("org.acme", "zk-fancy", "1.0", Some(0))]);
        let project = &host::projects().unwrap()[0];
        assert!(discover_jars(project, Instant::now() + Duration::from_secs(5)).is_empty());
        refresh(project);
        let c = components("/project/src/a.zul");
        assert!(c.iter().any(|c| c.name == "viewer"));
    }

    #[test]
    fn a_project_component_overrides_the_generated_one_of_the_same_name() {
        let found = vec![Comp { name: "viewer".into(), class: "my.Viewer".into(), base: "div".into(), doc: String::new(), attrs: vec![], origin: "project".into() }];
        let all = merge(baked(), found);
        assert_eq!(all.iter().filter(|c| c.name == "viewer").count(), 1);
        assert_eq!(all.iter().find(|c| c.name == "viewer").unwrap().class, "my.Viewer");
        assert!(all.windows(2).all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()), "sorted");
    }
}
