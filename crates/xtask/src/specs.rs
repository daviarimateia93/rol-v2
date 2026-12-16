//! Rules for the milestone specs in `docs/milestones/` (docs/milestones/README.md and
//! docs/CONVENTIONS.md, section 13a).
//!
//! A spec is what lets an agent work alone, and the agents also write the drafts,
//! so its shape is checked by a machine rather than remembered:
//!
//! - the file is `NN-slug.md` and starts with `# Milestone N: title`, N matching NN;
//! - a `Status:` line: `Draft`, `Approved (YYYY-MM-DD...)` or `Done (YYYY-MM-DD...)`;
//! - every section of the template is there;
//! - every acceptance criterion is tagged `[check...]`, `[accept: acceptance_...]` or
//!   `[owner]`, and acceptance test names are not repeated;
//! - an approved or done spec has no `[open]` decision left;
//! - the milestone is in the roadmap of `docs/PLAN.md`, ticked exactly when the spec is
//!   done;
//! - every acceptance test named by a done spec still exists in the code, so renaming
//!   one cannot silently drop a criterion.

use std::path::Path;

const REQUIRED_SECTIONS: [&str; 7] = [
    "Goal",
    "Scope",
    "Out of scope",
    "Decisions",
    "Acceptance criteria",
    "Tests",
    "New concepts",
];
const TAGS: [&str; 3] = ["[check", "[accept:", "[owner]"];
pub const OPEN_DECISION: &str = "[open]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Draft,
    Approved,
    Done,
}

/// The roadmap of docs/PLAN.md: (milestone number, ticked).
pub fn roadmap(plan: &str) -> Vec<(u32, bool)> {
    plan.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (ticked, rest) = if let Some(rest) = line.strip_prefix("- [x] ") {
                (true, rest)
            } else {
                (false, line.strip_prefix("- [ ] ")?)
            };
            let rest = rest.trim_start_matches('*');
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let after = &rest[digits.len()..];
            (!digits.is_empty() && after.starts_with('.'))
                .then(|| digits.parse().ok())
                .flatten()
                .map(|number| (number, ticked))
        })
        .collect()
}

fn parse_status(line: &str) -> Option<Status> {
    let value = line.strip_prefix("Status:")?.trim();
    let dated = |rest: &str| {
        let date = rest.strip_prefix('(')?;
        let is_date = date.len() >= 10
            && date.chars().take(10).enumerate().all(|(index, c)| {
                if index == 4 || index == 7 {
                    c == '-'
                } else {
                    c.is_ascii_digit()
                }
            });
        (is_date && rest.contains(')')).then_some(())
    };
    if value == "Draft" {
        Some(Status::Draft)
    } else if let Some(rest) = value.strip_prefix("Approved ") {
        dated(rest).map(|()| Status::Approved)
    } else if let Some(rest) = value.strip_prefix("Done ") {
        dated(rest).map(|()| Status::Done)
    } else {
        None
    }
}

/// The text of each `## ` section: (heading, body).
fn sections(spec: &str) -> Vec<(&str, String)> {
    let mut found: Vec<(&str, String)> = Vec::new();
    for line in spec.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            found.push((heading.trim(), String::new()));
        } else if let Some((_, body)) = found.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    found
}

/// The top-level list items of a section body ("- " at the start of a line, with
/// their indented continuation lines).
fn list_items(body: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut in_item = false;
    for line in body.lines() {
        if let Some(item) = line.strip_prefix("- ") {
            items.push(item.to_string());
            in_item = true;
        } else if in_item && line.starts_with(' ') {
            let last = items.last_mut().expect("in an item");
            last.push(' ');
            last.push_str(line.trim());
        } else {
            in_item = false;
        }
    }
    items
}

/// The acceptance test names in a text: `[accept: name]`.
pub fn accept_names(text: &str) -> Vec<String> {
    text.match_indices("[accept:")
        .filter_map(|(index, _)| {
            let rest = &text[index + "[accept:".len()..];
            rest.find(']').map(|end| rest[..end].trim().to_string())
        })
        .collect()
}

/// The problems of one spec. `file_name` is like `03-groundwork-tools.md`;
/// `roadmap` comes from docs/PLAN.md; `test_exists` says whether a test function
/// with that name is in the code.
pub fn check_spec(
    file_name: &str,
    spec: &str,
    roadmap: &[(u32, bool)],
    test_exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut problem = |text: String| problems.push(format!("spec {file_name}: {text}"));

    let Some((number_text, _slug)) = file_name
        .strip_suffix(".md")
        .and_then(|stem| stem.split_once('-'))
        .filter(|(number, slug)| {
            number.len() == 2
                && number.chars().all(|c| c.is_ascii_digit())
                && !slug.is_empty()
                && slug
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
    else {
        problem("the file name must be NN-slug.md (two digits, lowercase slug)".to_string());
        return problems;
    };
    let number: u32 = number_text.parse().expect("two digits");

    let mut lines = spec.lines().filter(|line| !line.trim().is_empty());
    let heading_ok = lines
        .next()
        .and_then(|line| line.strip_prefix("# Milestone "))
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(n, title)| n.trim() == number.to_string() && !title.trim().is_empty());
    if !heading_ok {
        problem(format!(
            "the first line must be `# Milestone {number}: <title>`"
        ));
    }
    let status = lines.next().and_then(parse_status);
    if status.is_none() {
        problem(
            "the second line must be `Status: Draft`, `Status: Approved (YYYY-MM-DD...)` or \
             `Status: Done (YYYY-MM-DD...)`"
                .to_string(),
        );
    }

    let sections = sections(spec);
    for required in REQUIRED_SECTIONS {
        if !sections
            .iter()
            .any(|(heading, _)| heading.starts_with(required))
        {
            problem(format!("the section `## {required}` is missing"));
        }
    }

    if let Some((_, criteria)) = sections
        .iter()
        .find(|(heading, _)| heading.starts_with("Acceptance criteria"))
    {
        let items = list_items(criteria);
        if items.is_empty() {
            problem("the acceptance criteria have no items".to_string());
        }
        for item in &items {
            if !TAGS.iter().any(|tag| item.contains(tag)) {
                let start: String = item.chars().take(60).collect();
                problem(format!(
                    "the acceptance criterion \"{start}...\" has no [check], [accept: ...] or [owner] tag"
                ));
            }
        }
        let mut names = accept_names(criteria);
        for name in &names {
            if !name.starts_with("acceptance_") {
                problem(format!(
                    "the acceptance test `{name}` must be named acceptance_..."
                ));
            }
        }
        names.sort();
        for pair in names.windows(2).filter(|pair| pair[0] == pair[1]) {
            problem(format!("the acceptance test `{}` is named twice", pair[0]));
        }
        if status == Some(Status::Done) {
            for name in names.iter().filter(|name| !test_exists(name)) {
                problem(format!(
                    "the spec is done but its acceptance test `{name}` is not in the code"
                ));
            }
        }
    }

    if matches!(status, Some(Status::Approved | Status::Done)) && spec.contains(OPEN_DECISION) {
        problem(format!(
            "an approved spec has no {OPEN_DECISION} decision left: record the owner's answer"
        ));
    }

    match roadmap.iter().find(|(n, _)| *n == number) {
        None => problem(format!(
            "milestone {number} is not in the roadmap of docs/PLAN.md"
        )),
        Some(&(_, ticked)) => {
            let done = status == Some(Status::Done);
            if done && !ticked {
                problem(format!(
                    "the spec is done but milestone {number} is not ticked in docs/PLAN.md"
                ));
            }
            if ticked && !done && status.is_some() {
                problem(format!(
                    "milestone {number} is ticked in docs/PLAN.md but its spec is not done"
                ));
            }
        }
    }
    problems
}

/// Checks every spec of the repository. Returns one message per problem.
pub fn check(root: &Path) -> Vec<String> {
    let milestones = root.join("docs").join("milestones");
    let plan = match std::fs::read_to_string(root.join("docs").join("PLAN.md")) {
        Ok(plan) => plan,
        Err(error) => return vec![format!("specs: cannot read docs/PLAN.md: {error}")],
    };
    let roadmap = roadmap(&plan);
    let entries = match std::fs::read_dir(&milestones) {
        Ok(entries) => entries,
        Err(error) => return vec![format!("specs: cannot read docs/milestones: {error}")],
    };
    let sources = rust_sources(&root.join("crates"));
    let test_exists = |name: &str| {
        let function = format!("fn {name}(");
        sources.iter().any(|source| source.contains(&function))
    };

    let mut problems = Vec::new();
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    files.sort();
    for path in files {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name == "README.md" {
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(spec) => problems.extend(check_spec(&file_name, &spec, &roadmap, &test_exists)),
            Err(error) => problems.push(format!("spec {file_name}: cannot read it: {error}")),
        }
    }
    problems
}

/// The contents of every `.rs` file under `dir`.
fn rust_sources(dir: &Path) -> Vec<String> {
    let mut sources = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return sources;
    };
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        if path.is_dir() {
            sources.extend(rust_sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.extend(std::fs::read_to_string(&path).ok());
        }
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "\
- [x] **1. Window and triangle**
- [x] **3. Groundwork tools** (`docs/milestones/03-groundwork-tools.md`)
- [ ] 4. **Textures and materials**: image loading
- [ ] 12. **Networking**
- [ ] not a milestone
";

    fn spec(status: &str, decisions: &str, criteria: &str) -> String {
        format!(
            "# Milestone 4: textures\n\nStatus: {status}\n\n## Goal\nSee textures.\n\n## Scope\n1. Load.\n\n\
             ## Out of scope\n- Terrain.\n\n## Decisions needed before starting\n{decisions}\n\n\
             ## Acceptance criteria\n\nEach criterion is tagged.\n\n{criteria}\n\n## Tests\n- unit\n\n\
             ## New concepts\nMipmaps.\n"
        )
    }

    const GOOD_CRITERIA: &str = "\
- A textured cube is drawn. `[accept: acceptance_texture_is_drawn]`
- Mipmaps are generated for every level, from the full size down to 1 x 1.
  `[check: mipmap tests]`
- The texture looks right from far away. `[owner]`";

    fn problems(file_name: &str, text: &str) -> Vec<String> {
        check_spec(file_name, text, &roadmap(PLAN), &|_| true)
    }

    #[test]
    fn the_roadmap_lists_milestones_and_their_ticks() {
        assert_eq!(
            roadmap(PLAN),
            [(1, true), (3, true), (4, false), (12, false)]
        );
    }

    #[test]
    fn a_complete_draft_passes() {
        let draft = spec(
            "Draft",
            "- **D1. Image crate** [open]: `image` or `png`.",
            GOOD_CRITERIA,
        );
        assert_eq!(problems("04-textures.md", &draft), Vec::<String>::new());
    }

    #[test]
    fn statuses_need_a_date_except_draft() {
        for good in [
            "Approved (2026-12-20)",
            "Done (2026-12-20, PR #7)",
            "Approved (2026-12-20; amended)",
        ] {
            assert!(parse_status(&format!("Status: {good}")).is_some(), "{good}");
        }
        for bad in [
            "Approved",
            "Done (yesterday)",
            "Approved 2026-12-20",
            "draft",
            "Doing",
        ] {
            assert!(parse_status(&format!("Status: {bad}")).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_file_name_and_heading_must_agree() {
        let draft = spec("Draft", "", GOOD_CRITERIA);
        assert!(problems("4-textures.md", &draft)[0].contains("NN-slug.md"));
        assert!(problems("04-Textures.md", &draft)[0].contains("NN-slug.md"));
        let found = problems("05-textures.md", &draft);
        assert!(
            found.iter().any(|p| p.contains("# Milestone 5")),
            "{found:?}"
        );
    }

    #[test]
    fn a_missing_section_is_reported() {
        let draft = spec("Draft", "", GOOD_CRITERIA).replace("## Out of scope", "## Not in scope");
        let found = problems("04-textures.md", &draft);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`## Out of scope` is missing"));
    }

    #[test]
    fn every_criterion_needs_a_tag() {
        let criteria = format!("{GOOD_CRITERIA}\n- The cube spins smoothly.");
        let found = problems("04-textures.md", &spec("Draft", "", &criteria));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("The cube spins smoothly"));
    }

    #[test]
    fn acceptance_test_names_are_checked() {
        let criteria = "\
- A. `[accept: acceptance_same]`
- B. `[accept: acceptance_same]`
- C. `[accept: texture_drawn]`";
        let found = problems("04-textures.md", &spec("Draft", "", criteria));
        assert!(found.iter().any(|p| p.contains("named twice")), "{found:?}");
        assert!(
            found
                .iter()
                .any(|p| p.contains("must be named acceptance_")),
            "{found:?}"
        );
    }

    #[test]
    fn an_approved_spec_has_no_open_decision() {
        let approved = spec(
            "Approved (2026-12-20)",
            "- **D1. Image crate** [open]: `image` or `png`.",
            GOOD_CRITERIA,
        );
        let found = problems("04-textures.md", &approved);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("[open]"));
        let answered = approved.replace("[open]", "(answered 2026-12-20)");
        assert!(problems("04-textures.md", &answered).is_empty());
    }

    #[test]
    fn the_roadmap_must_match_the_status() {
        // done but not ticked
        let done = spec("Done (2026-12-20, PR #9)", "", GOOD_CRITERIA);
        let found = problems("04-textures.md", &done);
        assert!(found.iter().any(|p| p.contains("not ticked")), "{found:?}");
        // ticked but not done
        let draft = spec("Draft", "", GOOD_CRITERIA).replace("Milestone 4", "Milestone 3");
        let found = problems("03-textures.md", &draft);
        assert!(
            found.iter().any(|p| p.contains("its spec is not done")),
            "{found:?}"
        );
        // not in the roadmap
        let draft = spec("Draft", "", GOOD_CRITERIA).replace("Milestone 4", "Milestone 40");
        let found = problems("40-textures.md", &draft);
        assert!(
            found.iter().any(|p| p.contains("not in the roadmap")),
            "{found:?}"
        );
    }

    #[test]
    fn a_done_spec_keeps_its_acceptance_tests_in_the_code() {
        let done = spec("Done (2026-12-20, PR #9)", "", GOOD_CRITERIA)
            .replace("Milestone 4", "Milestone 3");
        let found = check_spec("03-textures.md", &done, &roadmap(PLAN), &|_| false);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("acceptance_texture_is_drawn"));
        assert!(check_spec("03-textures.md", &done, &roadmap(PLAN), &|_| true).is_empty());
    }

    /// The repository's own specs follow the rules (the same check `cargo xtask check` runs).
    #[test]
    fn the_repository_specs_follow_the_rules() {
        let problems = check(&crate::workspace_root());
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
