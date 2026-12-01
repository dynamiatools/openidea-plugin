#!/usr/bin/env python3
"""Generate src/props_data.rs: the `dynamia.*` application properties of a Dynamia Platform checkout.

Sources, all read from the Java code:
  1. `@ConfigurationProperties(prefix = "...")` classes: the prefix, each private field (name, type,
     initializer as default, Javadoc as description), nested classes included;
  2. `@Value("${key:default}")` injections, with `"${" + CONSTANT + ":default}"` resolved from the
     class's own `static final String` constants;
  3. other `"dynamia.xxx.yyy"` string literals (keys read through Environment or constants);
  4. scripts/properties_curated.json fills descriptions, types, defaults and allowed values the code
     does not say, and drops keys that are not Dynamia's.
Run from the plugin root:
    python3 -I scripts/gen_properties.py [path/to/framework]   (or set DYNAMIA_FRAMEWORK)
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FRAMEWORK = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("DYNAMIA_FRAMEWORK", ""))
if not os.path.isdir(FRAMEWORK):
    sys.exit("pass the path of a Dynamia Platform checkout (or set DYNAMIA_FRAMEWORK)")
OUT = os.path.join(ROOT, "src", "props_data.rs")
SKIP_DIRS = {"node_modules", "target", ".git", "test", "build"}
CURATED = json.load(open(os.path.join(ROOT, "scripts", "properties_curated.json"), encoding="utf-8"))


def java_files():
    for top in ("platform", "extensions", "themes"):
        for dirpath, dirs, files in os.walk(os.path.join(FRAMEWORK, top)):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
            for f in files:
                if f.endswith(".java") and f not in ("module-info.java", "package-info.java"):
                    yield os.path.join(dirpath, f)


def kebab(name):
    return re.sub(r"(?<=[a-z0-9])([A-Z])", lambda m: "-" + m.group(1).lower(), name).lower()


def label(ty):
    base = ty.split("<")[0].strip().split(".")[-1]
    return {"String": "string", "boolean": "boolean", "Boolean": "boolean", "int": "integer", "Integer": "integer",
            "long": "integer", "Long": "integer", "short": "integer", "double": "decimal", "Double": "decimal",
            "float": "decimal", "BigDecimal": "decimal", "Duration": "duration", "Map": "map", "List": "list",
            "Set": "list", "Class": "class", "Path": "string", "File": "string"}.get(base, base)


def clean_doc(text):
    text = re.sub(r"\{@(?:code|link|linkplain)\s+([^}]*)\}", lambda m: "`" + m.group(1).split()[-1] + "`", text)
    text = re.sub(r"</?(?:p|strong|b|i|em|code|ul|li)>", " ", text)
    text = re.sub(r"^\s*\*+\s?", "", text, flags=re.M)
    text = re.sub(r"@\w+.*", "", text, flags=re.S)
    return re.sub(r"\s+", " ", text).strip()


def default_of(init):
    if init is None:
        return ""
    init = init.strip()
    m = re.match(r'^"(.*)"$', init)
    if m:
        return m.group(1)
    m = re.match(r"^Duration\.of(Hours|Days|Minutes|Seconds|Millis)\((\d+)\)$", init)
    if m:
        unit = {"Hours": "h", "Days": "d", "Minutes": "m", "Seconds": "s", "Millis": "ms"}[m.group(1)]
        return m.group(2) + unit
    if re.match(r"^(true|false|-?\d+L?)$", init):
        return init.rstrip("L")
    m = re.match(r'^System\.getProperty\("java\.io\.tmpdir"\)\s*\+\s*"(.*)"$', init)
    if m:
        return "${java.io.tmpdir}" + m.group(1)
    return ""


def module_of(path):
    rel = os.path.relpath(path, FRAMEWORK).replace(os.sep, "/")
    parts = rel.split("/")
    # the module is the directory that holds `src`
    return "/".join(parts[: parts.index("src")]) if "src" in parts else "/".join(parts[:2])


FIELD = re.compile(
    r"(?P<doc>/\*\*(?:(?!\*/).)*\*/\s*)?(?:@\w+(?:\([^)]*\))?\s*)*private\s+(?!static)(?:final\s+)?"
    r"(?P<type>[\w.<>\[\], ?]+?)\s+(?P<name>\w+)\s*(?:=\s*(?P<init>[^;]+))?;",
    re.S,
)


def class_body(src, name):
    m = re.search(r"class\s+" + re.escape(name) + r"\b[^{]*\{", src)
    if not m:
        return None
    depth, i = 1, m.end()
    while i < len(src) and depth:
        depth += {"{": 1, "}": -1}.get(src[i], 0)
        i += 1
    return src[m.end():i - 1]


def fields_of(body, src, prefix, out, path, seen_classes=()):
    for m in FIELD.finditer(body):
        name, ty = m.group("name"), m.group("type").strip()
        key = f"{prefix}.{kebab(name)}"
        simple = ty.split("<")[0].split(".")[-1]
        nested = class_body(src, simple) if simple not in seen_classes and simple[:1].isupper() else None
        if nested is not None and simple not in ("String", "Duration", "Map", "List", "Set", "Class", "Path"):
            fields_of(nested, src, key, out, path, seen_classes + (simple,))
            continue
        out[key] = {
            "ty": label(ty),
            "default": default_of(m.group("init")),
            "doc": first_sentence(m.group("doc") or ""),
            "module": module_of(path),
        }


def first_sentence(doc):
    doc = clean_doc(doc)
    m = re.match(r"(.+?[.!?])(\s|$)", doc)
    return (m.group(1) if m else doc)[:280]


def main():
    props = {}
    for path in java_files():
        src = open(path, encoding="utf-8", errors="replace").read()
        if "dynamia." not in src and "@ConfigurationProperties" not in src:
            continue
        mod = module_of(path)
        consts = dict(re.findall(r'static\s+final\s+String\s+(\w+)\s*=\s*"([^"]+)"', src))
        # 1. @ConfigurationProperties classes
        for m in re.finditer(r'@ConfigurationProperties\(\s*(?:prefix\s*=\s*)?"([^"]+)"\s*\)\s*(?:@\w+(?:\([^)]*\))?\s*)*public\s+class\s+(\w+)', src):
            prefix, cls = m.groups()
            body = class_body(src, cls)
            if body:
                fields_of(body, src, prefix, props, path, (cls,))
        # 2. @Value("${key:default}")
        for m in re.finditer(r'@Value\("\$\{([a-zA-Z][\w.-]*)(?::([^}"]*))?\}"\)\s*(?:(?:private|public|protected|final|static)\s+)*([\w<>.]+)\s+\w+', src):
            key, default, ty = m.groups()
            props.setdefault(key, {"ty": label(ty), "default": default or "", "doc": "", "module": mod})
        for m in re.finditer(r'@Value\("\$\{"\s*\+\s*(\w+)\s*\+\s*":([^}"]*)\}"\)\s*(?:(?:private|public|protected|final|static)\s+)*([\w<>.]+)\s+\w+', src):
            const, default, ty = m.groups()
            key = consts.get(const)
            if key:
                props.setdefault(key, {"ty": label(ty), "default": default, "doc": "", "module": mod})
        # 3. other literals
        for key in re.findall(r'"(dynamia\.[a-z0-9]+(?:-[a-z0-9]+)*(?:\.[a-z0-9]+(?:-[a-z0-9]+)*)+)"', src):
            props.setdefault(key, {"ty": "", "default": "", "doc": "", "module": mod})
    # 4. curated: fill gaps, add keys known only from the skill, drop foreign keys
    for key, c in CURATED.items():
        if key.startswith("_"):
            continue
        if c.get("_skip"):
            props.pop(key, None)
            continue
        p = props.setdefault(key, {"ty": "", "default": "", "doc": "", "module": ""})
        for field, name in (("type", "ty"), ("default", "default"), ("doc", "doc")):
            if c.get(field) and not p[name]:
                p[name] = c[field]
        if c.get("values"):
            p["values"] = c["values"]
    # prefixes seen only as the string of a @ConfigurationProperties are not properties
    prefixes = {k for k in props if any(o != k and o.startswith(k + ".") for o in props)}
    for k in list(props):
        if k in prefixes and not props[k]["doc"] and not props[k]["ty"]:
            del props[k]
    for k, p in props.items():
        p["ty"] = p["ty"] or "string"
        p["values"] = p.get("values", [])
    keys = sorted(props)

    def lit(s):
        return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", " ") + '"'

    lines = [
        "//! Generated by scripts/gen_properties.py from a Dynamia Platform checkout. Do not edit by hand.",
        "",
        "pub struct Property {",
        "    pub key: &'static str,",
        "    pub ty: &'static str,",
        "    pub default: &'static str,",
        "    pub doc: &'static str,",
        "    /// Where the framework declares it.",
        "    pub module: &'static str,",
        "    /// The values worth suggesting (an enum, or a flag's `true`/`false` when known).",
        "    pub values: &'static [&'static str],",
        "}",
        "",
        "pub static PROPERTIES: &[Property] = &[",
    ]
    for k in keys:
        p = props[k]
        vals = ", ".join(lit(v) for v in p["values"])
        lines.append(f"    Property {{ key: {lit(k)}, ty: {lit(p['ty'])}, default: {lit(p['default'])}, doc: {lit(p['doc'])}, module: {lit(p['module'])}, values: &[{vals}] }},")
    lines.append("];")
    open(OUT, "w", encoding="utf-8").write("\n".join(lines) + "\n")
    print(f"wrote {OUT}: {len(keys)} properties")
    for k in keys:
        p = props[k]
        print(f"  {k:55} {p['ty']:9} {p['default'][:22]:22} {'doc' if p['doc'] else '---'}  {p['module']}")


main()
