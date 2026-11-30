#!/bin/sh
# Build the live viewer with a toolchain new enough for it.
#
# The viewer's eframe/egui dependency tree needs a far newer compiler than the
# engine, which targets Rust 1.75 (see the comment in the root Cargo.toml). On a
# machine whose default cargo is older, building it by hand takes two things
# that are easy to get wrong:
#
#   * the newer `cargo`, and
#   * RUSTC pointing at the matching `rustc`. A toolchain's cargo invoked by
#     path still finds `rustc` on PATH, so without this it drives the new cargo
#     with the old compiler and fails exactly as before.
#
# This script finds a suitable toolchain and sets both. Pass any extra cargo
# arguments through, e.g.  scripts/build-gui.sh --offline
set -eu

NEEDED_MINOR=89          # eframe 0.33 needs Rust 1.89+
CRATE=$(CDPATH= cd -- "$(dirname -- "$0")/../crates/holdem-gui" && pwd)

# Minor version of a `cargo --version` / `rustc --version` string, or 0.
minor_of() {
    echo "$1" | sed -n 's/^[a-z]* 1\.\([0-9]*\).*/\1/p' | head -1
}

# Default cargo first: on an up-to-date machine there is nothing to do.
if command -v cargo >/dev/null 2>&1; then
    have=$(minor_of "$(cargo --version 2>/dev/null)")
    if [ -n "${have:-}" ] && [ "$have" -ge "$NEEDED_MINOR" ]; then
        echo "building the viewer with the default toolchain (1.$have)"
        cd "$CRATE"
        exec cargo build --release "$@"
    fi
    echo "default cargo is 1.${have:-?}, too old for the viewer (needs 1.$NEEDED_MINOR+)"
fi

# Otherwise look for an installed rustup toolchain that is new enough. Highest
# version wins, so a box with several gets the newest.
best=
best_minor=0
for bin in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/*/bin; do
    [ -x "$bin/cargo" ] && [ -x "$bin/rustc" ] || continue
    m=$(minor_of "$("$bin/rustc" --version 2>/dev/null)")
    [ -n "${m:-}" ] || continue
    if [ "$m" -ge "$NEEDED_MINOR" ] && [ "$m" -gt "$best_minor" ]; then
        best=$bin
        best_minor=$m
    fi
done

if [ -z "$best" ]; then
    cat >&2 <<MSG
error: no toolchain new enough to build the viewer (need Rust 1.$NEEDED_MINOR or later)

The engine and the CLI do not need one -- they target Rust 1.75 and build with
'make'. Only the optional viewer does. To install one:

    rustup toolchain install $NEEDED_MINOR

then run this again. Without rustup, unpack a newer toolchain anywhere and set
RUSTUP_HOME to its parent, or build by hand -- set both RUSTC and cargo, as the
comment at the top of this script explains.
MSG
    exit 1
fi

echo "building the viewer with 1.$best_minor from $best"
cd "$CRATE"
RUSTC="$best/rustc" exec "$best/cargo" build --release "$@"
