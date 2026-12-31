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
//! - an approved or done spec has no `[open]` decision and no pending expert view, synthesis or
//!   owner's choice left;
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
pub const OPEN_DECISION: &str = "[open]";
/// The items under a decision that are written in turn and must not be left pending in an
/// approved spec: the expert's view, the synthesis and the owner's choice.
const DECISION_ITEMS: [&str; 3] = ["expert view", "synthesis", "owner's choice"];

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
        let digits = |range: std::ops::Range<usize>| -> Option<u32> {
            let text = date.get(range)?;
            text.chars()
                .all(|c| c.is_ascii_digit())
                .then(|| text.parse().ok())
                .flatten()
        };
        let year = digits(0..4)?;
        let month = digits(5..7)?;
        let day = digits(8..10)?;
        let separators = date.get(4..5) == Some("-") && date.get(7..8) == Some("-");
        let valid =
            separators && year >= 2000 && (1..=12).contains(&month) && (1..=31).contains(&day);
        (valid && rest.contains(')')).then_some(())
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

/// Whether a line starts a list item (`- `, `* `, `+ ` or `1. `), at any depth.
fn is_list_item(line: &str) -> bool {
    let line = line.trim_start();
    if ["- ", "* ", "+ "]
        .iter()
        .any(|marker| line.starts_with(marker))
    {
        return true;
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && line[digits..].starts_with(". ")
}

/// Every list item of a section body, nested ones included, each with its indented
/// continuation lines (not with its children: each item stands on its own).
fn list_items(body: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut in_item = false;
    for line in body.lines() {
        if is_list_item(line) {
            items.push(line.trim().to_string());
            in_item = true;
        } else if in_item && line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
            let last = items.last_mut().expect("in an item");
            last.push(' ');
            last.push_str(line.trim());
        } else {
            in_item = false;
        }
    }
    items
}

/// Whether an item carries a verification tag: `[check]`, `[check: ...]`,
/// `[accept: ...]` or `[owner]` (exactly, so `[checkbox]` is not a tag).
fn has_tag(item: &str) -> bool {
    item.contains("[check]")
        || item.contains("[check:")
        || item.contains("[accept:")
        || item.contains("[owner]")
}

/// The decision items still pending in a decisions section (lowercased text): (decision, item).
/// An item is pending when its value starts with "pending", possibly on the next line; an answer
/// that only mentions the word is not.
fn pending_items(body: &str) -> Vec<(String, String)> {
    let lines: Vec<String> = body
        .lines()
        .map(|line| line.replace('\u{2019}', "'"))
        .collect();
    let mut decision = String::from("a decision");
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let text = line.trim_start().trim_start_matches(['-', '*', ' ']);
        if line.starts_with("- **d") {
            decision = text.split(['.', ' ']).next().unwrap_or("").to_uppercase();
            continue;
        }
        for item in DECISION_ITEMS {
            let Some(rest) = text.strip_prefix(item) else {
                continue;
            };
            // `**Owner's choice** (2026-12-20): ...`: skip the closing marks and a date
            let rest = rest.trim_start_matches(['*', ' ']);
            let rest = match rest.strip_prefix('(') {
                Some(dated) => dated.split_once(')').map_or("", |(_, after)| after),
                None => rest,
            };
            let Some(value) = rest.trim_start_matches(['*', ' ']).strip_prefix(':') else {
                continue;
            };
            let value = match value.trim() {
                "" => lines.get(index + 1).map_or("", |next| next.trim()),
                value => value,
            };
            if value.trim_start_matches(['*', '_']).starts_with("pending") {
                found.push((decision.clone(), item.to_string()));
            }
        }
    }
    found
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
        .is_some_and(|(n, title)| n.trim().parse() == Ok(number) && !title.trim().is_empty());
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
            if !has_tag(item) {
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

    let decisions: Vec<String> = sections
        .iter()
        .filter(|(heading, _)| heading.starts_with("Decisions"))
        .map(|(_, body)| body.to_lowercase())
        .collect();
    let approved = matches!(status, Some(Status::Approved | Status::Done));
    if approved && decisions.iter().any(|body| body.contains(OPEN_DECISION)) {
        problem(format!(
            "an approved spec has no {OPEN_DECISION} decision left: record the owner's answer"
        ));
    }
    if approved {
        for (decision, item) in decisions.iter().flat_map(|body| pending_items(body)) {
            problem(format!(
                "an approved spec has no pending item left, but {decision} has \"{item}: pending\""
            ));
        }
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
    let mut numbers: Vec<(String, String)> = Vec::new();
    for path in files {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name == "README.md" {
            continue;
        }
        let number: String = file_name.chars().take_while(char::is_ascii_digit).collect();
        if let Some((_, other)) = numbers
            .iter()
            .find(|(n, _)| !number.is_empty() && *n == number)
        {
            problems.push(format!(
                "spec {file_name}: milestone {number} already has the spec {other}"
            ));
        }
        numbers.push((number, file_name.clone()));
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
            "Done (2026-12-20)",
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
            "Approved (2026-99-99)",
            "Approved (2026-12-00)",
            "Done (2026-13-01)",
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
    fn accept_tag_names_are_prefixed_and_unique() {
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
    fn pending_items_are_found_exactly() {
        let decisions = "- **d1. crate** (answered)\n  - **expert view**: pending (to be added).\n  \
                         - **owner\u{2019}s choice**:\n    pending.\n- **d2. mips** (answered)\n  \
                         - **synthesis**: keep.\n  - **owner's choice** (2026-12-20): (b); bc stays pending \
                         until milestone 9.";
        assert_eq!(
            pending_items(decisions),
            [
                ("D1".to_string(), "expert view".to_string()),
                ("D1".to_string(), "owner's choice".to_string()),
            ]
        );
    }

    #[test]
    fn an_approved_spec_has_no_pending_owner_choice() {
        let decision = "- **D1** (answered 2026-12-20): `png`.\n  - **Expert view**: keep.\n  - **Owner's choice**: pending.";
        let found = problems(
            "04-textures.md",
            &spec("Approved (2026-12-20)", decision, GOOD_CRITERIA),
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("pending"));
        let answered = decision.replace("pending.", "`png`, as recommended.");
        assert!(
            problems(
                "04-textures.md",
                &spec("Approved (2026-12-20)", &answered, GOOD_CRITERIA)
            )
            .is_empty()
        );
        // a draft waits for the owner, so pending is expected there
        let draft = decision.replace("(answered 2026-12-20)", "[open]");
        assert!(problems("04-textures.md", &spec("Draft", &draft, GOOD_CRITERIA)).is_empty());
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

    #[test]
    fn every_kind_of_list_item_needs_a_tag() {
        for untagged in [
            "* b untagged",
            "+ b untagged",
            "1. b untagged",
            "  - b nested untagged",
        ] {
            let criteria = format!("- a `[owner]`\n{untagged}");
            let found = problems("04-textures.md", &spec("Draft", "", &criteria));
            assert_eq!(found.len(), 1, "{untagged}: {found:?}");
        }
        // a parent does not borrow its child's tag
        let criteria = "- a parent\n  - a child `[owner]`";
        assert_eq!(
            problems("04-textures.md", &spec("Draft", "", criteria)).len(),
            1
        );
    }

    #[test]
    fn tags_are_matched_exactly() {
        for fake in ["[checkbox is ticked]", "[owners]", "[acceptance]"] {
            let criteria = format!("- a {fake}");
            let found = problems("04-textures.md", &spec("Draft", "", &criteria));
            assert_eq!(found.len(), 1, "{fake}: {found:?}");
        }
        for real in [
            "[check]",
            "[check: unit tests]",
            "[accept: acceptance_x]",
            "[owner]",
        ] {
            let criteria = format!("- a `{real}`");
            let found = problems("04-textures.md", &spec("Draft", "", &criteria));
            assert!(found.is_empty(), "{real}: {found:?}");
        }
    }

    #[test]
    fn the_heading_may_pad_the_number() {
        let draft = spec("Draft", "", GOOD_CRITERIA).replace("# Milestone 4:", "# Milestone 04:");
        assert!(problems("04-textures.md", &draft).is_empty());
    }

    #[test]
    fn a_criteria_section_without_items_is_reported() {
        let found = problems("04-textures.md", &spec("Draft", "", "Nothing yet."));
        assert!(found.iter().any(|p| p.contains("no items")), "{found:?}");
    }

    #[test]
    fn a_missing_status_line_is_reported() {
        let draft =
            spec("Draft", "", GOOD_CRITERIA).replace("Status: Draft", "Draft, more or less");
        let found = problems("04-textures.md", &draft);
        assert!(found.iter().any(|p| p.contains("Status:")), "{found:?}");
    }

    #[test]
    fn open_decisions_are_found_in_any_case_and_only_among_the_decisions() {
        let approved = |decisions: &str| spec("Approved (2026-12-20)", decisions, GOOD_CRITERIA);
        let found = problems("04-textures.md", &approved("- **D1** [Open]: which crate"));
        assert_eq!(found.len(), 1, "{found:?}");
        // a done spec cannot have one either
        let done = spec(
            "Done (2026-12-20, PR #9)",
            "- **D1** [OPEN]: x",
            GOOD_CRITERIA,
        )
        .replace("Milestone 4", "Milestone 3");
        let found = problems("03-textures.md", &done);
        assert!(found.iter().any(|p| p.contains("[open]")), "{found:?}");
        // mentioning the marker elsewhere is fine
        let prose = approved("- **D1** (answered 2026-12-20): `image`.")
            .replace("Mipmaps.", "Mipmaps. No `[open]` decision is left.");
        assert!(problems("04-textures.md", &prose).is_empty());
    }

    #[test]
    fn the_repository_check_skips_the_readme_and_finds_repeated_numbers() {
        let root = std::env::temp_dir().join(format!("rol-specs-test-{}", std::process::id()));
        let milestones = root.join("docs").join("milestones");
        std::fs::create_dir_all(&milestones).expect("temporary directory");
        std::fs::write(root.join("docs").join("PLAN.md"), PLAN).expect("plan");
        std::fs::write(milestones.join("README.md"), "not a spec").expect("readme");
        std::fs::write(milestones.join("notes.txt"), "not a spec").expect("notes");
        let draft = spec("Draft", "", GOOD_CRITERIA);
        std::fs::write(milestones.join("04-textures.md"), &draft).expect("spec");
        let first = check(&root);

        std::fs::write(milestones.join("04-textures-materials.md"), &draft).expect("spec");
        let second = check(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(first, Vec::<String>::new());
        assert_eq!(second.len(), 1, "{second:?}");
        assert!(second[0].contains("already has the spec"));
    }

    /// The repository's own specs follow the rules (the same check `cargo xtask check` runs).
    #[test]
    fn the_repository_specs_follow_the_rules() {
        let problems = check(&crate::workspace_root());
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
