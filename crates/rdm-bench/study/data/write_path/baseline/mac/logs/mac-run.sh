S=/private/tmp/claude-501/s/543988991217/scratchpad
export RDM_BENCH_HOME=$S/home RDM_BENCH_SHA=e6b4f0659015 RDM_BENCH_RUSTC="$(rustc --version)"
cd $S && mkdir -p macrun && cd macrun
C="--host mac --cells $S/grid_baseline.csv --origin real --filesystem apfs --av-state na"
date +%T > start.time
$S/rdm-bench-on matrix $C --run-id on --out out_on > matrix_on.log 2>&1 || { echo 1 > run.exit; exit 1; }
$S/rdm-bench-off matrix $C --run-id off --out out_off > matrix_off.log 2>&1 || { echo 2 > run.exit; exit 2; }
date +%T > end.time; echo 0 > run.exit
