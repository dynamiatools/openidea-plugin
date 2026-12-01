#!/usr/bin/env python3
"""Generate src/dynamia_data.rs: the ZK components Dynamia Tools registers.

Reads every metainfo/zk/lang-addon.xml of a Dynamia Platform checkout (component name, Java
class, ZK base component), then the component's Java source: the class Javadoc, and the setters
(`setXxx(Type)`) of the class and of its Dynamia superclasses, which become its attributes.
Run from the plugin root:
    python3 -I scripts/gen_dynamia.py [path/to/framework]      (or set DYNAMIA_FRAMEWORK)
"""
import os
import re
import sys
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FRAMEWORK = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("DYNAMIA_FRAMEWORK", ""))
if not os.path.isdir(FRAMEWORK):
    sys.exit("pass the path of a Dynamia Platform checkout (or set DYNAMIA_FRAMEWORK)")
OUT = os.path.join(ROOT, "src", "dynamia_data.rs")
SKIP_DIRS = {"node_modules", "target", ".git"}

# ZK classes whose lowercase simple name is the ZUL element (zul.wgt.Div -> div, Combobox -> combobox).
ZK_ROOTS = {"Div", "Span", "Combobox", "Bandbox", "Toolbarbutton", "Toolbar", "Label", "A", "Image", "Textbox",
            "Decimalbox", "Intbox", "Datebox", "Listbox", "Window", "Hlayout", "Vlayout", "Button", "Checkbox"}


def walk(pattern_end):
    for dirpath, dirs, files in os.walk(FRAMEWORK):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        for f in files:
            if f.endswith(pattern_end):
                yield os.path.join(dirpath, f)


def java_index():
    """fully qualified name -> path, for every Java source of the checkout."""
    index = {}
    for path in walk(".java"):
        m = re.search(r"[/\\]src[/\\]main[/\\]java[/\\](.+)\.java$", path)
        if m:
            index[m.group(1).replace(os.sep, ".")] = path
    return index


def clean_doc(text):
    text = re.sub(r"\{@(?:link|linkplain|code)\s+([^}]*)\}", lambda m: "`" + m.group(1).split()[-1].lstrip("#") + "`", text)
    text = re.sub(r"<[^>]+>", " ", text)
    text = re.sub(r"\s*\*\s*", " ", text)
    text = re.sub(r"@\w+.*", "", text)
    text = re.sub(r"\s+", " ", text).strip()
    return text


def first_sentence(text):
    text = clean_doc(text)
    m = re.match(r"(.+?[.!?])(\s|$)", text)
    return (m.group(1) if m else text)[:300]


def parse_class(path):
    src = open(path, encoding="utf-8").read()
    pkg = re.search(r"^package\s+([\w.]+);", src, re.M)
    pkg = pkg.group(1) if pkg else ""
    imports = dict((m.group(1).split(".")[-1], m.group(1)) for m in re.finditer(r"^import\s+([\w.]+);", src, re.M))
    decl = re.search(r"((?:/\*\*(?:(?!\*/).)*\*/\s*)?)(?:@\w+(?:\([^)]*\))?\s*)*(?:public\s+)?(?:abstract\s+)?class\s+(\w+)(?:<[^>{]*>)?(?:\s+extends\s+([\w.]+)(?:<[^>{]*>)?)?", src, re.S)
    doc, name, parent = ("", "", None)
    if decl:
        doc, name, parent = decl.group(1), decl.group(2), decl.group(3)
    setters = []
    for m in re.finditer(r"((?:/\*\*(?:(?!\*/).)*?\*/\s*)?)public\s+(?:final\s+)?void\s+set(\w+)\s*\(\s*(?:final\s+)?([\w.<>\[\], ?]+?)\s+\w+\s*\)", src, re.S):
        attr = m.group(2)
        attr = attr[0].lower() + attr[1:] if not attr[:2].isupper() else attr
        setters.append((attr, m.group(3).strip(), first_sentence(m.group(1)) if m.group(1) else ""))
    return {"pkg": pkg, "imports": imports, "doc": first_sentence(doc) if doc else "", "name": name, "parent": parent, "setters": setters}


def type_label(t):
    t = t.split("<")[0].split(".")[-1]
    return {"String": "string", "boolean": "boolean", "Boolean": "boolean", "int": "integer", "Integer": "integer",
            "long": "integer", "Long": "integer", "double": "decimal", "Double": "decimal", "float": "decimal",
            "BigDecimal": "decimal", "Class": "class"}.get(t, t)


def collect(fqn, index, depth=0):
    """(doc, base zul element, attrs) for a class and its Dynamia superclasses."""
    path = index.get(fqn)
    if not path or depth > 8:
        return "", None, []
    info = parse_class(path)
    attrs = list(info["setters"])
    base = None
    parent = info["parent"]
    if parent:
        simple = parent.split(".")[-1]
        pfqn = info["imports"].get(simple) or (parent if "." in parent else info["pkg"] + "." + parent)
        if pfqn in index:
            _, base, inherited = collect(pfqn, index, depth + 1)
            attrs += inherited
        elif simple in ZK_ROOTS:
            base = simple.lower()
        else:
            base = simple.lower()
    return info["doc"], base, attrs


def main():
    index = java_index()
    components = []
    for path in walk("lang-addon.xml"):
        root = ET.parse(path).getroot()
        for c in root.findall("component"):
            name = (c.findtext("component-name") or "").strip()
            cls = (c.findtext("component-class") or "").strip()
            if not name or not cls:
                continue
            ext = (c.findtext("extends") or "").strip()
            widget = (c.findtext("widget-class") or "").strip().split(".")[-1].lower()
            doc, base, attrs = collect(cls, index)
            base = base or ext or widget or "div"
            seen, unique = set(), []
            for a in attrs:
                if a[0] not in seen:
                    seen.add(a[0])
                    unique.append(a)
            unique.sort(key=lambda a: a[0])
            components.append((name, cls, base, doc, unique, os.path.relpath(path, FRAMEWORK)))
    components.sort(key=lambda c: c[0].lower())

    def lit(s):
        return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", " ") + '"'

    lines = [
        "//! Generated by scripts/gen_dynamia.py from the lang-addon.xml files and component sources of",
        "//! a Dynamia Platform checkout. Do not edit by hand.",
        "",
        "pub struct Component {",
        "    pub name: &'static str,",
        "    pub class: &'static str,",
        "    /// The ZUL element it behaves like (its attributes are added to its own).",
        "    pub base: &'static str,",
        "    pub doc: &'static str,",
        "    /// (attribute, type, doc)",
        "    pub attrs: &'static [(&'static str, &'static str, &'static str)],",
        "}",
        "",
        "pub static COMPONENTS: &[Component] = &[",
    ]
    for name, cls, base, doc, attrs, _ in components:
        lines.append("    Component {")
        lines.append(f"        name: {lit(name)},")
        lines.append(f"        class: {lit(cls)},")
        lines.append(f"        base: {lit(base)},")
        lines.append(f"        doc: {lit(doc)},")
        lines.append("        attrs: &[")
        for a, t, d in attrs:
            lines.append(f"            ({lit(a)}, {lit(type_label(t))}, {lit(d)}),")
        lines.append("        ],")
        lines.append("    },")
    lines.append("];")
    open(OUT, "w", encoding="utf-8").write("\n".join(lines) + "\n")
    print(f"wrote {OUT}: {len(components)} components, {sum(len(c[4]) for c in components)} attributes")


main()
