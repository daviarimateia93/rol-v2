#!/usr/bin/env bash
# Claude Code "PreToolUse" hook for Bash: the branch protection GitHub only offers on paid plans for
# private repositories, enforced on the agent side (docs/CONVENTIONS.md, "Git and pull requests").
# It is a guardrail against mistakes, not a security boundary: the owner's own terminal is unaffected.
#
# The command is split into segments (at newlines, `&&`, `||`, `;` and `|`) and only segments that START
# with `git ...` or `rm` are inspected, so text inside a commit message or an echo never triggers it.
# `cd <dir>` segments and `git -C <dir>` are followed, so the branch checked is the one of the directory
# the git command really runs in (for example an agent's worktree in .claude/worktrees/).
# Test cases: guard-git.cases.json, run by test-guard-git.sh (also part of `cargo xtask check`).
set -u

input=$(cat)
command=$(printf '%s' "$input" | jq -r '.tool_input.command // ""')
dir=$(printf '%s' "$input" | jq -r '.cwd // empty')
[ -n "$dir" ] || dir=$PWD

deny() {
  jq -n --arg reason "$1" \
    '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: $reason}}'
  exit 0
}

# resolve a path written in the command against the directory the command is in at that point
resolve() {
  local path=$1
  path=${path#\"}; path=${path%\"}; path=${path#\'}; path=${path%\'}
  case "$path" in
    "~"*) path="$HOME${path#\~}" ;;
    /*) ;;
    *) path="$dir/$path" ;;
  esac
  (cd "$path" 2>/dev/null && pwd)
}

git_cmd='^(sudo[[:space:]]+)?git([[:space:]]+-C[[:space:]]+[^[:space:]]+)?[[:space:]]+'

while IFS= read -r segment; do
  # trim leading whitespace and a leading "(" or "{"
  segment=$(printf '%s' "$segment" | sed -E 's/^[[:space:](){]+//')
  matches() { printf '%s' "$segment" | grep -Eq -- "$1"; }

  # follow `cd <dir>` for the segments after it
  if matches '^cd[[:space:]]+[^[:space:]]+[[:space:]]*$'; then
    target=$(resolve "$(printf '%s' "$segment" | sed -E 's/^cd[[:space:]]+([^[:space:]]+).*/\1/')")
    [ -n "$target" ] && dir=$target
    continue
  fi

  # the directory this git command runs in: `git -C <dir>` or the current one
  run_dir=$dir
  if matches '^(sudo[[:space:]]+)?git[[:space:]]+-C[[:space:]]+'; then
    run_dir=$(resolve "$(printf '%s' "$segment" | sed -E 's/^(sudo[[:space:]]+)?git[[:space:]]+-C[[:space:]]+([^[:space:]]+).*/\2/')")
    [ -n "$run_dir" ] || run_dir=$dir
  fi
  branch=$(git -C "$run_dir" branch --show-current 2>/dev/null)

  if matches "${git_cmd}push([[:space:]]|$)"; then
    matches '([[:space:]]--force|[[:space:]]--force-with-lease|[[:space:]]-f([[:space:]]|$)|[[:space:]]\+[^[:space:]])' &&
      deny "Force push is forbidden: never rewrite published history (docs/CONVENTIONS.md, section 13)."
    matches '([[:space:]:]|refs/heads/)main([[:space:]]|$)' &&
      deny "Agents never push to main: push your task branch and open a pull request (docs/CONVENTIONS.md, section 13)."
    [ "$branch" = "main" ] &&
      deny "That git command runs on main: work in your task branch or worktree (cargo xtask worktree <branch>)."
  fi

  if matches "${git_cmd}commit([[:space:]]|$)" && [ "$branch" = "main" ]; then
    deny "Agents never commit on main: work in your task branch or worktree (cargo xtask worktree <branch>)."
  fi

  matches "${git_cmd}reset[[:space:]].*--hard" &&
    deny "git reset --hard discards work: use git stash or ask the owner."

  matches '^(sudo[[:space:]]+)?rm[[:space:]]+(-[a-zA-Z]*r[a-zA-Z]*f|-[a-zA-Z]*f[a-zA-Z]*r|-r[[:space:]]+-f|-f[[:space:]]+-r)' &&
    deny "rm -rf is forbidden for agents: delete specific files, use cargo clean, or ask the owner."
done < <(printf '%s\n' "$command" | sed -E 's/(&&|\|\||;|\|)/\n/g')

exit 0
