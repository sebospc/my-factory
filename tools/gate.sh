#!/usr/bin/env bash
# The repo is public from its first commit (owner, 2026-12-11), so nothing private may reach a commit, ever.
# The name lists are git-ignored and live in the main checkout; a worktree reads them there.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
lists="$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")"
words="$(mktemp)"
trap 'unlink "$words"' EXIT
for list in .project-names .private-words; do
    [ -s "$lists/$list" ] || { echo "gate: $lists/$list is missing or empty, so nothing was checked" >&2; exit 2; }
    grep -v '^[[:space:]]*$' "$lists/$list" >> "$words"
done
failed=0
step() { echo "gate $1: $2"; [ "$2" = green ] || failed=1; }

if git ls-files | grep -E '(^|/)\.env(\.|$)' >/dev/null; then step env "red, a .env file is tracked"; else step env green; fi
if git grep -n -i -F -f "$words" -- . >/dev/null; then step names "red, in files: $(git grep -l -i -F -f "$words" -- . | tr '\n' ' ')"
elif git log --all --format='%B' -p | grep -i -F -f "$words" >/dev/null; then step names "red, in history"
else step names green; fi
# The public identity is itself on the name list, so every author must match the first commit's instead.
identity="$(git log -1 --format='%an <%ae>' "$(git rev-list --max-parents=0 HEAD)")"
if others="$(git log --all --format='%an <%ae>%n%cn <%ce>' | sort -u | grep -v -x -F "$identity")"; then
    step authors "red, $(echo "$others" | tr '\n' ' ')"
else step authors green; fi
if git grep -n -E '/(home|Users|data)/[A-Za-z]' -- . >/dev/null; then
    step paths "red, $(git grep -n -E '/(home|Users|data)/[A-Za-z]' -- . | head -3 | tr '\n' ' ')"
else step paths green; fi
if gitleaks git --no-banner --redact --log-level error . >/dev/null 2>&1; then step secrets green; else step secrets "red, run gitleaks git ."; fi
if cargo fmt --all --check >/dev/null 2>&1; then step fmt green; else step fmt "red, run cargo fmt --all"; fi
if cargo clippy --workspace --all-targets --quiet -- -D warnings 2>/dev/null; then step clippy green; else step clippy red; fi
if tests="$(cargo test --workspace --quiet 2>&1)"; then step tests green; else echo "$tests" | tail -20; step tests red; fi
echo "$tests" | grep -E '^test result' | awk '{passed += $4; failed += $6} END {print "gate tests: " passed " passed, " failed " failed"}'
if [ "$failed" = 0 ]; then echo "gate: green"; else echo "gate: RED"; exit 1; fi
