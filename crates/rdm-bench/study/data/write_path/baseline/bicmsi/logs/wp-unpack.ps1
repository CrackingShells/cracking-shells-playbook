$u = $env:USERPROFILE
$env:RDM_BENCH_HOME = "$u\wp-home"
$log = "$u\wp-unpack.log"
$rc = 0
foreach ($a in Get-ChildItem "$u\wp-packs\*.pack") {
  "== $($a.FullName) $(Get-Date -Format T)" | Out-File -Append -Encoding ascii $log
  & "$u\rdm-bench-e6b4f0659015-off.exe" unpack --archive $a.FullName --into $env:RDM_BENCH_HOME *>> $log
  if ($LASTEXITCODE -ne 0) { $rc = 1; break }
}
"$rc" | Out-File -Encoding ascii "$u\wp-unpack.exit"
