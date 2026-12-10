#!/bin/bash
# usage: run_matrix.sh TABLE OUTDIR   env: HOSTLABEL ORIGIN FS AV BIN_ON BIN_OFF RDM_BENCH_HOME RDM_BENCH_SHA RDM_BENCH_RUSTC
# one matrix call per table row (seeded shuffled order), then the git-stamp pair inside a scratch git repo
T=$1; O=$2; mkdir -p $O
call() { # cell nodes hist setting tag
  bin=$BIN_OFF; [ "$1" = warm_read_nochange ] || bin=$BIN_ON
  d=$O/${1}_${4}_${2}_${3}${5}
  echo "== $1 $2 $3 $4 $5 $(date +%T) $(uptime)" >> $O/matrix.log
  $bin matrix --host $HOSTLABEL --cell $1 --nodes $2 --history $3 --runs 3 --read-setting $4 --origin $ORIGIN $IGN --filesystem $FS --av-state $AV --out $d --accept-projection >> $O/matrix.log 2>&1
  echo "   exit $? $(date +%T)" >> $O/matrix.log
}
while IFS=$'\t' read -r c n h s; do call $c $n $h $s ""; done < $T
git -C $RDM_BENCH_HOME init -q -b main && touch $RDM_BENCH_HOME/marker && git -C $RDM_BENCH_HOME add marker && git -C $RDM_BENCH_HOME -c user.name=t -c user.email=t@example.com commit -q -m marker
for s in notify check_nodes; do call warm_read_nochange 16000 10 $s _stamp; done
rm -rf $RDM_BENCH_HOME/.git $RDM_BENCH_HOME/marker
echo done > $O/matrix.exit
