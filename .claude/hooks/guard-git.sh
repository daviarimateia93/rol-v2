#!/usr/bin/env bash
# Claude Code "PreToolUse" hook for Bash: the branch protection GitHub only offers on paid plans for
# private repositories, enforced on the agent side (docs/CONVENTIONS.md, section 13).
# It is a guardrail against mistakes, not a security boundary: the owner's own terminal is unaffected.
#
# How it reads a command (pure bash, works with the bash 3.2 that ships with macOS, no process per line,
# so long commands stay well within the hook timeout):
# - the command is split into segments at `&&`, `||`, `;`, `|`, `(`, `)` and newlines; only segments whose
#   first word (after `sudo`, `env`, `VAR=value` prefixes) is `git`, `rm` or `cd` matter, so text inside a
#   commit message never triggers it unless a line of it starts with such a command;
# - `cd <dir>` is followed only across `&&` (the next command runs there only if the cd succeeded); after
#   `;`, `||`, `|` or a newline the directory stays unknown and the original one is checked; a `)` restores
#   the directory from before the matching `(`; `cd -`, `cd $VAR` and missing directories are not followed;
# - `git -C <dir>` is followed; git global options (`-c k=v`, `--no-pager`, `--git-dir ...`) are skipped;
# - the branch is looked up only for `push` and `commit`, in the directory the command really runs in.
# Test cases: guard-git.cases.json, run by test-guard-git.sh (also part of `cargo xtask check`).
set -u

input=$(cat)
{
  IFS= read -r start_dir
  command=$(cat)
} < <(printf '%s' "$input" | jq -r '(.cwd // ""), (.tool_input.command // "")')
[ -n "$start_dir" ] || start_dir=$PWD

deny() {
  jq -n --arg reason "$1" \
    '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: $reason}}'
  exit 0
}

# resolve a directory written in the command; prints nothing when it cannot be known
resolve() {
  local path=$1
  case "$path" in
    "" | - | *'$'* | *'`'*) return ;;
    "~") path=$HOME ;;
    "~/"*) path="$HOME/${path#\~/}" ;;
    /*) ;;
    *) path="$dir/$path" ;;
  esac
  [ -d "$path" ] && (cd "$path" 2>/dev/null && pwd -P)
}

# strip one pair of surrounding quotes, without spawning a process; the result goes to $word
unquote() {
  word=$1
  word=${word#\"}; word=${word%\"}; word=${word#\'}; word=${word%\'}
}

branch_of() { git -C "$1" branch --show-current 2>/dev/null; }

# mark separators so each lands on its own line, in a single awk process (bash 3.2's ${var//...} is
# quadratic: 20 s on a 300-line commit message). Order matters: `&&` and `||` before `|`.
mark_separators() {
  awk '{
    gsub(/&&/, "\n@AND@\n"); gsub(/\|\|/, "\n@OR@\n"); gsub(/;/, "\n@SEP@\n"); gsub(/\|/, "\n@SEP@\n")
    gsub(/\(/, "\n@OPEN@\n"); gsub(/\)/, "\n@CLOSE@\n"); print
  }'
}

dir=$start_dir
pending_cd=""
stack=()

while IFS= read -r segment; do
  case "$segment" in
    @AND@) [ -n "$pending_cd" ] && dir=$pending_cd; pending_cd=""; continue ;;
    @OR@ | @SEP@) pending_cd=""; continue ;;
    @OPEN@) stack+=("$dir"); pending_cd=""; continue ;;
    @CLOSE@)
      if [ ${#stack[@]} -gt 0 ]; then
        dir=${stack[${#stack[@]}-1]}
        unset "stack[${#stack[@]}-1]"
      fi
      pending_cd=""; continue ;;
  esac

  set -f
  # shellcheck disable=SC2206 # word splitting is the point; globbing is off
  words=($segment)
  set +f
  [ ${#words[@]} -eq 0 ] && continue
  # a plain line after a `cd` (newline separator): the cd is not followed
  pending_cd=""

  # skip prefixes that do not change which program runs
  i=0
  while [ $i -lt ${#words[@]} ]; do
    case "${words[$i]}" in
      sudo | command | exec | nohup | time) i=$((i + 1)) ;;
      env) i=$((i + 1)); while [ $i -lt ${#words[@]} ] && [[ ${words[$i]} == -* ]]; do i=$((i + 1)); done ;;
      [A-Za-z_]*=*) i=$((i + 1)) ;;
      *) break ;;
    esac
  done
  [ $i -lt ${#words[@]} ] || continue
  unquote "${words[$i]}"; program=$word
  i=$((i + 1))

  case "$program" in
    cd)
      unquote "${words[$i]:-}"; pending_cd=$(resolve "$word")
      ;;

    git | */git)
      run_dir=$dir
      while [ $i -lt ${#words[@]} ] && [[ ${words[$i]} == -* ]]; do
        case "${words[$i]}" in
          -C)
            unquote "${words[$((i + 1))]:-}"; resolved=$(resolve "$word")
            run_dir=${resolved:-$run_dir}
            i=$((i + 2)) ;;
          -c | --git-dir | --work-tree | --namespace | --exec-path | --config-env) i=$((i + 2)) ;;
          *) i=$((i + 1)) ;;
        esac
      done
      subcommand=${words[$i]:-}
      args=("${words[@]:$((i + 1))}")

      case "$subcommand" in
        push)
          for arg in ${args[@]+"${args[@]}"}; do
            unquote "$arg"; arg=$word
            case "$arg" in
              --force | --force-with-lease* | --force-if-includes | --mirror | +*)
                deny "Force push and mirror push are forbidden: never rewrite published history (docs/CONVENTIONS.md, section 13)." ;;
              --*) ;;
              -*f*) deny "Force push is forbidden: never rewrite published history (docs/CONVENTIONS.md, section 13)." ;;
              main | *:main | refs/heads/main | *:refs/heads/main)
                deny "Agents never push to main: push your task branch and open a pull request (docs/CONVENTIONS.md, section 13)." ;;
            esac
          done
          [ "$(branch_of "$run_dir")" = main ] &&
            deny "That git push runs on main: work in your task branch or worktree (cargo xtask worktree <branch>)."
          ;;
        commit)
          [ "$(branch_of "$run_dir")" = main ] &&
            deny "Agents never commit on main: work in your task branch or worktree (cargo xtask worktree <branch>)."
          ;;
        reset)
          for arg in ${args[@]+"${args[@]}"}; do
            unquote "$arg"; [ "$word" = --hard ] && deny "git reset --hard discards work: use git stash or ask the owner."
          done
          ;;
        clean)
          for arg in ${args[@]+"${args[@]}"}; do
            unquote "$arg"; arg=$word
            case "$arg" in
              --force) deny "git clean -f deletes untracked files: delete specific files or ask the owner." ;;
              --*) ;;
              -*f*) deny "git clean -f deletes untracked files: delete specific files or ask the owner." ;;
            esac
          done
          ;;
      esac
      ;;

    rm | */rm)
      recursive=0; force=0
      rest=("${words[@]:$i}")
      for arg in ${rest[@]+"${rest[@]}"}; do
        unquote "$arg"; arg=$word
        case "$arg" in
          --) break ;;
          --recursive) recursive=1 ;;
          --force) force=1 ;;
          --*) ;;
          -*)
            [[ $arg == *[rR]* ]] && recursive=1
            [[ $arg == *f* ]] && force=1 ;;
        esac
      done
      [ $recursive -eq 1 ] && [ $force -eq 1 ] &&
        deny "rm -rf is forbidden for agents: delete specific files, use cargo clean, or ask the owner."
      ;;
  esac
done < <(printf '%s\n' "$command" | mark_separators)

exit 0
