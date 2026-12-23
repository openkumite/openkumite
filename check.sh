#!/bin/sh
# The checks: `sh check.sh [commit|push|all|games|fmt|lint|test|deny|fuzz] [fuzz seconds]`.
#   commit (the pre-commit hook): no games in the engine; rustfmt; clippy (native, wasm, the fuzz crate) with warnings as errors; the tests;
#   push (the pre-push hook):     those, and cargo deny (advisories, licences, sources, bans: deny.toml);
#   all:                          those, and every fuzz target for a while (60 s each by default).
# Tests that need a game's pak read its path from a variable (OK_PAK, OK_ONLINE_PAK) and are skipped without it.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here"
step() { printf '\n== %s\n' "$*"; }
# The engine plays any pak and knows no game: only the list of builders (kumite_builders, the manifests) names them.
games() {
    step "no games in the engine"
    names='tekken|bloody.?roar|virtua.?fighter|vf4|tobal|dead.or.alive|doa2|soul.?calibur|cross-?fight|crossover'
    names="$names|(^|[^a-z0-9])(br[123]|t[34]|ttt|sc2|q3dm[0-9]+)([^a-z0-9]|\$)"
    if git grep --untracked -nIiE "$names" -- app crates fuzz games packaging web .github \
        ':!crates/kumite_builders' ':!*Cargo.toml' ':!*Cargo.lock' ':!fuzz/corpus'; then
        echo "a game's name or code: it belongs in its pak builder"
        return 1
    fi
}
fmt() {
    step fmt
    cargo fmt --check
    cargo fmt --manifest-path fuzz/Cargo.toml --check
}
lint() {
    step clippy
    cargo clippy --workspace --all-targets --release -q -- -D warnings
    step "clippy (wasm)"
    cargo clippy --release --target wasm32-unknown-unknown -p openkumite -p kumite_convert_web -q -- -D warnings
    step "clippy (fuzz targets)"
    # (its own target directory: a fuzz run may hold fuzz/target meanwhile, with nightly)
    CARGO_TARGET_DIR="$here/target/fuzz-check" cargo clippy --manifest-path fuzz/Cargo.toml --release -q -- -D warnings
}
tests() {
    step test
    if ! out=$(cargo test --workspace --release 2>&1); then
        printf '%s\n' "$out" | grep -vE '^test .* ok$|^running |^$' | tail -80
        return 1
    fi
    printf '%s\n' "$out" | awk '/^test result/ { p += $4; i += $8 } END { printf "%d passed, %d ignored\n", p, i }'
}
deny() {
    step deny
    cargo deny --log-level error check
}
fuzz() {
    step fuzz
    sh fuzz/run.sh "${1:-60}"
}
case "${1:-push}" in
    commit) games; fmt; lint; tests ;;
    push) games; fmt; lint; tests; deny ;;
    all) games; fmt; lint; tests; deny; fuzz "$2" ;;
    games) games ;;
    fmt) fmt ;;
    lint) lint ;;
    test) tests ;;
    deny) deny ;;
    fuzz) fuzz "$2" ;;
    *) echo "usage: sh check.sh [commit|push|all|games|fmt|lint|test|deny|fuzz] [fuzz seconds]"; exit 2 ;;
esac
printf '\nchecks passed\n'
