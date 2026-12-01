//! ModuleProvider checks: Dynamia's navigation fails at install when two pages of one module
//! share an id (even across providers, since modules with the same id are merged).
// shortcut: text scan of `new Module("id"` / `new CrudPage("id"`; the fluent `Module.builder`
// form is matched for the module id only. Revisit with the IDE's Java symbol index.

use crate::java;
use openidea_plugin::providers::Document;
use openidea_plugin::{Diagnostic, Position, Range, Severity};

const PAGES: [&str; 5] = ["CrudPage", "Page", "ConfigPage", "ExternalPage", "ReportPage"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub module: Option<String>,
    /// (page id, line, start column, end column of the id)
    pub pages: Vec<(String, u32, u32, u32)>,
}

/// The first string literal after `open` in `rest`, as (text, byte offset of its start).
fn first_literal(rest: &str) -> Option<(String, usize)> {
    let rest_trim = rest.trim_start();
    let skipped = rest.len() - rest_trim.len();
    let body = rest_trim.strip_prefix('"')?;
    let end = body.find('"')?;
    Some((body[..end].to_owned(), skipped + 1))
}

pub fn scan(text: &str) -> Scan {
    let mut out = Scan::default();
    for (n, line) in text.lines().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        for marker in ["new Module(", "Module.builder("] {
            if let Some(at) = code.find(marker) {
                if out.module.is_none() {
                    out.module = first_literal(&code[at + marker.len()..]).map(|(s, _)| s);
                }
            }
        }
        for page in PAGES {
            let marker = format!("new {page}(");
            let mut from = 0;
            while let Some(i) = code[from..].find(&marker) {
                let after = from + i + marker.len();
                // `new Page(` must not match `new CrudPage(`: the char before `new` is not a letter.
                if let Some((id, off)) = first_literal(&code[after..]) {
                    let start = code[..after + off].chars().count() as u32;
                    out.pages.push((id.clone(), n as u32, start, start + id.chars().count() as u32));
                }
                from = after;
            }
        }
    }
    out
}

fn dup(line: u32, from: u32, to: u32, message: String) -> Diagnostic {
    let mut d = Diagnostic::new(Range::new(Position::new(line, from), Position::new(line, to)), Severity::Error, message);
    d.code = Some("duplicate-page-id".into());
    d.source = Some("dynamia".into());
    d
}

pub fn diagnostics(doc: &Document) -> Vec<Diagnostic> {
    if !doc.text.contains("ModuleProvider") || doc.text.len() > 512 * 1024 {
        return Vec::new();
    }
    let me = scan(&doc.text);
    let Some(module) = me.module.clone() else { return Vec::new() };
    let mut out = Vec::new();
    for (i, (id, line, from, to)) in me.pages.iter().enumerate() {
        if me.pages[..i].iter().any(|(other, ..)| other == id) {
            out.push(dup(*line, *from, *to, format!("Duplicate page id '{id}' in module '{module}': install fails with \"page already exists\"")));
        }
    }
    if let Some(project) = java::project_for(&doc.path) {
        let me_path = doc.path.replace('\\', "/");
        for file in project.find_files("**/*ModuleProvider*.java", 50).unwrap_or_default() {
            let norm = file.replace('\\', "/");
            if me_path.ends_with(&norm) {
                continue;
            }
            let Ok(text) = project.read_file(&file) else { continue };
            let other = scan(&text);
            if other.module.as_deref() != Some(module.as_str()) {
                continue;
            }
            for (id, line, from, to) in &me.pages {
                if other.pages.iter().any(|(o, ..)| o == id) && !out.iter().any(|d| d.range.start.line == *line) {
                    let name = norm.rsplit('/').next().unwrap_or(&norm);
                    out.push(dup(*line, *from, *to, format!("Duplicate page id '{id}' in module '{module}' (also in {name}): modules with the same id are merged")));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    const A: &str = "@Provider\npublic class CatalogModuleProvider implements ModuleProvider {\n  public Module getModule() {\n    return new Module(\"catalog\", \"Catalog\")\n      .addPage(\n        new CrudPage(\"movies\", \"Movies\", Movie.class),\n        new CrudPage(\"genres\", \"Genres\", Genre.class),\n        new ConfigPage(\"movies\", \"Again\", \"CFG\"));\n  }\n}\n";
    const B: &str = "public class MoreModuleProvider implements ModuleProvider {\n  public Module getModule() {\n    return new Module(\"catalog\", \"Catalog\").addPage(new Page(\"genres\", \"G\", \"/x\"), new Page(\"other\", \"O\", \"/y\"));\n  }\n}\n";

    fn doc(text: &str) -> Document {
        Document { path: "/project/src/main/java/a/CatalogModuleProvider.java".into(), language: "java".into(), version: 1, text: text.into() }
    }

    #[test]
    fn scans_module_and_page_ids() {
        let s = scan(A);
        assert_eq!(s.module.as_deref(), Some("catalog"));
        assert_eq!(s.pages.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["movies", "genres", "movies"]);
        assert_eq!(s.pages[0].1, 5);
    }

    #[test]
    fn reports_duplicates_in_the_file_and_across_providers() {
        let host = MockHost::install();
        host.add_file("src/main/java/a/CatalogModuleProvider.java", A);
        host.add_file("src/main/java/a/MoreModuleProvider.java", B);
        let d = diagnostics(&doc(A));
        let msgs: Vec<_> = d.iter().map(|d| (d.range.start.line, d.message.clone())).collect();
        assert!(msgs.iter().any(|(l, m)| *l == 7 && m.contains("'movies'")), "{msgs:?}");
        assert!(msgs.iter().any(|(l, m)| *l == 6 && m.contains("'genres'") && m.contains("MoreModuleProvider")), "{msgs:?}");
        assert!(diagnostics(&doc("public class X {}")).is_empty());
    }
}
