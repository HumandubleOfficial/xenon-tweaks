#!/bin/sh
# Builds the tests, then runs every module's tests side by side at idle priority.
cd "$(dirname "$0")" || exit 1
powershell -NoProfile -ExecutionPolicy Bypass -File build.ps1 test --no-run 2>target/build.log || { grep -A12 '^error' target/build.log; exit 1; }
exe=$(sed -n 's/.*(\(target.*\.exe\)).*/\1/p' target/build.log | tr '\\' '/' | tail -1)
pids=
for m in "$@"; do nice -n 19 "$exe" "$m::" >"target/t-$m.log" 2>&1 & pids="$pids $!"; done
fail=0; for p in $pids; do wait "$p" || fail=1; done
for m in "$@"; do grep -HE 'FAILED|panicked|test result' -A3 "target/t-$m.log" | sed 's|target/t-||'; done
exit $fail
