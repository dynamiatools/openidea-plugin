# Dynamia Platform for OpenIDEA

<img src="icon.svg" alt="Dynamia Tools" width="72" align="right">

Everything you need to build apps with [Dynamia Platform](https://dynamia.tools) without leaving [OpenIDEA](https://github.com/l0ng-ai/openidea): smart help in your ZUL screens, view descriptors and `application.yml`, clear icons for your framework classes, and a **New Project** command that sets a whole project up for you.

*Español: [docs/description.es.md](docs/description.es.md).*

## Features

| Where | What you get |
| --- | --- |
| **ZUL screens (ZK)** | Tag and attribute suggestions for ZK, Dynamia's components (`<viewer>`, `<entitypicker>`…) and the add-ons your project uses. `vm.` property help in `@bind`/`@load`/`@save`, `@command` and `@init` completion, hover, Ctrl+click, highlighted tags, CSS and script help in `<style>` and `<zscript>`. |
| **View descriptors** (`META-INF/descriptors/*.yml`) | Suggestions for keys, views, components and the fields of your `beanClass` (`customer.address.city` too), warnings and a quick fix. |
| **`application.yml` / `.properties`** | Suggestions, hover docs and defaults for every `dynamia.*` property of the framework. |
| **Java and Kotlin classes** | Special icons for `@InstallAction`, `@Provider`, `@Listener` and `ModuleProvider` classes, in the tree and in the gutter. A check for duplicate page ids. |
| **Dynamia: New Project…** | In the **Tools** menu: creates a project with the Dynamia CLI. |

## Install

1. Get `dist/plugin.wasm` together with `plugin.toml`, `icon*.svg`, `languages/`, `templates/`, `icons/` and `docs/` (clone this repository).
2. In OpenIDEA: **Settings › Plugins › Install Plugin from Disk…** and choose the folder.
   Developers can instead run `openidea-plugin link <folder>` and use **Reload** after each build.

Needs OpenIDEA with plugin API 1.18 or later (OpenIDEA 0.1.56 or newer).

## Permissions

The plugin reads the files of your open project (`project.read`) and never changes them. Everything else is optional and asked when you install it:

- **`process:sh`** lets **Dynamia: New Project…** call the **Dynamia Tools CLI** (`dynamia new`). It uses `sh` only to check that `dynamia` is installed and to change into the folder you picked before running it. What you type is passed as plain arguments after being validated, never as shell code. Without this permission the command shows the line to run yourself in a terminal.
- **`build.read`**, **`fs.read:~/.m2/repository`** and **`fs.read:~/.gradle/caches/modules-2/files-2.1`** (read-only) let it find the ZK components that your project's libraries register.

To create projects you need the CLI (`npm install -g @dynamia-tools/cli`, Node.js 24+) and Git.

## Build from source

You need Rust and the `wasm32-wasip2` target. The plugin builds against the plugin API of OpenIDEA 0.1.56 (the tag in `Cargo.toml`).

```sh
cargo test --lib                       # logic, against the SDK's mock host
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin
openidea-plugin build                  # → dist/plugin.wasm, then checks the package
```

The tables of Dynamia's ZK components (`src/dynamia_data.rs`), of its `dynamia.*` properties (`src/props_data.rs`) and of ZUL elements (`src/zul_data.rs`) are generated:

```sh
python3 -I scripts/gen_dynamia.py   /path/to/dynamia-platform    # ZK components
python3 -I scripts/gen_properties.py /path/to/dynamia-platform   # application properties
python3 -I scripts/gen_zul.py                                    # ZUL schema, downloaded from zkoss.org
```

`DYNAMIA_FRAMEWORK=/path/to/dynamia-platform cargo test --lib` also checks the properties against the framework's example apps.

## License

[MIT](LICENSE). The component and property tables are generated from [Dynamia Platform](https://github.com/dynamiatools/framework) (Apache-2.0). The ZUL element table is derived from ZK's `zul.xsd` (LGPL-3.0), which the generator downloads from [zkoss.org](https://www.zkoss.org/2005/zul/zul.xsd) when you run it; the schema file itself is not included here.
