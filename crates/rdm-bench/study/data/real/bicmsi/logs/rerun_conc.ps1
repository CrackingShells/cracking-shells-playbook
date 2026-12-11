$u=$env:USERPROFILE; $env:Path="$u\.cargo\bin;"+$env:Path
$env:RDM_BENCH_HOME="$u\rdm-bench-home"; $env:RDM_BENCH_SHA='a719dac9a040'; $env:RDM_BENCH_RUSTC=(rustc --version)
Set-Location "$u\rdm-run"
$n='rerun_conc'
"start $(Get-Date -Format 's')" | Out-File -Append "$n.log" -Encoding ascii
cmd /c "`"$u\rdm-bench-a719dac9a040-off.exe`" matrix --host bicmsi --origin real --filesystem ntfs --av-state off --max-hours 13 --cell conc_procs_p30_w0 --nodes 16000 --history 10 --runs 1 --run-id rerun_conc --out out_rerun_conc > matrix_$n.log 2>&1"
"$LASTEXITCODE" | Out-File "$n.exit" -Encoding ascii
"end $(Get-Date -Format 's')" | Out-File -Append "$n.log" -Encoding ascii
