. ~/.cargo/env
export RDM_BENCH_HOME=$HOME/wp-home RDM_BENCH_SHA=e6b4f0659015 RDM_BENCH_RUSTC="$(rustc --version)"
cd ~/wp-run
$HOME/rdm-bench-e6b4f0659015-off matrix --host dlb2 --cells $HOME/wp-grid.csv --origin real --filesystem ext4 --av-state na --skip conc_procs_p30_w4 --reason "$(cat $HOME/wp-skip.txt)" --run-id off --out out_off > matrix_off.log 2>&1
echo $? > run.exit
