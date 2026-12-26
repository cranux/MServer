#!/bin/sh
# In a GitHub run for a tag, the tag decides the version: v0.3.0 builds MServer 0.3.0.
set -eu
cd "$(dirname "$0")/.."
case ${GITHUB_REF:-} in refs/tags/*) ;; *) exit 0 ;; esac
version=${GITHUB_REF#refs/tags/v}
if ! printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?'; then
  echo "::error title=Tag::Tags look like v0.3.0 or v0.3.0-beta.1, not ${GITHUB_REF#refs/tags/}"
  exit 1
fi
awk -v v="$version" '!done && /^version = / { $0 = "version = \"" v "\""; done = 1 } { print }' Cargo.toml > Cargo.toml.new
mv Cargo.toml.new Cargo.toml
echo "packaging $version"
