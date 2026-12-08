$u=$env:USERPROFILE; $env:Path="$u\.cargo\bin;"+$env:Path
$sha='2f1fbe3357d4'
$env:RDM_BENCH_HOME="$u\rdm-bench-home"; $env:RDM_BENCH_SHA=$sha; $env:RDM_BENCH_RUSTC=(rustc --version)
$r="$u\rdm-run"; $n='plant'; $log="$r\$n.log"
function L($m){ "$m $(Get-Date -Format 's')" | Out-File -Append $log -Encoding ascii }
L 'unzip'
Remove-Item "$u\rdm-plant-src" -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive "$r\plant_src.zip" "$u\rdm-plant-src" -Force
Set-Location "$u\rdm-plant-src"
L 'build start'
cmd /c "cargo build --release -p rdm-bench --locked --features profile --target-dir `"$u\rdm-bench-target`" > `"$r\build_$n.log`" 2>&1"
$rc=$LASTEXITCODE; L "build rc=$rc"
if ($rc -ne 0) { "$rc" | Out-File "$r\$n.exit" -Encoding ascii; exit }
Copy-Item "$u\rdm-bench-target\release\rdm-bench.exe" "$u\rdm-bench-$sha-on.exe" -Force
$v = & "$u\rdm-bench-$sha-on.exe" version; L "version $v"
Set-Location $r
cmd /c "`"$u\rdm-bench-$sha-on.exe`" matrix --host bicmsi --origin pilot --filesystem ntfs --av-state off --window-s 2 --accept-projection --cells plant_grid.csv --run-id on --out out_plant > matrix_$n.log 2>&1"
$rc=$LASTEXITCODE; L "matrix rc=$rc"
"$rc" | Out-File "$r\$n.exit" -Encoding ascii
