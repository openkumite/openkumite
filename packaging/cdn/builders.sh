#!/usr/bin/env bash
# Puts the pak builders' releases on the download CDN, where OpenKumite's package manager finds them (a browser may not
# read GitHub's release files). Nothing of it is in git: the files come from each builder's GitHub releases.
#   packaging/cdn/builders.sh LIST     LIST: ok_pak_common's builders.json, the builders' repositories
#   builders/SHA256.builder            a release's file, by its checksum
#   builders/ID.json                   a builder's releases, the newest first
#   builders/api-N.json                the newest release of every builder for the builders' interface N
# A builder that cannot be read keeps what the CDN has of it. A version published once never changes.
# Needs gh, jq, curl, unzip and what put.sh needs.
set -euo pipefail
HOST=${HOST:-https://download.openkumiteengine.dev}
. "$(dirname "$0")/put.sh"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/all"
failed=0

sum() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1 || shasum -a 256 "$1" | cut -d' ' -f1; }

# What the CDN has at KEY into FILE, or `null`; fails when it cannot say.
had() {
  local code
  code=$(curl -sS --retry 3 -o "$2" -w '%{http_code}' "$HOST/builders/$1?$(date +%s)") || return 1
  case "$code" in 200) jq -e . "$2" >/dev/null ;; 404) echo null > "$2" ;; *) return 1 ;; esac
}

# One repository's builder: its releases into all/ID.json, its new files on the CDN.
builder() {
  local repo=$1 dir version digest url sha size entry name
  dir=$(mktemp -d -p "$work" 2>/dev/null || mktemp -d "$work/XXXXXX")
  name=${repo#*/ok_}; name=${name%_pak_builder}
  had "$name.json" "$dir/had" || { echo "the CDN cannot be read" >&2; return 1; }
  gh api --paginate "repos/$repo/releases" --jq '.[] | select(.draft | not) | .tag_name as $t | .assets[] | select(.name | endswith(".builder")) | [$t, .digest // "-", .url] | @tsv' > "$dir/releases" || return 1
  : > "$dir/entries"
  while IFS=$'\t' read -r version digest url; do
    version=${version#v}
    entry=$(jq -c --arg r "$repo" --arg v "$version" 'select(. != null and .repo == $r) | .releases[] | select(.version == $v)' "$dir/had")
    if [ -n "$entry" ]; then
      [ "sha256:$(jq -r .sha256 <<<"$entry")" = "$digest" ] || { echo "$repo $version is another file than the one published" >&2; return 1; }
    else
      gh api -H 'Accept: application/octet-stream' "$url" > "$dir/file" || return 1
      sha=$(sum "$dir/file"); size=$(wc -c < "$dir/file" | tr -d ' ')
      [ "sha256:$sha" = "$digest" ] || { echo "$repo $version: the download is damaged" >&2; return 1; }
      unzip -p "$dir/file" manifest.json > "$dir/manifest" || return 1
      jq -e --arg v "$version" --arg n "$name" '.version == $v and .id == $n and ($n | test("^[a-z0-9_]{1,32}$"))' "$dir/manifest" >/dev/null || { echo "$repo $version: its file is another builder's or version's" >&2; return 1; }
      entry=$(jq -c --arg s "$sha" --argjson b "$size" '{version, api, sha256: $s, size: $b, games: [.games[].name]}' "$dir/manifest") || return 1
      put "builders/$sha.builder" "$dir/file" "public, max-age=31536000, immutable" || return 1
      echo "$name $version"
    fi
    echo "$entry" >> "$dir/entries"
  done < "$dir/releases"
  # (a repository without a release is no builder yet)
  [ -s "$dir/entries" ] || return 0
  jq -s --arg id "$name" --arg r "$repo" '{id: $id, repo: $r, releases: (sort_by(.version | split("-") | [(.[0] | split(".") | map(tonumber)), length == 1]) | reverse)}' "$dir/entries" > "$work/all/$name.json" || return 1
  cmp -s <(jq -S . "$work/all/$name.json") <(jq -S . "$dir/had") || put "builders/$name.json" "$work/all/$name.json" "public, max-age=300" "application/json"
}

for repo in $(jq -r '.builders[] | select(test("^[A-Za-z0-9-]+/ok_[a-z0-9_]+_pak_builder$"))' "$1"); do
  # (`set -e` does not reach into a function that is asked for its result: every step above says so itself)
  if ! builder "$repo"; then
    echo "::warning::$repo was not read: it stays as it is on the CDN"
    failed=$((failed + 1)); name=${repo#*/ok_}; name=${name%_pak_builder}
    had "$name.json" "$work/kept" || { echo "the CDN cannot be read: nothing is changed" >&2; exit 1; }
    [ "$(cat "$work/kept")" = null ] || cp "$work/kept" "$work/all/$name.json"
  fi
done
ls "$work"/all/*.json >/dev/null 2>&1 || { echo "no builder was found" >&2; exit 1; }

# the newest release of each for every interface there is, no pre-release
for api in $(jq -r '.releases[].api' "$work"/all/*.json | sort -nu); do
  jq -s --argjson a "$api" '{builders: [.[] | . as $b | first(.releases[] | select(.api == $a and (.version | contains("-") | not))) | {id: $b.id} + .]}' "$work"/all/*.json > "$work/new"
  had "api-$api.json" "$work/had" || exit 1
  cmp -s <(jq -S . "$work/new") <(jq -S . "$work/had") && continue
  put "builders/api-$api.json" "$work/new" "public, max-age=300" "application/json"
  echo "api-$api.json: $(jq '.builders | length' "$work/new") builders"
done
[ "$failed" = 0 ]
