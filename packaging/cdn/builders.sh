#!/usr/bin/env bash
# Copies the pak builders' files to the download CDN for the browser build: a browser may not read GitHub's releases.
#   packaging/cdn/builders.sh get INDEX DIR    into DIR: the files the CDN does not have. INDEX: ok_pak_index's index.json
#   packaging/cdn/builders.sh put DIR          those on the CDN as builders/SHA256.builder, what the index calls `web`
# The index comes from elsewhere, so only `put` is run with the CDN's keys, and it reads nothing of the index.
# `get` needs jq and curl, `put` what put.sh needs.
set -euo pipefail
HOST=${HOST:-https://download.openkumiteengine.dev}

sum() { { sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -d' ' -f1; }

get() { # INDEX DIR
  local failed=0 name sha url code
  mkdir -p "$2"
  # (what is not written as it should be is no builder)
  while IFS=$'\t' read -r name sha url; do
    code=$(curl -sSI --retry 3 -o /dev/null -w '%{http_code}' --url "$HOST/builders/$sha.builder?$(date +%s)" </dev/null) || code=000
    case "$code" in 200) continue ;; 404) ;; *) echo "::warning::$name: the CDN says $code"; failed=1; continue ;; esac
    if curl -fsSL --retry 3 --proto '=https' --max-filesize 104857600 -o "$2/part" --url "$url" </dev/null && [ "$(sum "$2/part")" = "$sha" ]; then
      mv "$2/part" "$2/$sha.builder"
      echo "$name"
    else
      echo "::warning::$name could not be read"; failed=1
    fi
  done < <(jq -r '.builders[] | .id as $i | .releases[]
    | select(($i | test("^[a-z0-9_]{1,32}\\z")) and (.version | test("^[0-9.]{1,32}\\z")) and (.sha256 | test("^[0-9a-f]{64}\\z"))
      and (.url | test("^https://github\\.com/[A-Za-z0-9-]+/[A-Za-z0-9_-]+/releases/download/v[0-9.]+/[a-z0-9_]+\\.builder\\z")))
    | ["\($i) \(.version)", .sha256, .url] | @tsv' "$1")
  rm -f "$2/part"
  return "$failed"
}

upload() { # DIR
  . "$(dirname "$0")/put.sh"
  local file
  for file in "$1"/*.builder; do
    [ -e "$file" ] || continue
    [ "$(sum "$file").builder" = "$(basename "$file")" ] || { echo "$file is damaged" >&2; return 1; }
    put "builders/$(basename "$file")" "$file" "public, max-age=31536000, immutable"
    echo "$(basename "$file") is on the CDN"
  done
}

case "${1:-}" in get) get "$2" "$3" ;; put) upload "$2" ;; *) sed -n '2,7p' "$0"; exit 2 ;; esac
