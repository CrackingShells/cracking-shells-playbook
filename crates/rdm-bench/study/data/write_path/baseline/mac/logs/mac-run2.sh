S=/private/tmp/claude-501/s/543988991217/scratchpad
export RDM_BENCH_HOME=$S/home RDM_BENCH_SHA=e6b4f0659015 RDM_BENCH_RUSTC="$(rustc --version)"
cd $S/macrun
C="--host mac --cells $S/grid_baseline.csv --origin real --filesystem apfs --av-state na"
date +%T > start2.time
$S/rdm-bench-off matrix $C --skip conc_procs_p30_w4 --reason "$(cat $S/skip_reason.txt)" --run-id off --out out_off > matrix_off.log 2>&1; echo $? > off.rc
date +%T > end.time; echo $(cat off.rc) > run.exit
