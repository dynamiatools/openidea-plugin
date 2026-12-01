# Dynamia Platform for OpenIDEA

Everything you need to build apps with [Dynamia Platform](https://dynamia.tools) without leaving the editor: smart help in your ZUL screens, view descriptors and `application.yml`, clear icons for your framework classes, and a **New Project** command that sets a whole project up for you.

## What you get

**ZUL screens (ZK)**
- Tag and attribute suggestions for the standard ZK components, for Dynamia's own (`<viewer>`, `<entitypicker>`…) and for any ZK add-on your project uses.
- ViewModel help: type `vm.` inside `@bind(...)`, `@load(...)` or `@save(...)` and pick from your ViewModel's properties; complete `@command('...')` names and the `@init('...')` class.
- Hover, Ctrl+click to the class or field, highlighted component tags, and CSS or script help inside `<style>` and `<zscript>`.

**View descriptors (`META-INF/descriptors/*.yml`)**
- Suggestions for keys, views and components, and for the fields of your `beanClass` (even `customer.address.city`).
- Warnings for a misspelled key, `autofields: true`, or a group that names a field you did not declare, with a quick fix.

**`application.yml` and `application.properties`**
- Suggestions and documentation for every `dynamia.*` property of the framework, with defaults and allowed values.

**Your Java and Kotlin classes**
- A special icon, in the project tree and beside the annotation, for classes marked `@InstallAction`, `@Provider` or `@Listener`, and for your `ModuleProvider`s.
- An error when two pages of the same module share an id.

**Dynamia: New Project…**
- In the **Tools** menu (and Find Action). Answer a few questions and it creates a Dynamia project with the framework's own command line, then offers to open it.

## Permissions

The plugin always needs to **read the files of your open project** (`project.read`); it never changes them.

Everything else is optional, and each permission is asked when you install the plugin:

- **Running a program (`process:sh`)**: this is only for **Dynamia: New Project…**, to call the **Dynamia Tools CLI** (`dynamia new`). A program can't be started without your approval, so OpenIDEA asks first. The plugin uses `sh` for two things only: checking that `dynamia` is installed, and changing into the folder you picked to run `dynamia new` there. The values you typed (name, group, version…) are passed to it as plain arguments and are checked before, so they are never run as commands. If you don't allow it, the command still collects your answers and shows you the exact line to paste in a terminal.
- **Reading dependencies (`build.read`) and the Maven and Gradle caches (`fs.read`)**: read-only, to find the ZK components that your project's libraries bring, so their tags complete too. Without it you still get Dynamia's components and your own.

## Before you create a project

Install the Dynamia CLI (`npm install -g @dynamia-tools/cli`, needs Node.js 24 or later) and Git. The command tells you if something is missing.

## Good to know

- Suggestions for `dynamia.*` properties and Dynamia's ZK components come from one framework version; the plugin also reads your project's own `lang-addon.xml` and dependency jars.
- The plugin makes no network calls and sends nothing anywhere. (The Dynamia CLI itself downloads its project templates from GitHub when you create a project.)
