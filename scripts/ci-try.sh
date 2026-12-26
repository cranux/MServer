#!/bin/sh
# Runs a command and puts the end of its output on the summary page of the GitHub run.
#   sh scripts/ci-try.sh <title> <command> [arguments]
title=$1
shift
log=$(mktemp)
"$@" >"$log" 2>&1
code=$?
cat "$log"
echo # what follows has to start a line
kind=notice
[ $code = 0 ] || kind=error
printf '::%s title=%s::exit %s%%0A' "$kind" "$title" "$code"
tail -n 45 "$log" | tr -d '\r' | cut -c1-220 | sed 's/%/%25/g' | awk '{ printf "%s%%0A", $0 }'
echo
exit $code
