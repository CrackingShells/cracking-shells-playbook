#!/bin/bash
export PATH="$HOME/.cargo/bin:$PATH"
export RDM_BENCH_HOME="$HOME/rdm-bench-home" RDM_BENCH_SHA=a719dac9a040
export RDM_BENCH_RUSTC="$(rustc --version)"
cd "$HOME/rdm-run" || exit 90
common="--host dlb2 --origin real --filesystem ext4 --av-state na"
echo "STEP uring start $(date '+%F %T')" >> ceil.log
"$HOME/rdm-bench-a719dac9a040-uring" matrix $common --cell ceiling_list_statx_uring --run-id ceil_uring --out out_ceil_uring > matrix_ceil_uring.log 2>&1
rc=$?; echo "STEP uring rc=$rc end $(date '+%F %T')" >> ceil.log
[ $rc -eq 0 ] || { echo $rc > ceil.exit; exit $rc; }
echo "STEP alloc start $(date '+%F %T')" >> ceil.log
"$HOME/rdm-bench-a719dac9a040-on" matrix $common --cell ceiling_decode_value_mimalloc --bin-mimalloc "$HOME/rdm-bench-a719dac9a040-mimalloc" --run-id ceil_alloc --out out_ceil_alloc > matrix_ceil_alloc.log 2>&1
rc=$?; echo "STEP alloc rc=$rc end $(date '+%F %T')" >> ceil.log
echo $rc > ceil.exit
