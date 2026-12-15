//! Layer rules between the modules inside a crate (docs/CONVENTIONS.md, section 7).
//!
//! Cargo checks dependencies between crates; inside a crate any module can use any
//! other. These rules give a crate's top-level modules an order: a module may use
//! modules of **lower** layers only, modules of the same layer are independent of
//! each other, and some layers may not name some external crates (for example
//! no wgpu outside the renderer and the application). Every top-level module must
//! belong to a layer, so a new module cannot slip past the rules.
//!
//! The check reads the sources: it looks for `crate::<module>` paths (including
//! grouped `crate::{a, b}` imports) and for `super::` chains that climb to the
//! crate root. Comment lines are skipped. It is a text check, so it stays simple:
//! reach other layers with `crate::` paths.

use std::path::{Path, PathBuf};

pub struct ModuleRule {
    pub krate: &'static str,
    /// The source directory, as path components from the workspace root.
    pub source: &'static [&'static str],
    /// Lowest layer first. Modules that do not exist yet are allowed: the rule
    /// already knows where they go.
    pub layers: &'static [&'static [&'static str]],
    /// Top-level modules outside the layers: the entry point and test-only modules.
    pub outside_layers: &'static [&'static str],
    /// External crates a module may not name: (module, crates).
    pub forbidden_crates: &'static [(&'static str, &'static [&'static str])],
}

const NO_GPU_OR_WINDOW: &[&str] = &["wgpu", "winit"];

pub const MODULE_RULES: &[ModuleRule] = &[ModuleRule {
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
    outside_layers: &["main", "acceptance_tests", "shader_tests"],
    forbidden_crates: &[
        ("debug", NO_GPU_OR_WINDOW),
        ("scene", NO_GPU_OR_WINDOW),
        ("ui", NO_GPU_OR_WINDOW),
    ],
}];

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

fn layer_of(rule: &ModuleRule, module: &str) -> Option<usize> {
    rule.layers.iter().position(|layer| layer.contains(&module))
}

fn check_module(
    rule: &ModuleRule,
    source_dir: &Path,
    module: &str,
    files: &[PathBuf],
) -> Vec<String> {
    if rule.outside_layers.contains(&module) {
        return Vec::new();
    }
    if layer_of(rule, module).is_none() {
        return vec![format!(
            "architecture: {} module `{module}` belongs to no layer; add it to a layer in \
             crates/xtask/src/module_layers.rs and docs/CONVENTIONS.md, section 7",
            rule.krate
        )];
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
    let code = without_comment_lines(source);
    let mut violations = Vec::new();
    for target in referenced_top_level_modules(&code, depth) {
        let Some(target_layer) = layer_of(rule, &target) else {
            continue; // the entry point, a test module, or not a module at all
        };
        let wrong = target_layer > own_layer || (target_layer == own_layer && target != module);
        if wrong {
            violations.push(format!(
                "architecture: {} `{label}` (layer {}, `{module}`) uses `{target}` (layer {}): a \
                 module may only use lower layers, and modules of one layer are independent \
                 (docs/CONVENTIONS.md, section 7)",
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
        for krate in crates.iter().filter(|krate| names_crate(&code, krate)) {
            violations.push(format!(
                "architecture: {} `{label}` uses `{krate}`, which `{module}` may not name \
                 (docs/CONVENTIONS.md, section 7)",
                rule.krate
            ));
        }
    }
    violations
}

fn without_comment_lines(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Whether `path` starts at `index` of `code` as a whole path segment (not the end
/// of a longer name such as `my_crate::`).
fn starts_segment(code: &str, index: usize) -> bool {
    !code[..index]
        .chars()
        .next_back()
        .is_some_and(is_identifier_char)
}

fn leading_identifier(text: &str) -> &str {
    let text = text.trim_start();
    let end = text
        .find(|character: char| !is_identifier_char(character))
        .unwrap_or(text.len());
    &text[..end]
}

/// The top-level modules named after the crate root: `crate::a::...`, the items of
/// `crate::{a::x, b}`, and `super::` chains long enough to climb from a file of
/// this `depth` to the crate root (`super::super::a` in `render/lines.rs`).
pub fn referenced_top_level_modules(code: &str, depth: usize) -> Vec<String> {
    let mut names = Vec::new();
    for (index, _) in code.match_indices("crate::") {
        if !starts_segment(code, index) {
            continue;
        }
        let rest = &code[index + "crate::".len()..];
        if let Some(group) = rest.strip_prefix('{') {
            names.extend(grouped_items(group).into_iter().map(str::to_string));
        } else {
            names.push(leading_identifier(rest).to_string());
        }
    }
    for (index, _) in code.match_indices("super::") {
        if !starts_segment(code, index) {
            continue;
        }
        let mut rest = &code[index..];
        let mut climbs = 0;
        while let Some(next) = rest.strip_prefix("super::") {
            climbs += 1;
            rest = next;
        }
        // a chain that reaches the crate root names a top-level module next
        if climbs >= depth {
            names.push(leading_identifier(rest).to_string());
        }
    }
    names.retain(|name| !name.is_empty() && name != "self");
    names.sort();
    names.dedup();
    names
}

/// The leading identifier of each top-level item of a `{...}` group (the text
/// after the opening brace).
fn grouped_items(group: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut nesting = 0;
    let mut item_start = 0;
    for (index, character) in group.char_indices() {
        match character {
            '{' => nesting += 1,
            '}' if nesting == 0 => {
                items.push(leading_identifier(&group[item_start..index]));
                break;
            }
            '}' => nesting -= 1,
            ',' if nesting == 0 => {
                items.push(leading_identifier(&group[item_start..index]));
                item_start = index + 1;
            }
            _ => {}
        }
    }
    items.retain(|item| !item.is_empty());
    items
}

/// Whether the code names an external crate: `krate::...` or `use krate;`.
fn names_crate(code: &str, krate: &str) -> bool {
    let path = format!("{krate}::");
    code.match_indices(&path)
        .any(|(index, _)| starts_segment(code, index))
        || code.contains(&format!("use {krate};"))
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

    #[test]
    fn plain_and_grouped_crate_paths_are_found() {
        let code = "use crate::render::Viewpoint;\nuse crate::{debug::DebugLines, scene};\n\
                    let x = crate::app::run();";
        assert_eq!(
            referenced_top_level_modules(code, 1),
            ["app", "debug", "render", "scene"]
        );
    }

    #[test]
    fn grouped_imports_over_several_lines_are_found() {
        let code = "use crate::{\n    render::{GpuContext, Renderer},\n    scene::Scene,\n};";
        assert_eq!(referenced_top_level_modules(code, 1), ["render", "scene"]);
    }

    #[test]
    fn longer_names_ending_in_crate_are_not_paths() {
        assert!(referenced_top_level_modules("my_crate::scene::x", 1).is_empty());
    }

    #[test]
    fn super_chains_that_reach_the_root_count() {
        // in render/lines.rs (depth 2) `super::` is render, `super::super::` the root
        assert!(referenced_top_level_modules("use super::renderer::X;", 2).is_empty());
        assert_eq!(
            referenced_top_level_modules("use super::super::scene::X;", 2),
            ["scene"]
        );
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
    fn comment_lines_are_ignored() {
        let source = "//! The renderer knows nothing of `crate::scene::Scene`.\n\
                      // crate::app::run\nfn f() {}";
        assert!(violations("render", 1, source).is_empty());
    }

    #[test]
    fn presentation_and_tools_may_not_name_wgpu_or_winit() {
        let found = violations("scene", 1, "fn f(device: &wgpu::Device) {}");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`wgpu`"));
        assert_eq!(
            violations("debug", 1, "use winit::event::WindowEvent;").len(),
            1
        );
        assert!(violations("render", 1, "fn f(device: &wgpu::Device) {}").is_empty());
        assert!(violations("app", 1, "use winit::event_loop::EventLoop;").is_empty());
        // a longer name that ends in wgpu is another crate
        assert!(violations("scene", 1, "use my_wgpu::X;").is_empty());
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
        assert!(check_module(RULE, Path::new("src"), "main", &[]).is_empty());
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
