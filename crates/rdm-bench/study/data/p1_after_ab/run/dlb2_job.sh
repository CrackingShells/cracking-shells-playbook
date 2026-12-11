#!/bin/bash
. ~/.cargo/env
d=$HOME/rdm-redesign/p1_rerun_after_ab; cd $d
log() { echo "$(date +%T) $*" >> $d/progress.log; }
log start
mkdir -p src && tar xzf src.tgz -C src
cd src
export CARGO_TARGET_DIR=$d/target RDM_BENCH_SHA=678516afd31f RDM_BENCH_RUSTC="$(rustc --version)" RDM_BENCH_HOME=$HOME/rdm-bench-home
cargo build --release --locked -p rdm-bench --features profile > $d/build.log 2>&1 || { log build FAIL; echo build_failed > $d/job.exit; exit 1; }
log build done
cd $d
uptime > load_before.txt
$d/target/release/rdm-bench matrix --host dlb2 --cells $d/grid_p1.csv --runs 3 --read-setting notify --origin real --filesystem ext4 --av-state na --out $d/out --run-id p1dlb2 > matrix.log 2>&1
rc=$?
uptime > load_after.txt
log "matrix exit $rc"
echo $rc > $d/job.exit
