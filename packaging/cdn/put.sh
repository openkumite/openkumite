# shellcheck shell=bash
# Puts one file in the download CDN's bucket: sourced by upload.sh and builders.sh.
# With OUT=DIR it goes into that folder instead, to try a script out.
BUCKET=${BUCKET:-openkumite-releases}
WRANGLER=${WRANGLER:-4.163.0}

put() { # KEY FILE CACHE-CONTROL [CONTENT-TYPE]
  if [ -n "${OUT:-}" ]; then mkdir -p "$(dirname "$OUT/$1")" && cp "$2" "$OUT/$1"; return; fi
  local args=(r2 object put "$BUCKET/$1" --file "$2" --cache-control "$3" --remote)
  [ -n "${4:-}" ] && args+=(--content-type "$4")
  case "$1" in *.json) ;; *) args+=(--content-disposition "attachment; filename=\"$(basename "$1")\"") ;; esac
  for try in 1 2 3; do
    npx --yes "wrangler@$WRANGLER" "${args[@]}" >/dev/null && return 0
    echo "retrying $1 ($try)" >&2; sleep $((try * 5))
  done
  return 1
}
