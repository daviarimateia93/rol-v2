#!/usr/bin/env bash
# Claude Code "PreToolUse" hook for Bash: the branch protection GitHub only offers on paid plans for
# private repositories, enforced on the agent side (docs/CONVENTIONS.md, "Git and pull requests").
# It is a guardrail against mistakes, not a security boundary: the owner's own terminal is unaffected.
#
# The command is split into segments (at newlines, `&&`, `||`, `;` and `|`) and only segments that START
# with `git ...` or `rm` are inspected, so text inside a commit message or an echo never triggers it.
set -u

input=$(cat)
command=$(printf '%s' "$input" | jq -r '.tool_input.command // ""')
cwd=$(printf '%s' "$input" | jq -r '.cwd // empty')
[ -n "$cwd" ] && cd "$cwd" 2>/dev/null
branch=$(git branch --show-current 2>/dev/null)

deny() {
  jq -n --arg reason "$1" \
    '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: $reason}}'
  exit 0
}

git_cmd='^(sudo[[:space:]]+)?git([[:space:]]+-C[[:space:]]+[^[:space:]]+)?[[:space:]]+'

while IFS= read -r segment; do
  # trim leading whitespace and a leading "(" or "{"
  segment=$(printf '%s' "$segment" | sed -E 's/^[[:space:](){]+//')
  matches() { printf '%s' "$segment" | grep -Eq -- "$1"; }

  if matches "${git_cmd}push([[:space:]]|$)"; then
    matches '([[:space:]]--force|[[:space:]]--force-with-lease|[[:space:]]-f([[:space:]]|$)|[[:space:]]\+[^[:space:]])' &&
      deny "Force push is forbidden: never rewrite published history (docs/CONVENTIONS.md, section 13)."
    matches '([[:space:]:]|refs/heads/)main([[:space:]]|$)' &&
      deny "Agents never push to main: push your task branch and open a pull request (docs/CONVENTIONS.md, section 13)."
    [ "$branch" = "main" ] &&
      deny "You are on main: create a task branch (git switch -c <branch>) and push that instead."
  fi

  if matches "${git_cmd}commit([[:space:]]|$)" && [ "$branch" = "main" ]; then
    deny "Agents never commit on main: create a task branch first (git switch -c <branch>)."
  fi

  matches "${git_cmd}reset[[:space:]].*--hard" &&
    deny "git reset --hard discards work: use git stash or ask the owner."

  matches '^(sudo[[:space:]]+)?rm[[:space:]]+(-[a-zA-Z]*r[a-zA-Z]*f|-[a-zA-Z]*f[a-zA-Z]*r|-r[[:space:]]+-f|-f[[:space:]]+-r)' &&
    deny "rm -rf is forbidden for agents: delete specific files, use cargo clean, or ask the owner."
done < <(printf '%s\n' "$command" | sed -E 's/(&&|\|\||;|\|)/\n/g')

exit 0
