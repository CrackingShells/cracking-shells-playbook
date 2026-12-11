#!/bin/bash
S=/private/tmp/claude-501/s/360458750224/scratchpad; R=$S/run_mac
export RDM_BENCH_HOME=$S/pil2/home-mac RDM_BENCH_SHA=a719dac9a040 RDM_BENCH_RUSTC="$(rustc --version)"
cd $R
k=$1
echo "START $k $(date '+%F %T') load: $(uptime)" 
$S/rdm-bench-a719dac9a040-$k matrix --host mac --origin real --filesystem apfs --av-state na --max-hours 2 --run-id $k --out $R/out_$k
echo "END $k rc=$? $(date '+%F %T') load: $(uptime)"
