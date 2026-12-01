//! "Dynamia: New Project…": asks for the project's settings and runs the framework's CLI
//! (`dynamia new`, from `@dynamia-tools/cli`) in the folder the user picks.
//!
//! The CLI has no `--dir` flag: it creates `./<name>` in its working directory, and a plugin has
//! no working directory outside an open project. So it is started through `sh`, which changes to
//! the chosen folder first. Every value reaches `sh` as a positional parameter (never spliced into
//! the script), and each one is validated here before it does.
// shortcut: needs the `process:sh` grant (high risk, optional); without it the command prints the
// equivalent shell command to run by hand. Revisit if the CLI gains a `--dir` flag (then only
// `process:dynamia` is needed) or the IDE lets plugins pick a working directory.

use openidea_plugin::host::Command;
use openidea_plugin::{Error, NotificationLevel, PickItem, host};

pub const SCRIPT: &str = r#"cd "$1" || exit 2; name="$2"; shift 2; if [ -e "$name" ]; then echo "'$name' already exists in $PWD" >&2; exit 3; fi; exec "$@""#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scaffold {
    Both,
    Backend,
    Frontend,
}

impl Scaffold {
    fn flag(self) -> &'static str {
        match self {
            Scaffold::Both => "both",
            Scaffold::Backend => "backend",
            Scaffold::Frontend => "frontend",
        }
    }
    fn backend(self) -> bool {
        self != Scaffold::Frontend
    }
    fn frontend(self) -> bool {
        self != Scaffold::Backend
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub scaffold: Scaffold,
    pub backend_lang: String,
    pub group_id: String,
    pub artifact_id: String,
    pub version: String,
    pub description: String,
    pub frontend: String,
    pub package_manager: String,
    pub git: bool,
}

pub fn valid_name(n: &str) -> bool {
    (1..=64).contains(&n.len())
        && n.starts_with(|c: char| c.is_ascii_lowercase())
        && !n.ends_with('-')
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn valid_group(g: &str) -> bool {
    !g.is_empty()
        && g.len() <= 128
        && g.split('.').all(|s| {
            s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

pub fn valid_artifact(a: &str) -> bool {
    (1..=128).contains(&a.len())
        && a.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

pub fn valid_version(v: &str) -> bool {
    (1..=64).contains(&v.len()) && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

pub fn valid_description(d: &str) -> bool {
    d.chars().count() <= 200 && !d.chars().any(char::is_control)
}

/// The arguments after `dynamia`, every flag set so the CLI never prompts.
pub fn cli_args(s: &Spec) -> Vec<String> {
    let mut a: Vec<String> = ["new", "--name", &s.name, "--scaffold", s.scaffold.flag()].map(String::from).to_vec();
    if s.scaffold.backend() {
        a.extend(["--backend-lang", &s.backend_lang, "--group-id", &s.group_id, "--artifact-id", &s.artifact_id].map(String::from));
        a.extend(["--version", &s.version, "--description", &s.description].map(String::from));
    }
    if s.scaffold.frontend() {
        a.extend(["--frontend", &s.frontend, "--pm", &s.package_manager].map(String::from));
    }
    a.push("--yes".into());
    a.push(if s.git { "--git" } else { "--no-git" }.into());
    a
}

/// `sh -c SCRIPT dynamia-new <dir> <name> dynamia new …`
pub fn shell_command(dir: &str, s: &Spec) -> Command {
    let mut args: Vec<String> = ["-c", SCRIPT, "dynamia-new", dir, &s.name, "dynamia"].map(String::from).to_vec();
    args.extend(cli_args(s));
    Command { program: "sh".into(), args, env: Vec::new() }
}

/// The same thing as a line to paste in a terminal, with every value quoted.
pub fn manual_command(dir: &str, s: &Spec) -> String {
    let quote = |v: &str| format!("'{}'", v.replace('\'', r"'\''"));
    let cli: Vec<String> = cli_args(s).iter().map(|a| quote(a)).collect();
    format!("cd {} && dynamia {}", quote(dir), cli.join(" "))
}

/// A prompt that repeats until the answer is valid; `None` when the user gives up.
fn ask(prompt: &str, default: &str, valid: impl Fn(&str) -> bool, hint: &str) -> Result<Option<String>, Error> {
    let mut value = default.to_owned();
    loop {
        let label = if value == default { prompt.to_owned() } else { format!("{prompt} — {hint}") };
        let Some(answer) = host::input(&label, Some(&value))? else { return Ok(None) };
        let answer = answer.trim().to_owned();
        if valid(&answer) {
            return Ok(Some(answer));
        }
        value = answer;
    }
}

fn choose(title: &str, items: &[(&str, &str)]) -> Result<Option<String>, Error> {
    let items: Vec<PickItem> = items.iter().map(|(k, l)| PickItem::new(k, l)).collect();
    host::pick(title, &items)
}

/// Collects the settings; `None` when the user dismisses any question.
fn gather() -> Result<Option<Spec>, Error> {
    let Some(name) = ask("Project name (lowercase letters, digits and hyphens)", "my-app", valid_name, "use a-z, 0-9 and -")? else {
        return Ok(None);
    };
    let Some(scaffold) = choose(
        "What to generate",
        &[("both", "Backend + Frontend"), ("backend", "Backend only"), ("frontend", "Frontend only")],
    )?
    else {
        return Ok(None);
    };
    let scaffold = match scaffold.as_str() {
        "backend" => Scaffold::Backend,
        "frontend" => Scaffold::Frontend,
        _ => Scaffold::Both,
    };
    let mut spec = Spec {
        name: name.clone(),
        scaffold,
        backend_lang: "java".into(),
        group_id: "com.example".into(),
        artifact_id: name.clone(),
        version: "1.0.0-SNAPSHOT".into(),
        description: String::new(),
        frontend: "vue".into(),
        package_manager: "pnpm".into(),
        git: false,
    };
    if scaffold.backend() {
        let Some(lang) = choose("Backend language", &[("java", "Java"), ("kotlin", "Kotlin"), ("groovy", "Groovy")])? else {
            return Ok(None);
        };
        spec.backend_lang = lang;
        let Some(g) = ask("Group ID", "com.example", valid_group, "lowercase packages like com.acme")? else { return Ok(None) };
        spec.group_id = g;
        let Some(a) = ask("Artifact ID", &name, valid_artifact, "use a-z, 0-9, . _ -")? else { return Ok(None) };
        spec.artifact_id = a;
        let Some(v) = ask("Version", "1.0.0-SNAPSHOT", valid_version, "letters, digits and . _ - +")? else { return Ok(None) };
        spec.version = v;
        let Some(d) = ask("Description (optional)", "", valid_description, "up to 200 characters, one line")? else {
            return Ok(None);
        };
        spec.description = d;
    }
    if scaffold.frontend() {
        let Some(f) = choose("Frontend framework", &[("vue", "Vue 3"), ("react", "React")])? else { return Ok(None) };
        spec.frontend = f;
        let Some(pm) = choose("Package manager", &[("pnpm", "pnpm"), ("npm", "npm"), ("yarn", "yarn")])? else {
            return Ok(None);
        };
        spec.package_manager = pm;
    }
    let Some(git) = choose("Initialize a git repository?", &[("no", "No"), ("yes", "Yes")])? else { return Ok(None) };
    spec.git = git == "yes";
    Ok(Some(spec))
}

fn summary(dir: &str, s: &Spec) -> String {
    let mut lines = vec![format!("{dir}/{}", s.name), format!("Generate: {}", s.scaffold.flag())];
    if s.scaffold.backend() {
        lines.push(format!("Backend: {} · {}:{}:{}", s.backend_lang, s.group_id, s.artifact_id, s.version));
    }
    if s.scaffold.frontend() {
        lines.push(format!("Frontend: {} · {}", s.frontend, s.package_manager));
    }
    lines.push(format!("Git: {}", if s.git { "yes" } else { "no" }));
    lines.join("\n")
}

const INSTALL_HELP: &str = "The Dynamia CLI is not installed (or not on the IDE's PATH).\n\
Install it with `npm install -g @dynamia-tools/cli` (needs Node 24 or newer), or run \
`curl -fsSL https://get.dynamia.tools | bash` in a terminal, then try again.";

/// The whole flow, from the command.
pub fn run() -> Result<Option<String>, Error> {
    // Is `sh` allowed, and is the CLI on the PATH the IDE gives it?
    let probe = Command { program: "sh".into(), args: vec!["-c".into(), "command -v dynamia".into()], env: Vec::new() };
    match host::run_command(&probe, None, None) {
        Ok(out) if out.status == Some(0) => {}
        Ok(_) => return Ok(Some(INSTALL_HELP.into())),
        Err(Error::Denied(_)) => {
            // Still useful: collect the settings and show the line to run by hand.
            return manual_only();
        }
        Err(e) => return Err(e),
    }
    let Some(spec) = gather()? else { return Ok(None) };
    let Some(dir) = host::pick_directory("Where to create the project", None)? else { return Ok(None) };
    if !host::confirm("Create Dynamia project?", &summary(&dir, &spec))? {
        return Ok(None);
    }
    let task = host::begin_task(&format!("Creating Dynamia project {}", spec.name), true);
    task.report(0, None, Some("running dynamia new"));
    let out = host::run_command(&shell_command(&dir, &spec), None, None)?;
    let log = format!("{}{}", out.stdout, out.stderr);
    let _ = host::output_append("dynamia-new", &format!("$ {}\n{log}\n", manual_command(&dir, &spec)));
    if out.status != Some(0) {
        let tail: Vec<&str> = log.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        host::notify(NotificationLevel::Error, "Dynamia: project not created", &tail.join("\n"));
        return Err(Error::Failed(format!("dynamia new exited with {:?}", out.status)));
    }
    let path = format!("{}/{}", dir.trim_end_matches(['/', '\\']), spec.name);
    host::notify(NotificationLevel::Info, "Dynamia project created", &path);
    if host::confirm("Open the new project?", &path)? {
        host::open_project(&path, true)?;
    }
    Ok(Some(format!("Created {path}")))
}

fn manual_only() -> Result<Option<String>, Error> {
    let Some(spec) = gather()? else { return Ok(None) };
    let Some(dir) = host::pick_directory("Where to create the project", None)? else { return Ok(None) };
    Ok(Some(format!(
        "Running the CLI needs the optional `process:sh` permission (Settings › Plugins › Dynamia Platform). \
         Or run this in a terminal:\n{}",
        manual_command(&dir, &spec)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Spec {
        Spec {
            name: "shop".into(),
            scaffold: Scaffold::Both,
            backend_lang: "java".into(),
            group_id: "com.acme".into(),
            artifact_id: "shop".into(),
            version: "1.0.0-SNAPSHOT".into(),
            description: String::new(),
            frontend: "vue".into(),
            package_manager: "pnpm".into(),
            git: false,
        }
    }

    #[test]
    fn validates_what_reaches_the_cli() {
        assert!(valid_name("shop") && valid_name("my-app2") && !valid_name("Shop") && !valid_name("-a") && !valid_name("a-") && !valid_name("a b") && !valid_name(""));
        assert!(!valid_name("a;rm") && !valid_name("../x") && !valid_name(&"a".repeat(65)));
        assert!(valid_group("com.acme") && valid_group("io.dynamia_tools") && !valid_group("com..x") && !valid_group("Com.x") && !valid_group("com.acme;ls"));
        assert!(valid_artifact("shop-api") && valid_artifact("a.b_c") && !valid_artifact("-x") && !valid_artifact("a b") && !valid_artifact("a$(x)"));
        assert!(valid_version("1.0.0-SNAPSHOT") && valid_version("26.11.7") && !valid_version("1 0") && !valid_version("1;2") && !valid_version(""));
        assert!(valid_description("") && valid_description("A shop") && !valid_description("a\nb") && !valid_description(&"x".repeat(201)));
    }

    #[test]
    fn the_cli_gets_every_flag_for_what_was_chosen() {
        assert_eq!(
            cli_args(&spec()).join(" "),
            "new --name shop --scaffold both --backend-lang java --group-id com.acme --artifact-id shop --version 1.0.0-SNAPSHOT --description  --frontend vue --pm pnpm --yes --no-git"
        );
        let backend = Spec { scaffold: Scaffold::Backend, git: true, description: "A shop".into(), ..spec() };
        let a = cli_args(&backend);
        assert!(a.contains(&"--backend-lang".into()) && !a.contains(&"--frontend".into()) && !a.contains(&"--pm".into()));
        assert_eq!(&a[a.len() - 2..], ["--yes", "--git"]);
        assert_eq!(a[a.iter().position(|x| x == "--description").unwrap() + 1], "A shop");
        let front = Spec { scaffold: Scaffold::Frontend, ..spec() };
        let f = cli_args(&front);
        assert!(f.contains(&"--frontend".into()) && !f.contains(&"--backend-lang".into()) && !f.contains(&"--group-id".into()));
    }

    #[test]
    fn values_travel_as_positional_parameters_and_never_inside_the_script() {
        let hostile = Spec { description: "x'; rm -rf ~ #".into(), ..spec() };
        let c = shell_command("/home/u/My Projects", &hostile);
        assert_eq!(c.program, "sh");
        assert_eq!(&c.args[..2], ["-c", SCRIPT]);
        assert_eq!(&c.args[2..7], ["dynamia-new", "/home/u/My Projects", "shop", "dynamia", "new"]);
        assert!(c.args.contains(&"x'; rm -rf ~ #".to_owned()));
        assert!(!SCRIPT.contains("rm") && !SCRIPT.contains("shop") && !SCRIPT.contains("My Projects"));
        let line = manual_command("/home/u/My Projects", &hostile);
        assert!(line.starts_with("cd '/home/u/My Projects' && dynamia 'new'"), "{line}");
        assert!(line.contains(r"'x'\''; rm -rf ~ #'"), "single quotes are escaped: {line}");
    }
}
