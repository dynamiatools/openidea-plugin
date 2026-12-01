//! Icons for the Java and Kotlin classes that are Dynamia Tools building blocks: `@InstallAction`,
//! `@Provider`, `@Listener` and the `ModuleProvider` implementations users write. The project
//! tree gets a file icon per class (found with one project text search) and the editor a gutter
//! marker on the annotation or class line.
// shortcut: detection is textual (`@Provider` at a line start, `implements … ModuleProvider` in Java
// or `class X : … ModuleProvider` in Kotlin, on one line); a ModuleProvider that declares its
// interface on a different line than `implements` or `class` is missed. Revisit with the IDE's Java symbol index.

use openidea_plugin::providers::LineMarker;
use openidea_plugin::{Error, LogLevel, TextQuery, host};
use std::collections::BTreeMap;

/// The decoration set the plugin owns; setting it replaces the icons of the previous scan.
pub const SET: &str = "dynamia-classes";

/// Highest wins when a class has several: a ModuleProvider is the special case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Provider,
    Listener,
    InstallAction,
    ModuleProvider,
}

impl Kind {
    /// The `[[contributes.fileIcons]]` id (and, with `icons/<id>.svg`, the marker icon).
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Provider => "dynamia-provider",
            Kind::Listener => "dynamia-listener",
            Kind::InstallAction => "dynamia-install-action",
            Kind::ModuleProvider => "dynamia-module-provider",
        }
    }

    pub fn marker_icon(self) -> &'static str {
        match self {
            Kind::Provider => "icons/provider.svg",
            Kind::Listener => "icons/listener.svg",
            Kind::InstallAction => "icons/install-action.svg",
            Kind::ModuleProvider => "icons/module-provider.svg",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Kind::Provider => "Dynamia Tools @Provider: registered as a bean",
            Kind::Listener => "Dynamia Tools @Listener: listens to events",
            Kind::InstallAction => "Dynamia Tools @InstallAction: installs itself as an action",
            Kind::ModuleProvider => "Dynamia Tools ModuleProvider: contributes a navigation module",
        }
    }
}

fn annotation_at_start(line: &str, name: &str) -> bool {
    line.trim_start().strip_prefix('@').and_then(|r| r.strip_prefix(name)).is_some_and(|rest| {
        !rest.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
    })
}

/// What a source line says about the class below it.
pub fn classify_line(line: &str) -> Option<Kind> {
    let t = line.trim_start();
    if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with("import ") {
        return None;
    }
    if t.contains("implements") && has_word(t, "ModuleProvider") {
        return Some(Kind::ModuleProvider);
    }
    // Kotlin: `class Catalog : ModuleProvider`, `object X : Base(), ModuleProvider`.
    if let Some((head, supers)) = t.split_once(':') {
        let declares = ["class ", "object "].iter().any(|k| head.starts_with(k) || head.contains(&format!(" {k}")));
        if declares && has_word(supers, "ModuleProvider") {
            return Some(Kind::ModuleProvider);
        }
    }
    [("InstallAction", Kind::InstallAction), ("Listener", Kind::Listener), ("Provider", Kind::Provider)]
        .into_iter()
        .find(|(name, _)| annotation_at_start(t, name))
        .map(|(_, kind)| kind)
}

fn has_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let (s, e) = (from + i, from + i + word.len());
        from = e;
        let before = text[..s].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after = text[e..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if before && after {
            return true;
        }
    }
    false
}

/// Gutter markers of a Java file: one per annotation or `implements ModuleProvider` line.
pub fn markers(text: &str) -> Vec<LineMarker> {
    text.lines()
        .enumerate()
        .filter_map(|(n, line)| classify_line(line).map(|kind| (n, kind)))
        .map(|(n, kind)| LineMarker {
            line: n as u32,
            icon: Some(kind.marker_icon().into()),
            tooltip: kind.tooltip().into(),
            target: None,
        })
        .collect()
}

/// One text search per project finds the annotated classes and the ModuleProviders.
fn scan() -> Result<BTreeMap<String, Kind>, Error> {
    let mut found: BTreeMap<String, Kind> = BTreeMap::new();
    for project in host::projects()? {
        let query = TextQuery {
            pattern: r"@(InstallAction|Provider|Listener)\b|implements[^{]*\bModuleProvider\b|(class|object)\s[^{=]*:[^{]*\bModuleProvider\b".into(),
            regex: true,
            case_sensitive: true,
            include: vec!["**/*.java".into(), "**/*.kt".into()],
            exclude: vec!["**/target/**".into(), "**/build/**".into(), "**/node_modules/**".into()],
            ..Default::default()
        };
        let Ok(result) = project.search_text(&query, 5000) else { continue };
        for m in result.matches {
            if let Some(kind) = classify_line(&m.line) {
                let best = found.entry(m.location.path).or_insert(kind);
                *best = (*best).max(kind);
            }
        }
    }
    Ok(found)
}

/// Rescans the projects and replaces the plugin's file icons. Returns how many classes got one.
pub fn refresh() -> Result<usize, Error> {
    let found = scan()?;
    let items: Vec<(String, String)> = found.iter().map(|(p, k)| (p.clone(), k.icon().to_owned())).collect();
    host::set_file_icons(SET, &items)?;
    host::log(LogLevel::Info, &format!("class icons: {} Dynamia classes found in {} project(s)", items.len(), host::projects().map_or(0, |p| p.len())));
    Ok(items.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn classifies_annotations_and_module_providers() {
        assert_eq!(classify_line("@Provider"), Some(Kind::Provider));
        assert_eq!(classify_line("  @Listener(\"x\")"), Some(Kind::Listener));
        assert_eq!(classify_line("@InstallAction public class A"), Some(Kind::InstallAction));
        assert_eq!(classify_line("public class CatalogModuleProvider implements ModuleProvider {"), Some(Kind::ModuleProvider));
        assert_eq!(classify_line("public class X implements Serializable, ModuleProvider {"), Some(Kind::ModuleProvider));
        // look-alikes
        // Kotlin
        assert_eq!(classify_line("class CatalogModuleProvider : ModuleProvider {"), Some(Kind::ModuleProvider));
        assert_eq!(classify_line("object Shop : Base(), ModuleProvider"), Some(Kind::ModuleProvider));
        assert_eq!(classify_line("class Plain : Runnable"), None);
        assert_eq!(classify_line("val m: ModuleProvider = x"), None);
        assert_eq!(classify_line("@ProviderFactory"), None);
        assert_eq!(classify_line("@EventListener"), None);
        assert_eq!(classify_line("// @Provider"), None);
        assert_eq!(classify_line("import tools.dynamia.navigation.ModuleProvider;"), None);
        assert_eq!(classify_line("public class MyModuleProviderTest implements Runnable {"), None);
    }

    #[test]
    fn a_module_provider_wins_over_its_own_provider_annotation() {
        let host = MockHost::install();
        host.add_file(
            "src/main/java/a/CatalogModuleProvider.java",
            "@Provider\npublic class CatalogModuleProvider implements ModuleProvider {\n}\n",
        );
        host.add_file("src/main/java/a/Audit.java", "@Listener\n@Provider\npublic class Audit {}\n");
        host.add_file("src/main/java/a/Setup.java", "@InstallAction\npublic class Setup {}\n");
        host.add_file("src/main/java/a/Plain.java", "public class Plain {}\n");
        // The IDE's text search, emulated: every line the pattern would match, with its file.
        let files = [
            ("CatalogModuleProvider", "@Provider\npublic class CatalogModuleProvider implements ModuleProvider {\n}\n"),
            ("Audit", "@Listener\n@Provider\npublic class Audit {}\n"),
            ("Setup", "@InstallAction\npublic class Setup {}\n"),
            ("Plain", "public class Plain {}\n"),
            ("Shop", "@Provider\nclass Shop : ModuleProvider {\n}\n"),
        ];
        host.on_search(move |query, _| {
            assert!(query.regex && query.include == ["**/*.java", "**/*.kt"] && query.pattern.contains("ModuleProvider"));
            let mut matches = Vec::new();
            for (name, text) in files {
                for (n, line) in text.lines().enumerate() {
                    if classify_line(line).is_some() {
                        let at = openidea_plugin::Position::new(n as u32, 0);
                        matches.push(openidea_plugin::TextMatch {
                            location: openidea_plugin::Location {
                                path: format!("/project/src/main/java/a/{name}.java"),
                                range: openidea_plugin::Range::new(at, at),
                            },
                            line: line.to_owned(),
                        });
                    }
                }
            }
            Ok(openidea_plugin::TextSearch { matches, limit_hit: false })
        });
        let n = refresh().unwrap();
        assert_eq!(n, 4, "the plain class gets nothing");
        let icons = host.file_icons();
        let icon = |f: &str| icons.iter().find(|((_, p), _)| p.ends_with(f)).map(|(_, (i, _))| i.clone());
        assert_eq!(icon("CatalogModuleProvider.java").as_deref(), Some("dynamia-module-provider"));
        assert_eq!(icon("Audit.java").as_deref(), Some("dynamia-listener"), "Listener outranks Provider");
        assert_eq!(icon("Setup.java").as_deref(), Some("dynamia-install-action"));
        assert_eq!(icon("Plain.java"), None);
        assert_eq!(icon("Shop.java").as_deref(), Some("dynamia-module-provider"));
    }

    #[test]
    fn gutter_markers_sit_on_the_annotation_and_the_implements_line() {
        let m = markers("package a;\n@Provider\npublic class X implements ModuleProvider {\n}\n");
        assert_eq!(m.iter().map(|m| m.line).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(m[1].icon.as_deref(), Some("icons/module-provider.svg"));
        assert!(m[0].tooltip.contains("@Provider"));
    }
}
