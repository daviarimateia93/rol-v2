#!/usr/bin/env bash
# Claude Code "Stop" and "SubagentStop" hook: when an agent says it is done, run `cargo xtask check` if
# Rust/Cargo files, the agent tooling in .claude/, the milestone specs or the plan (the spec rules read both)
# changed since the last passing run. On failure the agent
# is told to keep working (decision "block") with the tail of the output; see docs/CONVENTIONS.md,
# "Automated checks".
set -u

input=$(cat)
event=$(printf '%s' "$input" | jq -r '.hook_event_name // "Stop"')
cwd=$(printf '%s' "$input" | jq -r '.cwd // empty')
project=$(cd "${CLAUDE_PROJECT_DIR:-$(dirname "$0")/../..}" 2>/dev/null && pwd -P) || exit 0

# Check the working copy the agent was in, if it belongs to this repository (same git common dir);
# otherwise the project's main copy.
common_dir() { (cd "$1" 2>/dev/null && cd "$(git rev-parse --git-common-dir 2>/dev/null)" 2>/dev/null && pwd -P); }
root=$project
if [ -n "$cwd" ]; then
  candidate=$(git -C "$cwd" rev-parse --show-toplevel 2>/dev/null)
  if [ -n "$candidate" ] && [ "$(common_dir "$candidate")" = "$(common_dir "$project")" ]; then
    root=$(cd "$candidate" && pwd -P)
  fi
fi

# A subagent is checked only when it ends inside its own worktree (.claude/worktrees/<branch>): read-only
# subagents (the reviewer, explorers) and subagents whose shell went back to the project root are not
# blocked for work that is not theirs. Agents working in a worktree run the check themselves before
# finishing (finish-milestone skill).
if [ "$event" = SubagentStop ]; then
  case "$root" in
    "$project"/.claude/worktrees/*) ;;
    *) exit 0 ;;
  esac
fi
cd "$root" || exit 0

# rustup from Homebrew is keg-only: cargo is only on PATH through ~/.zprofile. And a `cargo` found on PATH is not
# necessarily rustup's: the Homebrew `rust` formula (or a security shim in front of it) has its own rustc and
# ignores rust-toolchain.toml, so `cargo xtask` fails with "rustc 1.xx is not supported". So when rustup is
# installed its directory goes first, whatever else is on PATH.
for dir in "$HOME/.cargo/bin" /opt/homebrew/opt/rustup/bin; do
  [ -x "$dir/cargo" ] && PATH="$dir:$PATH"
done
command -v cargo >/dev/null 2>&1 || exit 0

watched=(crates Cargo.toml Cargo.lock .cargo rust-toolchain.toml .claude docs/milestones docs/PLAN.md)
changes=$(
  git diff HEAD -- "${watched[@]}" 2>/dev/null
  git ls-files --others --exclude-standard -- "${watched[@]}" 2>/dev/null | while IFS= read -r file; do
    printf '%s\n' "$file"
    cat -- "$file" 2>/dev/null
  done
)
[ -z "$changes" ] && exit 0

# skip when exactly these changes already passed (the stamp lives in .git, never versioned);
# shasum is missing on minimal Linux installs, so fall back to sha1sum or cksum, and never skip
# with an empty fingerprint
hash_changes() {
  if command -v shasum >/dev/null 2>&1; then shasum
  elif command -v sha1sum >/dev/null 2>&1; then sha1sum
  else cksum
  fi
}
fingerprint=$(printf '%s' "$changes" | hash_changes | cut -d' ' -f1)
stamp="$(git rev-parse --git-dir)/xtask-check-passed"
[ -n "$fingerprint" ] && [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$fingerprint" ] && exit 0

# The same check, never a weaker one: when the online run fails because crates.io cannot be reached (a network
# without it, docs/CONVENTIONS.md, section 3a), it runs again through the offline toolkit, if there is one.
network_failure='Could not resolve host|Couldn.t resolve host|failed to download|download of config.json failed|Network is unreachable|failed to get `'
if output=$(cargo xtask check 2>&1); then
  printf '%s' "$fingerprint" > "$stamp"
  exit 0
elif printf '%s' "$output" | grep -qE "$network_failure" && tools/offline-rust.sh --available 2>/dev/null; then
  if output=$(tools/offline-rust.sh cargo xtask check 2>&1); then
    printf '%s' "$fingerprint" > "$stamp"
    exit 0
  fi
fi

summary=$(printf '%s\n' "$output" | tail -n 60)
if [ "$(printf '%s' "$input" | jq -r '.stop_hook_active // false')" = "true" ]; then
  # already blocked once in this stop sequence: tell the human instead of looping forever
  jq -n --arg out "$summary" \
    '{systemMessage: ("cargo xtask check is still failing:\n" + $out)}'
else
  jq -n --arg out "$summary" \
    '{decision: "block",
      reason: ("cargo xtask check failed. Fix it before finishing (docs/CONVENTIONS.md, definition of done). Last lines:\n" + $out)}'
fi
exit 0
