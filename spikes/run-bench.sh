#!/usr/bin/env bash
# Runs the GPUI editor benchmark matrix of ticket #11 and appends one JSON line per run to
# the given result file. Build first:
#   (cd spikes/gpui-editor-bench    && cargo build --release)
#   (cd spikes/gpui-editor-bench-hl && cargo build --release)
#
# Usage: spikes/run-bench.sh results.jsonl [timeout-seconds]
#
# Every run opens a real window and drives it for a few seconds; do not use the machine while
# the matrix runs, it disturbs the frame times.
set -u
out="${1:-results.jsonl}"
limit="${2:-90}"
here="$(cd "$(dirname "$0")" && pwd)"
custom_bin="$here/gpui-editor-bench/target/release/gpui-editor-bench.exe"
hl_bin="$here/gpui-editor-bench-hl/target/release/gpui-editor-bench-hl.exe"

run() { # bin variant size scenario
  local bin="$1" variant="$2" size="$3" scenario="$4" label
  label="$variant/${size}mb/$scenario"
  echo "== $label" >&2
  local line
  line="$(timeout "$limit" "$bin" "$variant" "$size" "$scenario" 2>/dev/null | tail -n 1)"
  if [ -z "$line" ]; then
    line="{\"case\":\"$label\",\"error\":\"no result within ${limit}s\"}"
  fi
  echo "$line" >> "$out"
}

for size in 1 10 50 line; do
  for scenario in scroll type; do
    run "$custom_bin" builtin "$size" "$scenario"
    run "$hl_bin" builtin "$size" "$scenario"
    run "$custom_bin" custom "$size" "$scenario"
  done
done
