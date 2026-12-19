#!/usr/bin/env bash
# Runs every fuzz target for SECONDS seconds (default 120), one libFuzzer job each, at most
# 8 at a time. Linux only (libFuzzer with ASan); from Windows, run it inside WSL.
# Usage: fuzz/run-all.sh [seconds] [target...]
set -uo pipefail
cd "$(dirname "$0")"
seconds=${1:-120}
shift || true
targets=("$@")
[ ${#targets[@]} -gt 0 ] || mapfile -t targets < <(cargo fuzz list)
export RUSTC_WRAPPER=
cargo fuzz build -O || exit 1
status=0
pids=()
for target in "${targets[@]}"; do
  mkdir -p "corpus/$target" "artifacts/$target"
  cargo fuzz run -O "$target" -- -max_total_time="$seconds" -rss_limit_mb=2048 -timeout=10 \
    > "artifacts/$target.log" 2>&1 &
  pids+=("$!:$target")
  while [ "$(jobs -rp | wc -l)" -ge 8 ]; do sleep 1; done
done
for entry in "${pids[@]}"; do
  pid=${entry%%:*}
  target=${entry#*:}
  if wait "$pid"; then
    echo "ok      $target: $(grep -Eo 'Done [0-9]+ runs' "artifacts/$target.log" | tail -1)"
  else
    status=1
    echo "FAILED  $target: see fuzz/artifacts/$target.log and fuzz/artifacts/$target/"
  fi
done
exit $status
