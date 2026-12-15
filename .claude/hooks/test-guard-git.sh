#!/usr/bin/env bash
# Runs guard-git.sh against the cases in guard-git.cases.json, from any branch:
#   .claude/hooks/test-guard-git.sh
# A throwaway local clone provides both situations: "on": "task" runs with a task branch checked out,
# "on": "main" with main checked out. Prints every case and exits non-zero if any decision is wrong.
# `cargo xtask check` runs it (on machines with bash and jq).
set -u
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -r -f -- "$scratch"' EXIT

git clone -q --local --no-hardlinks "$repo" "$scratch/clone" 2>/dev/null || git clone -q "$repo" "$scratch/clone"
# only the branch NAME matters to the guard, so create `main` from whatever is checked out: this works in
# any checkout, including CI runners that only fetched the task branch
git -C "$scratch/clone" switch -q -C main
git -C "$scratch/clone" worktree add -q -b guard-test-task "$scratch/task"

wrong=0
while IFS= read -r case; do
  on=$(jq -r .on <<<"$case"); want=$(jq -r .expect <<<"$case"); command=$(jq -r .command <<<"$case")
  dir=$scratch/task; [ "$on" = main ] && dir=$scratch/clone
  out=$(jq -n --arg c "$command" --arg d "$dir" '{tool_input: {command: $c}, cwd: $d}' | "$here/guard-git.sh")
  got=allow; [ -n "$out" ] && got=deny
  mark=ok; [ "$got" != "$want" ] && { mark=WRONG; wrong=$((wrong + 1)); }
  printf '%-5s %-5s %-4s | %s\n' "$mark" "$got" "$on" "$(head -1 <<<"$command" | cut -c1-70)"
done < <(jq -c '.[]' "$here/guard-git.cases.json")

echo "wrong: $wrong"
[ "$wrong" -eq 0 ]
