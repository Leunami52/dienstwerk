#!/usr/bin/env bash
# The diocese's form templates for development and tests (they are not in git – not ours to distribute).
# Each given file or URL is recognised by its SHA-256 (from the forms' spec.toml), whatever its name, and copied to
# src/dienstwerk/forms/templates/<id>/template.xlsx – where both versions and the tests look for them.
#   scripts/fetch_forms.sh ~/Downloads/Monatsformular.xlsx https://…/Quartalsformular.xlsx …
# (Users of the app add the forms in the app instead: Einstellungen → Formularvorlagen.)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
dir=src/dienstwerk/forms/templates
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
[[ $# -gt 0 ]] || { echo "usage: $0 FILE_OR_URL…" >&2; exit 2; }
for src in "$@"; do
  file="$tmp/form.xlsx"
  case "$src" in
    http://*|https://*) curl --fail --silent --show-error --location "$src" --output "$file" ;;
    *) cp -- "$src" "$file" ;;
  esac
  sum=$(sha256sum "$file" | cut -d' ' -f1)
  spec=$(grep -l "^sha256 = \"$sum\"" "$dir"/*/spec.toml || true)
  if [[ -z "$spec" ]]; then
    echo "not a supported version of a form: $src" >&2
    exit 1
  fi
  id=$(basename "$(dirname "$spec")")
  cp -- "$file" "$dir/$id/template.xlsx"
  echo "$id ← $src"
done
