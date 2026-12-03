//! Dynamia Platform support for OpenIDEA: YAML view descriptors (completion, bean fields,
//! checks), ModuleProvider checks and ZUL completion from `zul.xsd`.

mod addons;
mod classfile;
mod classicons;
mod descriptor;
mod embedded;
mod java;
mod module;
mod newproject;
mod props;
mod tags;
mod viewmodel;
mod zip;
mod zul;

use openidea_plugin::diagnostics::DiagnosticsProvider;
use openidea_plugin::providers::{CodeAction, CompletionItem, Document, Providers};
use openidea_plugin::providers::LineMarker;
use openidea_plugin::{
    Context, Diagnostic, Error, Event, EventKind, Invocation, Location, LogLevel, Plugin, Position, Range, host,
    register_plugin,
};
use std::time::{Duration, Instant};

/// Rescans of the project's Dynamia classes are at least this far apart.
const ICON_REFRESH_EVERY: Duration = Duration::from_secs(3);

/// Scanning a large project (text search, dependency jars) can pass the 5 s a plugin call gets;
/// while a task is open the IDE allows the background budget (60 s) and shows it in the status bar.
fn scan_task(zk: bool) -> host::Task {
    let title = if zk { "Dynamia: initializing ZK support (components for ZUL files)" } else { "Dynamia: looking for Dynamia classes" };
    host::begin_task(title, false)
}

/// ZK components are only discovered for ZK apps: some open project has a `.zul` file.
fn has_zul() -> bool {
    host::projects()
        .unwrap_or_default()
        .iter()
        .any(|p| p.find_files("**/*.zul", 1).is_ok_and(|f| !f.is_empty()))
}

fn has_project() -> bool {
    host::projects().is_ok_and(|p| !p.is_empty())
}

#[derive(Default)]
pub struct Dynamia {
    icons_refreshed: Option<Instant>,
    /// Classes that got an icon at the last scan; 0 means the project may not have been open yet.
    icons_found: usize,
    addons_refreshed: Option<Instant>,
    /// Whether a scan has run with a project open: the plugin can start before the project does.
    project_seen: bool,
}

impl Dynamia {
    /// Rediscovers the ZK components (project sources and dependency jars), at most every 5 s.
    fn refresh_addons(&mut self, force: bool) {
        if !force && self.addons_refreshed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.addons_refreshed = Some(Instant::now());
        addons::refresh_all();
    }

    fn refresh_icons(&mut self, force: bool) {
        if !force && self.icons_refreshed.is_some_and(|t| t.elapsed() < ICON_REFRESH_EVERY) {
            return;
        }
        self.icons_refreshed = Some(Instant::now());
        self.project_seen |= has_project();
        // A project in restricted mode, or none open yet, just has no icons.
        match classicons::refresh() {
            Ok(n) => self.icons_found = n,
            Err(e) => host::log(LogLevel::Warn, &format!("class icons: scan failed: {e}")),
        }
    }
}

impl Providers for Dynamia {
    fn completion(&mut self, doc: &Document, at: Position, _trigger: Option<&str>) -> Vec<CompletionItem> {
        match doc.language.as_str() {
            "yaml" if descriptor::is_descriptor(&doc.path) => descriptor::complete(doc, at),
            "yaml" | "properties" if props::is_app_config(&doc.path) => props::complete(doc, at),
            "zul" => {
                let bound = viewmodel::complete(doc, at);
                if bound.is_empty() { zul::complete_with(&doc.text, at, &addons::components(&doc.path)) } else { bound }
            }
            _ => Vec::new(),
        }
    }

    fn line_markers(&mut self, doc: &Document) -> Vec<LineMarker> {
        if doc.language == "java" { classicons::markers(&doc.text) } else { Vec::new() }
    }

    fn definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        match doc.language.as_str() {
            "yaml" if descriptor::is_descriptor(&doc.path) => descriptor::definition(doc, at),
            "zul" => {
                let found = viewmodel::definition(doc, at);
                if found.is_empty() { tags::definition(doc, at) } else { found }
            }
            _ => Vec::new(),
        }
    }

    fn code_actions(&mut self, doc: &Document, selection: Range) -> Vec<CodeAction> {
        match doc.language.as_str() {
            "yaml" if descriptor::is_descriptor(&doc.path) => descriptor::code_actions(doc, selection),
            _ => Vec::new(),
        }
    }
}

impl DiagnosticsProvider for Dynamia {
    fn diagnostics(&mut self, doc: &Document) -> Vec<Diagnostic> {
        match doc.language.as_str() {
            "yaml" if descriptor::is_descriptor(&doc.path) => descriptor::diagnostics(doc),
            "yaml" | "properties" if props::is_app_config(&doc.path) => props::diagnostics(doc),
            "java" => module::diagnostics(doc),
            _ => Vec::new(),
        }
    }
}

impl Plugin for Dynamia {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        // Classes are annotated or renamed while editing: rescan after saves and file changes.
        let _ = host::subscribe(EventKind::FileSaved);
        let _ = host::subscribe(EventKind::FilesChanged);
        let _ = host::subscribe(EventKind::FileOpened);
        let _ = host::subscribe(EventKind::EditorFocused);
        let zk = has_zul();
        let _task = scan_task(zk);
        self.refresh_icons(true);
        if zk {
            self.refresh_addons(true);
        }
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let java = |p: &str| p.ends_with(".java") || p.ends_with(".kt");
        // A new dependency or a changed lang-addon.xml can bring or change ZK components.
        let build = |p: &str| {
            ["lang-addon.xml", "pom.xml", "build.gradle", "build.gradle.kts"].iter().any(|f| p.ends_with(f))
        };
        let (mut classes, mut components) = (false, false);
        // The first `.zul` seen in a project that had none (or was not open yet) starts the discovery.
        let mut first_zul = false;
        let unscanned = self.addons_refreshed.is_none();
        let zul = |p: &str| unscanned && p.ends_with(".zul");
        // Started before the project: the first editor event with one open runs the missed scans.
        let late = !self.project_seen
            && events.iter().any(|e| matches!(e, Event::FileOpened(_) | Event::EditorFocused(_)))
            && has_project();
        for e in events {
            match e {
                Event::FileOpened(p) | Event::FileSaved(p) if zul(p) => first_zul = true,
                Event::FileSaved(p) => {
                    classes |= java(p);
                    components |= build(p);
                }
                // The plugin may have started before the project opened (nothing found yet),
                // so the first source file opened triggers the scan the activation missed.
                Event::FileOpened(p) if java(p) && self.icons_found == 0 => classes = true,
                Event::FilesChanged(c) => {
                    first_zul |= c.created.iter().any(|p| zul(p));
                    for p in c.created.iter().chain(&c.modified).chain(&c.removed) {
                        classes |= java(p);
                        components |= build(p);
                    }
                }
                _ => {}
            }
        }
        classes |= late;
        components = (components || first_zul || late) && has_zul();
        if !(classes || components) {
            return;
        }
        let _task = scan_task(components);
        if classes {
            self.refresh_icons(false);
        }
        if components {
            self.refresh_addons(false);
        }
    }

    fn run_command(&mut self, id: &str, _ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "new-project" => newproject::run(),
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn zk_discovery_needs_a_zul_file() {
        let h = MockHost::install();
        h.add_file("src/main/java/a/A.java", "@Provider\npublic class A {}\n");
        assert!(!has_zul());
        h.add_file("src/main/resources/web/index.zul", "<zk/>");
        assert!(has_zul());
    }
}

register_plugin!(Dynamia, providers, diagnostics, injections, semantic_tokens, hover);
