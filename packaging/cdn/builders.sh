#!/usr/bin/env bash
# Copies the pak builders' files to the download CDN for the browser build: a browser may not read GitHub's releases.
#   packaging/cdn/builders.sh INDEX    INDEX: ok_pak_index's index.json
#   builders/SHA256.builder            a version's file, by its checksum: what the index calls `web`
# Needs jq, curl and what put.sh needs.
set -euo pipefail
HOST=${HOST:-https://download.openkumiteengine.dev}
. "$(dirname "$0")/put.sh"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failed=0

sum() { { sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -d' ' -f1; }

while IFS=$'\t' read -r name sha url; do
  code=$(curl -sSI --retry 3 -o /dev/null -w '%{http_code}' "$HOST/builders/$sha.builder?$(date +%s)") || code=000
  case "$code" in 200) continue ;; 404) ;; *) echo "::warning::$name: the CDN says $code"; failed=1; continue ;; esac
  if curl -fsSL --retry 3 -o "$work/file" "$url" && [ "$(sum "$work/file")" = "$sha" ] && put "builders/$sha.builder" "$work/file" "public, max-age=31536000, immutable"; then
    echo "$name"
  else
    echo "::warning::$name was not copied"; failed=1
  fi
done < <(jq -r '.builders[] | .id as $i | .releases[] | select(.sha256 | test("^[0-9a-f]{64}$")) | ["\($i) \(.version)", .sha256, .url] | @tsv' "$1")
exit "$failed"
