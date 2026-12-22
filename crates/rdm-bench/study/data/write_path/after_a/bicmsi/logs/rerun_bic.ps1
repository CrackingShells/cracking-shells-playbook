$r='C:\Users\sshuser\wp-s2'
Set-Location $r
$env:RDM_BENCH_HOME='C:\Users\sshuser\wp-home'
$env:RDM_BENCH_SHA='1d11e782953f'
$env:RDM_BENCH_RUSTC=(rustc --version)
Get-Date -Format s | Out-File -Encoding ascii "$r\rerun_start.time"
& "$r\rdm-bench-off.exe" matrix --host bicmsi --cells "$r\grid_bic_rerun.csv" --origin real --filesystem ntfs --av-state off --accept-projection --max-hours 7.5 --run-id rerun --out "$r\out_rerun" *> "$r\matrix_rerun.log"
$rc=$LASTEXITCODE
Get-Date -Format s | Out-File -Encoding ascii "$r\rerun_end.time"
"$rc" | Out-File -Encoding ascii "$r\rerun.exit"
