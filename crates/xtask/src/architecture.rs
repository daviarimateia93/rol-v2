//! Architecture rules between crates (docs/CONVENTIONS.md, "Arquitetura").
//!
//! Cargo already refuses dependency cycles and undeclared crates. What it cannot know is our
//! intent: that `rol-protocol` must never pull in the renderer, or that the domain in
//! `rol-server` must never know the wire format. Each rule lists crates that must not appear
//! anywhere in a crate's dependency tree (direct or transitive; dev-dependencies excluded).
//!
//! Rules for crates that do not exist yet are skipped, so the rule is already written down
//! and starts guarding the crate the moment it is created.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

pub struct Rule {
    pub krate: &'static str,
    pub forbidden: &'static [&'static str],
    pub reason: &'static str,
}

const RENDER: [&str; 3] = ["wgpu", "winit", "rol-client"];

pub const RULES: &[Rule] = &[
    Rule {
        krate: "rol-protocol",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-sim",
            "rol-server",
            "rol-infrastructure",
        ],
        reason: "protocol is plain wire data shared by client and server, with no rules and no rendering",
    },
    Rule {
        krate: "rol-world",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-protocol",
            "rol-sim",
            "rol-assets",
            "rol-server",
            "rol-infrastructure",
            // it interprets bytes but never opens or decodes files (milestone 5, D4): the
            // server depends on it and must not carry an image decoder
            "png",
        ],
        reason: "world is map data and queries (heights, cells), used by everyone, depending on no project crate",
    },
    Rule {
        krate: "rol-sim",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-protocol",
            "rol-server",
            "rol-infrastructure",
            // the server depends on it and must not carry an image decoder (milestone 6),
            // as for rol-world
            "png",
        ],
        reason: "sim holds the deterministic rules shared by client prediction and the server",
    },
    Rule {
        krate: "rol-cooked",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-assets",
            "rol-server",
            "rol-infrastructure",
            // the formats only (milestone 9, D1 (b)): the client links this crate, so nothing
            // of the cooker's comes with it
            "png",
            "gltf",
            "serde_json",
            // the texture encoder is the cooker's (milestone 10, D3 (a))
            "block_compression",
        ],
        reason: "cooked holds only the cooked data's formats, which the client links: no cooker, decoder or renderer",
    },
    Rule {
        krate: "rol-assets",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-server",
            "rol-infrastructure",
        ],
        reason: "the cooker turns authoring files into game data offline; it never renders",
    },
    Rule {
        krate: "rol-server",
        forbidden: &[
            RENDER[0],
            RENDER[1],
            RENDER[2],
            "rol-protocol",
            "rol-infrastructure",
            // IO belongs to rol-infrastructure: the domain stays pure and deterministic
            "tokio",
            "quinn",
            "rusqlite",
            "sqlx",
        ],
        reason: "the domain is pure: no rendering, no wire format, no network, no database",
    },
    Rule {
        krate: "rol-infrastructure",
        forbidden: &RENDER,
        reason: "the server executable never links the renderer",
    },
    Rule {
        krate: "rol-client",
        // its tests cook through rol-assets as a dev-dependency, which this check (normal
        // and build dependencies only) does not see (milestone 9, D2)
        forbidden: &[
            "rol-server",
            "rol-infrastructure",
            "rol-assets",
            // it reads cooked textures, never PNG, and never encodes them (milestone 10)
            "png",
            "block_compression",
        ],
        reason: "the client predicts with rol-sim but never contains server authority, and reads cooked data without linking the cooker or a decoder",
    },
];

/// Checks every rule against the real dependency graph. Returns one message per violation.
pub fn check(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for rule in RULES {
        match dependency_names(root, rule.krate) {
            Ok(Some(dependencies)) => violations.extend(violations_of(rule, &dependencies)),
            Ok(None) => println!(
                "    {} does not exist yet (rule kept for when it does)",
                rule.krate
            ),
            Err(error) => violations.push(format!(
                "{}: could not read dependencies: {error}",
                rule.krate
            )),
        }
    }
    violations
}

pub fn violations_of(rule: &Rule, dependencies: &BTreeSet<String>) -> Vec<String> {
    rule.forbidden
        .iter()
        .filter(|forbidden| dependencies.contains(**forbidden))
        .map(|forbidden| {
            format!(
                "architecture: {} must not depend on {forbidden} ({}).\n    \
                 see how it got in: cargo tree -p {} -i {forbidden} -e normal,build",
                rule.krate, rule.reason, rule.krate
            )
        })
        .collect()
}

/// All crate names in `krate`'s normal and build dependency tree, or `None` if the crate
/// is not part of the workspace yet.
fn dependency_names(root: &Path, krate: &str) -> Result<Option<BTreeSet<String>>, String> {
    let output = Command::new(crate::cargo_program())
        .args([
            "tree",
            "--package",
            krate,
            "--edges",
            "normal,build",
            "--prefix",
            "none",
        ])
        .current_dir(root)
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        let mut names = parse_tree(&String::from_utf8_lossy(&output.stdout));
        names.remove(krate);
        return Ok(Some(names));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("did not match any packages") {
        Ok(None)
    } else {
        Err(stderr.trim().to_string())
    }
}

/// `cargo tree --prefix none` prints one `name vX.Y.Z [extra]` per line.
pub fn parse_tree(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
rol-client v0.1.0 (/repo/crates/client)
rol-protocol v0.1.0 (/repo/crates/protocol)
serde v1.0.230
wgpu v31.0.1
naga v31.0.1 (*)
";

    #[test]
    fn parse_tree_keeps_only_crate_names() {
        let names = parse_tree(SAMPLE);
        assert!(names.contains("wgpu") && names.contains("rol-protocol") && names.contains("naga"));
        assert!(
            !names
                .iter()
                .any(|name| name.starts_with('v') || name.contains('('))
        );
    }

    #[test]
    fn a_forbidden_dependency_is_reported_with_its_reason() {
        let rule = &RULES[0];
        assert_eq!(rule.krate, "rol-protocol");
        let violations = violations_of(rule, &parse_tree(SAMPLE));
        assert!(
            violations
                .iter()
                .any(|message| message.contains("must not depend on wgpu"))
        );
        assert!(
            violations
                .iter()
                .all(|message| message.contains(rule.reason))
        );
    }

    /// Milestone 10: the client reads cooked textures, so a PNG decoder or the BC7 encoder in
    /// its tree is a violation; the encoder is the cooker's, never in the cooked formats.
    #[test]
    fn the_client_and_the_formats_never_link_png_or_the_encoder() {
        let rule = |krate| {
            RULES
                .iter()
                .find(|rule| rule.krate == krate)
                .expect("a rule")
        };
        let tree = parse_tree("png v0.18.1\nblock_compression v0.11.0\nglam v0.34.3\n");
        let client = violations_of(rule("rol-client"), &tree);
        assert_eq!(client.len(), 2, "{client:?}");
        assert!(
            client
                .iter()
                .any(|message| message.contains("must not depend on png"))
        );
        let cooked = violations_of(rule("rol-cooked"), &tree);
        assert!(
            cooked
                .iter()
                .any(|message| message.contains("must not depend on block_compression"))
        );
        assert!(violations_of(rule("rol-assets"), &tree).is_empty());
    }

    #[test]
    fn allowed_dependencies_pass() {
        let rule = &RULES[0];
        let dependencies = parse_tree("serde v1.0.230\nserde_derive v1.0.230 (proc-macro)\n");
        assert!(violations_of(rule, &dependencies).is_empty());
    }

    #[test]
    fn every_rule_names_a_distinct_crate_and_has_a_reason() {
        let crates: BTreeSet<_> = RULES.iter().map(|rule| rule.krate).collect();
        assert_eq!(crates.len(), RULES.len());
        assert!(
            RULES
                .iter()
                .all(|rule| !rule.reason.is_empty() && !rule.forbidden.is_empty())
        );
    }
}
