S=/private/tmp/claude-501/s/333355683001/scratchpad/s2
export RDM_BENCH_HOME=$S/machome RDM_BENCH_SHA=1d11e782953f RDM_BENCH_RUSTC="$(rustc --version)"
cd $S
C="--host mac --cells grid_mac.csv --origin real --filesystem apfs --av-state na --accept-projection --max-hours 2.5"
date +%FT%T > start.time; uptime > load_start.txt
./rdm-bench-on matrix $C --skip project_outline --reason "needs GraphView (graph_view)" --run-id on --out out_on > matrix_on.log 2>&1
rc=$?; echo "on=$rc" >> steps.log
if [ $rc -eq 0 ]; then ./rdm-bench-off matrix $C --skip project_outline --reason "needs GraphView (graph_view)" --run-id off --out out_off > matrix_off.log 2>&1; rc=$?; echo "off=$rc" >> steps.log; fi
uptime > load_end.txt; date +%FT%T > end.time; echo $rc > run.exit
