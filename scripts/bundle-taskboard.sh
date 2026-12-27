#!/bin/sh
# Packs TaskBoard for `cargo build` to take along. Needs Node 22.12 or newer; pnpm comes by itself.
set -eu
cd "$(dirname "$0")/../taskboard"
pnpm=$(sed -n 's/.*"packageManager": "\(pnpm@[^"]*\)".*/\1/p' package.json)
npx --yes "$pnpm" install --frozen-lockfile
npx --yes "$pnpm" run bundle
