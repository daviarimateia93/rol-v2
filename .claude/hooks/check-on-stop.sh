#!/usr/bin/env bash
# Claude Code "Stop" and "SubagentStop" hook: when an agent says it is done, run `cargo xtask check` if
# Rust/Cargo files (or the agent tooling in .claude/) changed since the last passing run. On failure the agent
# is told to keep working (decision "block") with the tail of the output; see docs/CONVENTIONS.md,
# "Automated checks".
set -u

input=$(cat)
# check the working copy the agent was in (a subagent may work in its own git worktree), falling back to
# the project root
cwd=$(printf '%s' "$input" | jq -r '.cwd // empty')
root=$( { [ -n "$cwd" ] && git -C "$cwd" rev-parse --show-toplevel 2>/dev/null; } || echo "${CLAUDE_PROJECT_DIR:-$(dirname "$0")/../..}")
cd "$root" || exit 0

# rustup from Homebrew is keg-only: cargo is only on PATH through ~/.zprofile
command -v cargo >/dev/null 2>&1 || PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || exit 0

watched=(crates Cargo.toml Cargo.lock .cargo rust-toolchain.toml .claude)
changes=$(
  git diff HEAD -- "${watched[@]}" 2>/dev/null
  git ls-files --others --exclude-standard -- "${watched[@]}" 2>/dev/null | while IFS= read -r file; do
    printf '%s\n' "$file"
    cat -- "$file" 2>/dev/null
  done
)
[ -z "$changes" ] && exit 0

# skip when exactly these changes already passed (the stamp lives in .git, never versioned)
fingerprint=$(printf '%s' "$changes" | shasum | cut -d' ' -f1)
stamp="$(git rev-parse --git-dir)/xtask-check-passed"
[ -f "$stamp" ] && [ "$(cat "$stamp")" = "$fingerprint" ] && exit 0

if output=$(cargo xtask check 2>&1); then
  printf '%s' "$fingerprint" > "$stamp"
  exit 0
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
