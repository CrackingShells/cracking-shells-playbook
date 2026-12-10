$d="$env:USERPROFILE\rdm-redesign\p1_rerun_after_ab"; Set-Location $d
$env:Path += ";$env:USERPROFILE\.cargo\bin"
function L($m){ "$(Get-Date -Format s) $m" | Out-File -Append -Encoding ascii "$d\progress.log" }
L start2
Remove-Item "$d\job.exit" -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$d\src" | Out-Null
tar -xzf "$d\src.tgz" -C "$d\src"
$env:CARGO_TARGET_DIR="$d\target"; $env:RDM_BENCH_SHA="678516afd31f"; $env:RDM_BENCH_HOME="$env:USERPROFILE\rdm-bench-home"
$env:RDM_BENCH_RUSTC=(rustc --version)
Set-Location "$d\src"
cargo build --release --locked -p rdm-bench --features profile *> "$d\build.log"
if($LASTEXITCODE){ L "build FAIL"; "build_failed" | Set-Content "$d\job.exit"; exit 1 }
L "build done"
Set-Location $d
"cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average)" | Out-File -Encoding ascii "$d\load_before.txt"
& "$d\target\release\rdm-bench.exe" matrix --host bicmsi --cells "$d\grid_p1.csv" --runs 3 --read-setting notify --origin real --filesystem ntfs --av-state off --out "$d\out" --run-id p1bic --accept-projection *> "$d\matrix.log"
$rc=$LASTEXITCODE
"cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average)" | Out-File -Encoding ascii "$d\load_after.txt"
L "matrix exit $rc"
"$rc" | Set-Content "$d\job.exit"
