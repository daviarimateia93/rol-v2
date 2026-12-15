#!/usr/bin/env bash
# Runs guard-git.sh against the cases in guard-git.cases.json. Run it after changing the guard:
#   .claude/hooks/test-guard-git.sh
# "on": "task" runs in this repository (expected to be on a task branch); "on": "main" runs in a temporary
# worktree checked out on main. Prints every case and exits non-zero if any decision is wrong.
set -u
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
main_dir=$(mktemp -d)/main
if [ "$(git -C "$repo" branch --show-current)" = "main" ] || ! git -C "$repo" worktree add -q "$main_dir" main; then
  echo "run this from a task branch: the 'main' cases need main checked out in a temporary worktree" >&2
  exit 1
fi
trap 'git -C "$repo" worktree remove --force "$main_dir" >/dev/null 2>&1' EXIT

wrong=0
while IFS= read -r case; do
  on=$(jq -r .on <<<"$case"); want=$(jq -r .expect <<<"$case"); command=$(jq -r .command <<<"$case")
  dir=$repo; [ "$on" = main ] && dir=$main_dir
  out=$(jq -n --arg c "$command" --arg d "$dir" '{tool_input: {command: $c}, cwd: $d}' | "$here/guard-git.sh")
  got=allow; [ -n "$out" ] && got=deny
  mark=ok; [ "$got" != "$want" ] && { mark=WRONG; wrong=$((wrong + 1)); }
  printf '%-5s %-5s %-4s | %s\n' "$mark" "$got" "$on" "$(head -1 <<<"$command" | cut -c1-70)"
done < <(jq -c '.[]' "$here/guard-git.cases.json")

echo "wrong: $wrong"
[ "$wrong" -eq 0 ]
