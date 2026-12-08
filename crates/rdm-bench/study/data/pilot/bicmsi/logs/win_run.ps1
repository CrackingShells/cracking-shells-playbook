$u = $env:USERPROFILE
$env:Path = "$u\.cargo\bin;" + $env:Path
Set-Location "$u\pil2"
New-Item -ItemType Directory -Force out | Out-Null
$env:RDM_BENCH_HOME = "$u\rdm-bench-home"; $env:RDM_BENCH_SHA = 'd5ce18a82035'; $env:RDM_BENCH_RUSTC = (rustc --version)
$on = "$u\rdm-bench-d5ce18a82035-on.exe"; $off = "$u\rdm-bench-d5ce18a82035-off.exe"
$common = "--host bicmsi --origin pilot --filesystem ntfs --av-state off --window-s 2 --accept-projection"
function Step($name, $exe, $grid, $id, $outd) {
  "STEP $name start $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')" | Out-File -Append out\run.log -Encoding ascii
  cmd /c "`"$exe`" matrix $common --cells grids\$grid --run-id $id --out out\$outd > out\$outd.log 2>&1"
  "STEP $name rc=$LASTEXITCODE end $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')" | Out-File -Append out\run.log -Encoding ascii
}
Step 'matrix_on' $on 'bicmsi_on.csv' 'on' 'matrix_on'
Step 'matrix_off' $off 'bicmsi_off.csv' 'off' 'matrix_off'
Step 'spread' $off 'bicmsi_spread.csv' 'spread' 'spread'
Step 'wide' $off 'bicmsi_wide.csv' 'wide' 'wide'
'WIN_DONE' | Out-File -Append out\run.log -Encoding ascii
