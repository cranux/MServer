#!/bin/sh
# Opens the app with an empty data folder and checks that it stays open and looks around.
#   sh scripts/ci-open.sh <program>
set -eu
work=$(mktemp -d)
data=$work/data
"$1" --data "$data" &
pid=$!
n=0
while [ ! -f "$data/local.json" ] && [ $n -lt 60 ]; do
  sleep 1
  n=$((n + 1))
done
sleep 5
kill -0 $pid || { echo "it ended by itself"; exit 1; }
if [ ! -f "$data/local.json" ]; then
  echo "no scan after $n s"
  ps -eo pid,ppid,etime,command | tail -25
  kill $pid
  exit 1
fi
if [ "$(uname)" = Darwin ]; then
  cat > "$work/windows.swift" <<'SWIFT'
import CoreGraphics
import Foundation
var shown = false
for w in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
where (w["kCGWindowOwnerName"] as? String) == "MServer" {
    let size = w["kCGWindowBounds"] as! [String: NSNumber]
    print("on screen:", size["Width"]!, "x", size["Height"]!)
    if size["Width"]!.intValue >= 800 { shown = true }
}
exit(shown ? 0 : 1)
SWIFT
  swift "$work/windows.swift" || { echo "its window is not on the screen"; kill $pid; exit 1; }
fi
ps -o time=,rss= -p $pid 2>/dev/null || true
kill $pid
echo "scanned after $n s"
grep -o '"name": *"[^"]*"' "$data/local.json" | sed 's/.*: *//' | tr '\n' ' '
