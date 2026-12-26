#!/bin/sh
# Opens the app with an empty data folder and checks that it stays open and looks around.
#   sh scripts/ci-open.sh <program>
set -eu
data=$(mktemp -d)/data
"$1" --data "$data" &
pid=$!
n=0
while [ ! -f "$data/local.json" ] && [ $n -lt 60 ]; do
  sleep 1
  n=$((n + 1))
done
sleep 5
kill -0 $pid || { echo "it ended by itself"; exit 1; }
if [ "$(uname)" = Darwin ]; then
  cat > "$data/windows.swift" <<'SWIFT'
import CoreGraphics
let all = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as! [[String: Any]]
for w in all where (w["kCGWindowOwnerName"] as? String) == "MServer" {
    print("window", w["kCGWindowBounds"]!, "layer", w["kCGWindowLayer"]!, "on screen", w["kCGWindowIsOnscreen"] ?? 0)
}
SWIFT
  swift "$data/windows.swift" | tr -d '\n '
  echo
fi
ps -o time=,rss= -p $pid 2>/dev/null || true
kill $pid
[ -f "$data/local.json" ] || { echo "no scan after $n s"; ls -la "$data"; exit 1; }
echo "scanned after $n s"
grep -o '"name": *"[^"]*"' "$data/local.json" | sed 's/.*: *//' | tr '\n' ' '
