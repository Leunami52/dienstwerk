#!/usr/bin/env bash
# All checks for both code bases. Used as git pre-commit hook (quick) and before every merge (full).
#   scripts/check.sh          full: Rust fmt + clippy + tests + cargo deny, Python tests, desktop app (type check,
#                             unit tests, build, end-to-end tests of the real window), cross-version tests
#   scripts/check.sh --quick  fast: Rust fmt + clippy only (pre-commit hook)
# Install the hook once:  ln -sf ../../scripts/check.sh .git/hooks/pre-commit
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
quick=false
[[ "${1:-}" == "--quick" || "$(basename "$0")" == "pre-commit" ]] && quick=true

step() { printf '\n== %s\n' "$*"; }
step "cargo fmt";    cargo fmt --all --check
step "cargo clippy"; cargo clippy --quiet --workspace --all-targets -- -D warnings
$quick && { echo; echo "quick checks ok"; exit 0; }
step "app checks";   (cd app && npm run --silent check && npm test --silent && npm run --silent build >/dev/null)
step "cargo test";   cargo test --quiet --workspace
git diff --quiet -- app/src/lib/generated || { echo "app/src/lib/generated is out of date – commit the regenerated types"; }
! grep -l bigint app/src/lib/generated/*.ts || { echo "64-bit integers must be #[ts(type = \"number\")] (JSON numbers, not bigint)"; exit 1; }
step "cargo deny";   cargo deny --log-level error check
step "pytest";       uv run pytest -q
step "interop";      DIENSTWERK_INTEROP=1 cargo test --quiet -p dienstwerk-core --test interop_python --test interop_forms --test interop_checkouts
                     DIENSTWERK_INTEROP=1 cargo test --quiet -p dienstwerk-pdf --test interop_pdf
step "conformance";  DIENSTWERK_INTEROP=1 cargo test --quiet -p dienstwerk-cli --test conformance
if command -v tauri-driver >/dev/null; then
  step "app e2e";    DIENSTWERK_E2E=1 cargo test --quiet -p dienstwerk-app --features custom-protocol --test e2e
else
  echo "(skipping app e2e: cargo install tauri-driver --version 2.1.0 --locked)"
fi
echo; echo "all checks ok"
