//! Layer rules between the modules inside a crate (docs/CONVENTIONS.md, section 7.1).
//!
//! Cargo checks dependencies between crates; inside a crate any module can use any
//! other. These rules give a crate's top-level modules an order: a module may use
//! modules of **lower** layers only, modules of the same layer are independent of
//! each other, and some layers may not name some external crates (for example
//! no wgpu outside the renderer and the application). Every top-level module must
//! belong to a layer, so a new module cannot slip past the rules.
//!
//! The check reads the sources, with comments and string contents removed: it
//! looks for `crate::<module>` paths (grouped `crate::{a, b}` imports included),
//! `super::` chains that climb to the crate root (inline `mod` blocks counted),
//! globs of the crate root and aliases of it, and the names of forbidden crates as
//! whole identifiers. It is a text check, so it stays simple: reach other layers
//! with `crate::` paths. What it cannot see (a forbidden crate reached through a
//! lower layer's public field) is the reviewer's job.

use std::path::{Path, PathBuf};

pub struct ModuleRule {
    pub krate: &'static str,
    /// The source directory, as path components from the workspace root.
    pub source: &'static [&'static str],
    /// Lowest layer first. Modules that do not exist yet are allowed: the rule
    /// already knows where they go.
    pub layers: &'static [&'static [&'static str]],
    /// The crate root's file (`main` for `main.rs`): it may declare only modules
    /// that belong to a layer or are listed in `outside_layers`.
    pub entry: &'static str,
    /// Top-level modules outside the layers: test-only modules.
    pub outside_layers: &'static [&'static str],
    /// External crates a module may not name: (module, crates).
    pub forbidden_crates: &'static [(&'static str, &'static [&'static str])],
}

const NO_GPU_OR_WINDOW: &[&str] = &["wgpu", "winit"];

pub const MODULE_RULES: &[ModuleRule] = &[
    ModuleRule {
        krate: "rol-client",
        source: &["crates", "client", "src"],
        layers: &[
            // 1. platform: the GPU, and later input mapping, the network adapter, audio
            &["render", "input", "net", "audio"],
            // 2. tools: debug drawing, debug text, statistics
            &["debug"],
            // 3. presentation: the scene (and later its mirrors) and the UI (MVVM)
            &["scene", "ui"],
            // 4. application: modes, the frame loop, wiring
            &["app"],
        ],
        entry: "main",
        outside_layers: &["acceptance_tests", "shader_tests"],
        forbidden_crates: &[
            ("debug", NO_GPU_OR_WINDOW),
            ("scene", NO_GPU_OR_WINDOW),
            ("ui", NO_GPU_OR_WINDOW),
        ],
    },
    // The domain's layers (milestone 13, D11 (c); docs/CONVENTIONS.md, section 5.1): the check
    // holds the modules that exist, their roles written in the conventions; a later milestone
    // adds its modules (a rule context such as `combat` between the value types and the
    // aggregates) with the planner reviewing the change.
    ModuleRule {
        krate: "rol-server",
        source: &["crates", "server", "src"],
        layers: &[
            // 1. ids and value types
            &["id", "name", "area", "facing", "random"],
            // 2. rule contexts: who stands near whom (milestone 14, D2 (x)); milestone 15's
            // combat joins them
            &["spatial", "combat", "item", "progression", "skill"],
            // 3. aggregates
            &["player", "monster"],
            // 4. the space, which owns the aggregates and orchestrates them
            &["space"],
        ],
        entry: "lib",
        outside_layers: &[],
        forbidden_crates: &[],
    },
];

/// Checks every rule against the sources. Returns one message per violation.
pub fn check(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for rule in MODULE_RULES {
        let source_dir = rule
            .source
            .iter()
            .fold(root.to_path_buf(), |path, part| path.join(part));
        match top_level_modules(&source_dir) {
            Ok(modules) => {
                for (module, files) in modules {
                    violations.extend(check_module(rule, &source_dir, &module, &files));
                }
            }
            Err(error) => violations.push(format!(
                "{}: cannot read {}: {error}",
                rule.krate,
                source_dir.display()
            )),
        }
    }
    violations
}

fn no_layer_message(rule: &ModuleRule, module: &str) -> String {
    format!(
        "architecture: {} module `{module}` belongs to no layer; add it to a layer in \
         crates/xtask/src/module_layers.rs and docs/CONVENTIONS.md, section 7.1",
        rule.krate
    )
}

fn layer_of(rule: &ModuleRule, module: &str) -> Option<usize> {
    rule.layers.iter().position(|layer| layer.contains(&module))
}

fn check_module(
    rule: &ModuleRule,
    source_dir: &Path,
    module: &str,
    files: &[PathBuf],
) -> Vec<String> {
    if module == rule.entry {
        // the crate root: every module it declares must belong to a layer
        return files
            .iter()
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .flat_map(|source| unlayered_root_modules(rule, &source))
            .map(|name| no_layer_message(rule, &name))
            .collect();
    }
    if rule.outside_layers.contains(&module) {
        return Vec::new();
    }
    if layer_of(rule, module).is_none() {
        return vec![no_layer_message(rule, module)];
    }
    let mut violations = Vec::new();
    for file in files {
        let relative = file.strip_prefix(source_dir).unwrap_or(file);
        let label = relative.display().to_string();
        match std::fs::read_to_string(file) {
            Ok(source) => violations.extend(violations_in_source(
                rule,
                module,
                module_depth(relative),
                &source,
                &label,
            )),
            Err(error) => violations.push(format!("{}: cannot read {label}: {error}", rule.krate)),
        }
    }
    violations
}

/// The violations in one source file of `module`. `depth` is how deep the file's
/// module is: 1 for `render.rs` or `render/mod.rs`, 2 for `render/lines.rs`.
pub fn violations_in_source(
    rule: &ModuleRule,
    module: &str,
    depth: usize,
    source: &str,
    label: &str,
) -> Vec<String> {
    let own_layer = layer_of(rule, module).expect("checked by the caller");
    let code = code_only(source);
    let mut violations = Vec::new();
    for reference in references(&code, depth) {
        let target = match reference {
            Reference::Module(target) => target,
            Reference::Everything => {
                violations.push(format!(
                    "architecture: {} `{label}` imports everything from the crate root, which \
                     includes the layers above `{module}`; import the lower layers by name \
                     (docs/CONVENTIONS.md, section 7.1)",
                    rule.krate
                ));
                continue;
            }
            Reference::RootAlias => {
                violations.push(format!(
                    "architecture: {} `{label}` gives the crate root another name, which hides \
                     the paths the layer check reads; use `crate::` (docs/CONVENTIONS.md, \
                     section 7.1)",
                    rule.krate
                ));
                continue;
            }
        };
        let Some(target_layer) = layer_of(rule, &target) else {
            continue; // the entry point, a test module, or not a module at all
        };
        let wrong = target_layer > own_layer || (target_layer == own_layer && target != module);
        if wrong {
            violations.push(format!(
                "architecture: {} `{label}` (layer {}, `{module}`) uses `{target}` (layer {}): a \
                 module may only use lower layers, and modules of one layer are independent \
                 (docs/CONVENTIONS.md, section 7.1)",
                rule.krate,
                own_layer + 1,
                target_layer + 1
            ));
        }
    }
    if let Some((_, crates)) = rule
        .forbidden_crates
        .iter()
        .find(|(forbidden_for, _)| *forbidden_for == module)
    {
        for krate in crates.iter().filter(|krate| names_word(&code, krate)) {
            violations.push(format!(
                "architecture: {} `{label}` uses `{krate}`, which `{module}` may not name \
                 (docs/CONVENTIONS.md, section 7.1)",
                rule.krate
            ));
        }
    }
    violations
}

/// The modules the crate root (`main.rs`) declares, inline or from a file, that
/// belong to no layer: a module written inside `main.rs` must not escape the rules.
pub fn unlayered_root_modules(rule: &ModuleRule, source: &str) -> Vec<String> {
    let code = code_only(source);
    let depths = inline_depths(&code);
    word_indices(&code, "mod")
        .filter(|&index| depths[index] == 0)
        .map(|index| leading_identifier(&code[index + "mod".len()..]).to_string())
        .filter(|name| {
            !name.is_empty()
                && layer_of(rule, name).is_none()
                && !rule.outside_layers.contains(&name.as_str())
        })
        .collect()
}

/// What a path from the crate root refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reference {
    /// A top-level module, by name.
    Module(String),
    /// A glob of the crate root (`crate::*`): every top-level module at once.
    Everything,
    /// `use crate as other;`: later paths through `other` cannot be read.
    RootAlias,
}

/// The source with comments removed and the contents of string and character
/// literals blanked, so a path written in a comment or a message is not code.
pub fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let blank = |character: char| if character == '\n' { '\n' } else { ' ' };
    let mut code = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let character = chars[i];
        let next = chars.get(i + 1).copied();
        let previous = i.checked_sub(1).map(|p| chars[p]);
        if character == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                code.push(' ');
                i += 1;
            }
        } else if character == '/' && next == Some('*') {
            // block comments nest in Rust
            let mut nesting = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    nesting += 1;
                    code.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    nesting -= 1;
                    code.push_str("  ");
                    i += 2;
                    if nesting == 0 {
                        break;
                    }
                } else {
                    code.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if character == 'r'
            && matches!(next, Some('"' | '#'))
            && !previous.is_some_and(|p| is_identifier_char(p) && p != 'b')
            && chars[i + 1..].iter().find(|&&c| c != '#') == Some(&'"')
        {
            // raw string: r"...", r#"..."#, br"..."
            let hashes = chars[i + 1..].iter().take_while(|&&c| c == '#').count();
            let closing: Vec<char> = std::iter::once('"')
                .chain(std::iter::repeat_n('#', hashes))
                .collect();
            code.push(' ');
            i += 2 + hashes;
            code.push_str(&" ".repeat(1 + hashes));
            while i < chars.len() && !chars[i..].starts_with(&closing) {
                code.push(blank(chars[i]));
                i += 1;
            }
            code.push_str(&" ".repeat(closing.len()));
            i += closing.len();
        } else if character == '"' {
            code.push('"');
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    code.push(' ');
                    i += 1;
                }
                if i < chars.len() {
                    code.push(blank(chars[i]));
                    i += 1;
                }
            }
            code.push('"');
            i += 1;
        } else if character == '\'' && next == Some('\\') {
            // an escaped character literal: '\n', '\'', '\u{7F}'
            code.push('\'');
            i += 3;
            while i < chars.len() && chars[i] != '\'' {
                i += 1;
            }
            code.push_str("  '");
            i += 1;
        } else if character == '\'' && chars.get(i + 2) == Some(&'\'') {
            code.push_str("' '");
            i += 3;
        } else {
            // anything else, a lifetime ('a) included
            code.push(character);
            i += 1;
        }
    }
    code
}

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The byte indices where `word` appears as a whole identifier.
fn word_indices<'a>(code: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    code.match_indices(word)
        .map(|(index, _)| index)
        .filter(move |&index| {
            let before = code[..index].chars().next_back();
            let after = code[index + word.len()..].chars().next();
            !before.is_some_and(is_identifier_char) && !after.is_some_and(is_identifier_char)
        })
}

/// Whether `word` appears as a whole identifier (an external crate's name, used
/// in a path, an import, an alias or `extern crate`).
fn names_word(code: &str, word: &str) -> bool {
    word_indices(code, word).next().is_some()
}

fn leading_identifier(text: &str) -> &str {
    let text = text.trim_start();
    let end = text
        .find(|character: char| !is_identifier_char(character))
        .unwrap_or(text.len());
    &text[..end]
}

/// How many inline `mod name { ... }` blocks enclose each byte of `code` (they
/// make a `super::` chain need one more step to reach the crate root).
fn inline_depths(code: &str) -> Vec<usize> {
    let mut depths = vec![0; code.len() + 1];
    let mut open: Vec<bool> = Vec::new();
    let mut inside = 0;
    for (index, character) in code.char_indices() {
        depths[index] = inside;
        match character {
            '{' => {
                let before = code[..index].trim_end();
                let name = before
                    .rsplit(|c: char| !is_identifier_char(c))
                    .next()
                    .unwrap_or("");
                let before_name = before[..before.len() - name.len()].trim_end();
                let is_module = !name.is_empty()
                    && before_name.ends_with("mod")
                    && !before_name[..before_name.len() - 3]
                        .chars()
                        .next_back()
                        .is_some_and(is_identifier_char);
                open.push(is_module);
                inside += usize::from(is_module);
            }
            // closing a module block leaves one level of inline modules
            '}' => inside -= usize::from(open.pop() == Some(true)),
            _ => {}
        }
    }
    depths[code.len()] = inside;
    depths
}

/// What the paths from the crate root name: `crate::a::...`, the items of
/// `crate::{a::x, b}`, globs, `use crate as`, and `super::` chains long enough to
/// climb to the crate root from a file of this `depth` (inline modules count).
pub fn references(code: &str, depth: usize) -> Vec<Reference> {
    let mut found = Vec::new();
    let classify = |rest: &str, found: &mut Vec<Reference>| {
        let rest = rest.trim_start();
        if rest.starts_with('*') {
            found.push(Reference::Everything);
        } else if let Some(group) = rest.strip_prefix('{') {
            for item in grouped_items(group) {
                if item.trim_start().starts_with('*') {
                    found.push(Reference::Everything);
                } else {
                    found.push(Reference::Module(leading_identifier(item).to_string()));
                }
            }
        } else {
            found.push(Reference::Module(leading_identifier(rest).to_string()));
        }
    };
    for index in word_indices(code, "crate") {
        let rest = code[index + "crate".len()..].trim_start();
        if let Some(path) = rest.strip_prefix("::") {
            classify(path, &mut found);
        } else if rest
            .strip_prefix("as")
            .is_some_and(|after| !after.chars().next().is_some_and(is_identifier_char))
        {
            found.push(Reference::RootAlias);
        }
    }
    let depths = inline_depths(code);
    for index in word_indices(code, "super") {
        // only the start of a chain
        if code[..index].trim_end().ends_with("::") {
            continue;
        }
        let mut rest = &code[index..];
        let mut climbs = 0;
        while let Some(next) = rest.strip_prefix("super") {
            let Some(next) = next.trim_start().strip_prefix("::") else {
                break;
            };
            climbs += 1;
            rest = next.trim_start();
        }
        // a chain that reaches the crate root names top-level modules next
        if climbs >= depth + depths[index] {
            classify(rest, &mut found);
        }
    }
    found.retain(|reference| match reference {
        Reference::Module(name) => !name.is_empty() && name != "self",
        _ => true,
    });
    found.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    found.dedup();
    found
}

/// The text of each top-level item of a `{...}` group (the text after the opening
/// brace).
fn grouped_items(group: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut nesting = 0;
    let mut item_start = 0;
    for (index, character) in group.char_indices() {
        match character {
            '{' => nesting += 1,
            '}' if nesting == 0 => {
                items.push(&group[item_start..index]);
                break;
            }
            '}' => nesting -= 1,
            ',' if nesting == 0 => {
                items.push(&group[item_start..index]);
                item_start = index + 1;
            }
            _ => {}
        }
    }
    items.retain(|item| !item.trim().is_empty());
    items
}

/// Module depth of a file, from its path inside the source directory.
fn module_depth(relative: &Path) -> usize {
    let components = relative.components().count();
    let is_mod_file = relative.file_name().is_some_and(|name| name == "mod.rs");
    if is_mod_file {
        components - 1
    } else {
        components
    }
}

/// The top-level modules of a source directory (`name.rs` files and `name/`
/// directories) with every `.rs` file of each.
fn top_level_modules(source_dir: &Path) -> std::io::Result<Vec<(String, Vec<PathBuf>)>> {
    let mut modules = Vec::new();
    for entry in std::fs::read_dir(source_dir)? {
        let path = entry?.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string());
            let mut files = Vec::new();
            collect_rust_files(&path, &mut files)?;
            modules.extend(name.map(|name| (name, files)));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string());
            modules.extend(name.map(|name| (name, vec![path.clone()])));
        }
    }
    modules.sort();
    Ok(modules)
}

fn collect_rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &ModuleRule = &MODULE_RULES[0];

    fn violations(module: &str, depth: usize, source: &str) -> Vec<String> {
        violations_in_source(RULE, module, depth, source, "file.rs")
    }

    fn modules(names: &[&str]) -> Vec<Reference> {
        names
            .iter()
            .map(|name| Reference::Module(name.to_string()))
            .collect()
    }

    #[test]
    fn plain_and_grouped_crate_paths_are_found() {
        let code = "use crate::render::Viewpoint;\nuse crate::{debug::DebugLines, scene};\n\
                    let x = crate::app::run();";
        assert_eq!(
            references(code, 1),
            modules(&["app", "debug", "render", "scene"])
        );
    }

    #[test]
    fn grouped_imports_over_several_lines_are_found() {
        let code = "use crate::{\n    render::{GpuContext, Renderer},\n    scene::Scene,\n};";
        assert_eq!(references(code, 1), modules(&["render", "scene"]));
    }

    #[test]
    fn longer_names_ending_in_crate_are_not_paths() {
        assert!(references("my_crate::scene::x", 1).is_empty());
        assert!(references("pub(crate) fn f() {}", 1).is_empty());
    }

    #[test]
    fn super_chains_that_reach_the_root_count() {
        // in render/lines.rs (depth 2) `super::` is render, `super::super::` the root
        assert!(references("use super::renderer::X;", 2).is_empty());
        assert_eq!(
            references("use super::super::scene::X;", 2),
            modules(&["scene"])
        );
    }

    #[test]
    fn inline_modules_add_a_level() {
        // in render/mod.rs, inside `mod tests`, `super::` is render: not the root
        let code = "mod tests {\n    use super::ui::X;\n}";
        assert!(references(code, 1).is_empty());
        // two steps from inside `mod tests` of render/mod.rs reach the root
        let code = "mod tests {\n    use super::super::scene::X;\n}";
        assert_eq!(references(code, 1), modules(&["scene"]));
        // outside the block the depth is back to the file's
        let code = "mod tests { }\nuse super::scene::X;";
        assert_eq!(references(code, 1), modules(&["scene"]));
    }

    #[test]
    fn globs_and_aliases_of_the_root_are_reported() {
        assert_eq!(references("use crate::*;", 2), [Reference::Everything]);
        assert_eq!(
            references("use super::super::*;", 2),
            [Reference::Everything]
        );
        assert_eq!(references("use crate::{render, *};", 2).len(), 2);
        assert_eq!(references("use crate as root;", 2), [Reference::RootAlias]);
        // a glob of the own module is fine
        assert!(references("mod tests {\n    use super::*;\n}", 1).is_empty());
        assert!(references("use super::*;", 2).is_empty());

        assert_eq!(violations("render", 2, "use super::super::*;").len(), 1);
        assert_eq!(violations("render", 2, "use crate as root;").len(), 1);
    }

    #[test]
    fn using_a_lower_layer_or_itself_is_allowed() {
        assert!(violations("scene", 1, "use crate::render::MeshInstance;").is_empty());
        assert!(violations("app", 1, "use crate::{debug::X, render::Y, scene::Z};").is_empty());
        assert!(violations("render", 2, "use crate::render::text::GLYPH_SIZE;").is_empty());
    }

    #[test]
    fn using_a_higher_layer_is_reported() {
        let found = violations("render", 2, "use crate::scene::Scene;");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("uses `scene`"), "{found:?}");
        assert_eq!(
            violations("debug", 1, "fn f(_: crate::app::session::Session) {}").len(),
            1
        );
    }

    #[test]
    fn modules_of_the_same_layer_are_independent() {
        assert_eq!(violations("scene", 1, "use crate::ui::Window;").len(), 1);
        assert_eq!(
            violations("render", 1, "use crate::net::Connection;").len(),
            1
        );
    }

    #[test]
    fn comments_and_strings_are_not_code() {
        let source = "//! The renderer knows nothing of `crate::scene::Scene`.\n\
                      let x = 1; // crate::app::run\n\
                      /* crate::app /* nested crate::scene */ still a comment wgpu:: */\n\
                      let message = \"crate::app::run and wgpu::Device\";\n\
                      let raw = r#\"crate::scene \"quoted\" wgpu\"#;\n\
                      let quote = '\"'; let lifetime: &'static str = \"\";\n\
                      fn f() {}";
        assert!(violations("render", 1, source).is_empty());
        assert!(
            violations("scene", 1, source).is_empty(),
            "wgpu in text is not code"
        );
        // and code after all of it is still read
        let source = format!("{source}\nuse crate::app::X;");
        assert_eq!(violations("render", 1, &source).len(), 1);
    }

    #[test]
    fn presentation_and_tools_may_not_name_wgpu_or_winit() {
        let cases = [
            "fn f(device: &wgpu::Device) {}",
            "use wgpu as gpu;",
            "extern crate wgpu;",
            "use {wgpu};",
            "use winit::event::WindowEvent;",
        ];
        for source in cases {
            assert_eq!(violations("scene", 1, source).len(), 1, "{source}");
        }
        assert_eq!(
            violations("debug", 1, "use winit::event::WindowEvent;").len(),
            1
        );
        assert!(violations("render", 1, "fn f(device: &wgpu::Device) {}").is_empty());
        assert!(violations("app", 1, "use winit::event_loop::EventLoop;").is_empty());
        // a longer name that contains wgpu is another crate
        assert!(violations("scene", 1, "use my_wgpu::X; use wgpu_types::Y;").is_empty());
    }

    #[test]
    fn module_depth_follows_the_file_layout() {
        assert_eq!(module_depth(Path::new("render.rs")), 1);
        assert_eq!(module_depth(Path::new("render/mod.rs")), 1);
        assert_eq!(module_depth(Path::new("render/lines.rs")), 2);
        assert_eq!(module_depth(Path::new("render/text/glyphs.rs")), 3);
    }

    #[test]
    fn a_module_in_no_layer_is_reported() {
        let found = check_module(RULE, Path::new("src"), "physics", &[]);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("belongs to no layer"));
        assert!(check_module(RULE, Path::new("src"), "shader_tests", &[]).is_empty());
    }

    #[test]
    fn the_crate_root_declares_only_layered_modules() {
        let source = "mod app;\nmod render;\n#[cfg(test)]\nmod shader_tests;\n\
                      mod physics { pub fn step() {} }\nmod audio_mixer;\nfn main() {}";
        assert_eq!(
            unlayered_root_modules(RULE, source),
            ["physics", "audio_mixer"]
        );
        // modules nested inside a layered inline module are that module's business
        assert!(unlayered_root_modules(RULE, "mod app { mod helpers {} }").is_empty());
    }

    /// Milestone 13: the domain's library root (`lib.rs`) is read as the client's `main.rs` is,
    /// and its modules follow their layers (D11).
    #[test]
    fn the_domains_library_root_and_layers_are_checked() {
        let server = &MODULE_RULES[1];
        assert_eq!((server.krate, server.entry), ("rol-server", "lib"));
        let source =
            "mod id;\nmod name;\nmod player;\nmod space;\nmod inventory;\npub use id::PlayerId;";
        assert_eq!(unlayered_root_modules(server, source), ["inventory"]);
        let check = |module, source| violations_in_source(server, module, 1, source, "file.rs");
        assert!(
            check(
                "space",
                "use crate::player::Player; use crate::id::PlayerId;"
            )
            .is_empty()
        );
        assert!(
            check(
                "player",
                "use crate::id::PlayerId; use crate::name::PlayerName;"
            )
            .is_empty()
        );
        assert_eq!(check("player", "use crate::space::Space;").len(), 1);
        assert_eq!(check("id", "use crate::name::PlayerName;").len(), 1);
        // milestone 14: the value type `area` beside the ids, the rule context `spatial` above
        // them and below the aggregates
        assert!(check("spatial", "use crate::id::PlayerId;").is_empty());
        assert!(
            check(
                "space",
                "use crate::spatial::SpatialIndex; use crate::area::Area;"
            )
            .is_empty()
        );
        assert_eq!(check("spatial", "use crate::player::Player;").len(), 1);
        assert_eq!(check("area", "use crate::spatial::SpatialIndex;").len(), 1);
        assert_eq!(check("id", "use crate::area::Area;").len(), 1);
    }

    #[test]
    fn every_module_is_in_one_layer_only() {
        let mut all: Vec<&str> = RULE
            .layers
            .iter()
            .flat_map(|layer| layer.iter().copied())
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "a module is listed in two layers");
        assert!(
            RULE.outside_layers
                .iter()
                .chain([&RULE.entry])
                .all(|module| !all.contains(module))
        );
    }

    /// The real client follows its rules (the same check `cargo xtask arch` runs).
    #[test]
    fn the_client_follows_its_layers() {
        let violations = check(&crate::workspace_root());
        assert!(violations.is_empty(), "{}", violations.join("\n"));
    }
}
