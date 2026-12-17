. ~/.cargo/env
export RDM_BENCH_HOME=$HOME/wp-home RDM_BENCH_SHA=e6b4f0659015 RDM_BENCH_RUSTC="$(rustc --version)"
cd ~/wp-run
C="--host dlb2 --cells $HOME/wp-grid.csv --origin real --filesystem ext4 --av-state na"
$HOME/rdm-bench-e6b4f0659015-on matrix $C --run-id on --out out_on > matrix_on.log 2>&1 || exit 1
$HOME/rdm-bench-e6b4f0659015-off matrix $C --run-id off --out out_off > matrix_off.log 2>&1 || exit 2
exit 0
