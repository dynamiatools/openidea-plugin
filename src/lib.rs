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

#[derive(Default)]
pub struct Dynamia {
    icons_refreshed: Option<Instant>,
    /// Classes that got an icon at the last scan; 0 means the project may not have been open yet.
    icons_found: usize,
    addons_refreshed: Option<Instant>,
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
        self.refresh_icons(true);
        self.refresh_addons(true);
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let java = |p: &str| p.ends_with(".java") || p.ends_with(".kt");
        // A new dependency or a changed lang-addon.xml can bring or change ZK components.
        let build = |p: &str| {
            ["lang-addon.xml", "pom.xml", "build.gradle", "build.gradle.kts"].iter().any(|f| p.ends_with(f))
        };
        let (mut classes, mut components) = (false, false);
        for e in events {
            match e {
                Event::FileSaved(p) => {
                    classes |= java(p);
                    components |= build(p);
                }
                // The plugin may have started before the project opened (nothing found yet),
                // so the first source file opened triggers the scan the activation missed.
                Event::FileOpened(p) if java(p) && self.icons_found == 0 => classes = true,
                Event::FilesChanged(c) => {
                    for p in c.created.iter().chain(&c.modified).chain(&c.removed) {
                        classes |= java(p);
                        components |= build(p);
                    }
                }
                _ => {}
            }
        }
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

register_plugin!(Dynamia, providers, diagnostics, injections, semantic_tokens, hover);
