#!/usr/bin/env bash
# Run a Windows command line without any visible console window and print its output.
# Usage: tools/hidden.sh 'powershell -NoProfile ...' [outfile]
set -u
cmd="$1"
tag="$$_$RANDOM"
out="${2:-C:\Users\degradant\Documents\wolfity\shots\_hidden_out_$tag.txt}"
bat="C:\Users\degradant\Documents\wolfity\shots\_hidden_cmd_$tag.cmd"
printf '@echo off\r\n%s > "%s" 2>&1\r\n' "$cmd" "$out" > "shots/_hidden_cmd_$tag.cmd"
wscript //nologo //B "C:\Users\degradant\Documents\wolfity\tools\run-hidden.vbs" "cmd /c $bat"
code=$?
cat "$out" 2>/dev/null
rm -f "$out" "shots/_hidden_cmd_$tag.cmd"
exit $code
