#!/bin/sh
# Compressed copies of the browser build (pkg/: brotli and gzip) for the web server to send (web/serve.sh; nginx:
# gzip_static / brotli_static). Only what changed since its copy is redone.
set -e
cd "$(dirname "$0")"
for f in pkg/*.wasm pkg/*.js; do
  [ -e "$f" ] || continue
  if [ ! -e "$f.gz" ] || [ "$f" -nt "$f.gz" ]; then gzip -9 -k -f -n "$f" && touch "$f.gz"; fi
  if command -v brotli >/dev/null && { [ ! -e "$f.br" ] || [ "$f" -nt "$f.br" ]; }; then brotli -f -q 11 -o "$f.br" "$f"; fi
done
