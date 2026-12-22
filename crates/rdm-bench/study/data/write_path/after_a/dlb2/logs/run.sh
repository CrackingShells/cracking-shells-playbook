. ~/.cargo/env
export RDM_BENCH_HOME=$HOME/wp-s2/home RDM_BENCH_SHA=1d11e782953f RDM_BENCH_RUSTC="$(rustc --version)"
cd ~/wp-s2
C="--host dlb2 --cells grid_dlb2.csv --origin real --filesystem ext4 --av-state na --accept-projection --max-hours 1"
SK="--skip project_outline --reason needs_GraphView_(graph_view)"
date +%T > start.time; uptime > load_start.txt
./rdm-bench-on matrix $C --skip project_outline --reason "needs GraphView (graph_view)" --run-id on --out out_on > matrix_on.log 2>&1
rc=$?; echo "on=$rc" >> steps.log
if [ $rc -eq 0 ]; then ./rdm-bench-off matrix $C --skip project_outline --reason "needs GraphView (graph_view)" --run-id off --out out_off > matrix_off.log 2>&1; rc=$?; echo "off=$rc" >> steps.log; fi
uptime > load_end.txt; date +%T > end.time; echo $rc > run.exit
