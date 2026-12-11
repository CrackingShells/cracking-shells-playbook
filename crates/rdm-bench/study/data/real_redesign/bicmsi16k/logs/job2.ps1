$ErrorActionPreference="Continue"
$d="$env:USERPROFILE\rdm-redesign\rerun_offlock"; cd $d
$env:PATH+=";$env:USERPROFILE\.cargo\bin"
$env:RDM_BENCH_HOME="$env:USERPROFILE\rdm-bench-home"; $env:RDM_BENCH_SHA='c08d946c08cb'; $env:RDM_BENCH_RUSTC=(rustc --version)
$env:CARGO_TARGET_DIR="$d\target"
Remove-Item bic16k.exit,bic16k_stages.tsv -ErrorAction SilentlyContinue
Push-Location src; tar xf ..\delta.tar; cargo build --release --locked -p rdm-bench --features profile *> ..\build_bic16k.log; $rc=$LASTEXITCODE; Pop-Location
if($rc -ne 0){ "build:$rc" | Out-File bic16k.exit -Encoding ascii; exit }
$b="$d\rdm-bench-c08d946c08cb-on.exe"; Copy-Item target\release\rdm-bench.exe $b
$s=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
& $b matrix --host bicmsi --origin real --filesystem ntfs --av-state off --run-id bic16k --out out_bic16k --max-hours 1.5 --accept-projection --cells grid_bic16k_trim.csv --read-setting snapshot *> log_bic16k.txt
$rc=$LASTEXITCODE
"bic16k`t$s`t$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds())`t$rc" | Out-File bic16k_stages.tsv -Append -Encoding ascii
"$rc" | Out-File bic16k.exit -Encoding ascii
