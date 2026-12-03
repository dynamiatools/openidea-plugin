# Changelog

## 0.10.5

When the plugin starts before the project is open, the scan now runs at the first editor event.

View descriptors know the `dataSetView`, `parentName` and `formView` keys, with completion of their values for the first two.

The `params` of a field complete the settable properties of its component: the setters of your own classes (`componentClass` or `component`), Dynamia and ZK add-on components, the attributes of standard ZK components, and the params every field takes. A `crudview` also offers `inplace`, `controller`, `parentName` and `genericType`, and one on a property that is not a collection is reported.

Fixes "activation timed out after 5s" on large projects: the project scan now runs as a task shown in the status bar. ZK components are only looked for when the project has a `.zul` file; the Java class icons are always assigned.

## 0.10.3

Rebuilt package; no functional change.

## 0.10.2

The ZUL tags and attributes now follow ZK 11 (197 elements, with new ones such as `avatar`, `badge`, `breadcrumb`, `carousel`, `chip` and `codeeditor`). The table is generated from the schema published at zkoss.org.

## 0.10.1

A friendlier description, with what each permission is for (running the Dynamia CLI included), in English and Spanish. MIT license. Requires OpenIDEA with plugin API 1.18 or later.

## 0.10.0

Dynamia properties in application.yml / application.properties (and bootstrap): completion of keys and values, hover documentation and a notice for unknown dynamia.* keys, read from the framework code without any Spring plugin.

## 0.9.2

The Java and Kotlin class icons are also assigned when the first source file opens (the plugin can start before the project), Kotlin ModuleProviders are detected, and the scan is logged.

## 0.9.1

The plugin icon is the Dynamia Tools website icon.

## 0.9.0

ZK components registered by add-ons (Dynamia Tools, the project's lang-addon.xml and the dependencies' jars) complete as tags and attributes, are coloured, show hover documentation and go to their class with Ctrl+click.

## 0.8.0

Dynamia: New Project… (Tools menu and Find Action) generates a project with the framework CLI; the official Dynamia logo is the plugin icon.

## 0.7.0

Special icons for Java classes annotated @InstallAction, @Provider or @Listener and for ModuleProvider implementations (project tree and editor gutter).

## 0.6.0

ZUL: the content of <style> is CSS and the content of <zscript> is Java (BeanShell), JavaScript or Groovy by its language attribute, with highlighting and the embedded language's completion.

## 0.5.1

Descriptors: groups.<g>.fields, hidden and sortFields complete from the fields declared in the descriptor (flow and block lists), and a group naming an undeclared field is flagged.

## 0.5.0

ZK binding annotations (@bind, @load, @save, @command, @global-command, @init, @id, @validator, @converter…) with snippets; ids at the start of an expression; binding parameters (before, after, validator, converter); properties of loop variables (each, template var).

## 0.4.0

Completion of customizer, componentClass, componentCustomizer, renderer and controller class names; Ctrl+click to the class or field in descriptors (beanClass, customizer, componentClass, field keys with dotted paths) and in ZUL (@init class, vm, vm.property, @command).

## 0.3.0

ZK MVVM in ZUL: completion of the class in @init(…), of the ViewModel properties and sub-properties after vm. (@bind(vm.messages)) and of @command and @global-command names.

## 0.2.1

A distinct icon per descriptor kind, for .zul and for .zhtml; icons by property type in completion; the ZK schema (zul.xsd) ships with the plugin.

## 0.2.0

Descriptors: completion of keys, views, components and the beanClass properties and sub-properties under fields:, checks and an autofields quick fix; ModuleProvider duplicate page ids; ZUL element and attribute completion; file templates.

## 0.1.0

ZUL files as XML.
