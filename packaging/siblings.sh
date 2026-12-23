#!/bin/sh
# Fetch the projects the build reads beside this one (ok_pak_common, what pak builders and OpenKumite share) at the
# commits crates/kumite_builders/siblings.txt names. A folder that is already there is left as it is.
# usage: sh packaging/siblings.sh
set -e
cd "$(dirname "$0")/.."
tr -d '\r' < crates/kumite_builders/siblings.txt | while read -r name commit; do
  dir=../$name
  if [ -e "$dir" ]; then
    echo "$name: already there, left as it is"
    continue
  fi
  git init -q "$dir.part"
  git -C "$dir.part" config core.autocrlf false
  git -C "$dir.part" remote add origin "https://github.com/openkumite/$name"
  git -C "$dir.part" fetch -q --depth 1 origin "$commit"
  git -C "$dir.part" checkout -q FETCH_HEAD
  mv "$dir.part" "$dir"
  echo "$name: $commit"
done
