#!/bin/bash
# dlb2 real matrix: profile-on (P1-P3, P2, controls) then profile-off (battery, SQ); never two at once.
export PATH="$HOME/.cargo/bin:$PATH"
export RDM_BENCH_HOME="$HOME/rdm-bench-home" RDM_BENCH_SHA=a719dac9a040
export RDM_BENCH_RUSTC="$(rustc --version)"
cd "$HOME/rdm-run" || exit 90
common="--host dlb2 --origin real --filesystem ext4 --av-state na"
echo "STEP on start $(date '+%F %T')" >> run.log
"$HOME/rdm-bench-a719dac9a040-on" matrix $common --run-id on --out out_on > matrix_on.log 2>&1
rc_on=$?
echo "STEP on rc=$rc_on end $(date '+%F %T')" >> run.log
[ $rc_on -eq 0 ] || { echo $rc_on > all.exit; exit $rc_on; }
echo "STEP off start $(date '+%F %T')" >> run.log
"$HOME/rdm-bench-a719dac9a040-off" matrix $common --run-id off --out out_off > matrix_off.log 2>&1
rc_off=$?
echo "STEP off rc=$rc_off end $(date '+%F %T')" >> run.log
echo $rc_off > all.exit
