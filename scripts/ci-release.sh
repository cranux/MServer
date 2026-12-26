#!/bin/sh
# Puts files on the release page of the tag this GitHub run is for. Whichever system finishes
# first creates the page; the others add to it.
#   sh scripts/ci-release.sh <file>...
set -eu
tag=$GITHUB_REF_NAME
v=${tag#v}
pre=
case $v in *-*) pre=--prerelease ;; esac
notes="| 系统 | 文件 |
|---|---|
| Windows 10 / 11（64 位） | \`MServer-$v-windows-x64.zip\` |
| Mac，Apple 芯片 | \`MServer-$v-macos-apple-silicon.zip\` |
| Mac，Intel 芯片 | \`MServer-$v-macos-intel.zip\` |

各系统分别打包，还没出现的文件稍后会自动加上。Windows 请解压到纯英文、不含空格的目录；Mac 第一次打开的方法见 [README](https://github.com/$GITHUB_REPOSITORY#使用)。"
n=0
until gh release view "$tag" --json url --jq .url; do
  n=$((n + 1))
  [ $n -le 5 ] || exit 1
  gh release create "$tag" --verify-tag --title "MServer $v" --notes "$notes" --generate-notes $pre || sleep 3
done
gh release upload "$tag" "$@" --clobber
echo "uploaded: $*"
