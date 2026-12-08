$u=$env:USERPROFILE; $env:Path="$u\.cargo\bin;"+$env:Path
$env:RDM_BENCH_HOME="$u\rdm-bench-home"; $env:RDM_BENCH_SHA='a719dac9a040'; $env:RDM_BENCH_RUSTC=(rustc --version)
Set-Location "$u\rdm-run"
$n='ceil_alloc'
function L($m){ "$m $(Get-Date -Format 's')" | Out-File -Append "$n.log" -Encoding ascii }
L 'build start'
Set-Location "$u\rdm-bench-src"
cmd /c "cargo build --release -p rdm-bench --locked --features profile,mimalloc --target-dir `"$u\rdm-bench-target`" > `"$u\rdm-run\build_$n.log`" 2>&1"
$rc=$LASTEXITCODE; L "build rc=$rc"
Set-Location "$u\rdm-run"
if ($rc -ne 0) { "$rc" | Out-File "$n.exit" -Encoding ascii; exit }
Copy-Item "$u\rdm-bench-target\release\rdm-bench.exe" "$u\rdm-bench-a719dac9a040-mimalloc.exe" -Force
$v = & "$u\rdm-bench-a719dac9a040-mimalloc.exe" version; L "version $v"
cmd /c "`"$u\rdm-bench-a719dac9a040-on.exe`" matrix --host bicmsi --origin real --filesystem ntfs --av-state off --max-hours 13 --cell ceiling_decode_value_mimalloc --bin-mimalloc `"$u\rdm-bench-a719dac9a040-mimalloc.exe`" --run-id ceil_alloc --out out_ceil_alloc > matrix_$n.log 2>&1"
$rc=$LASTEXITCODE; L "matrix rc=$rc"
"$rc" | Out-File "$n.exit" -Encoding ascii
