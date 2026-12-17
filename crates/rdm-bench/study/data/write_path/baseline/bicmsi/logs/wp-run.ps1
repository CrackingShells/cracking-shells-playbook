$u = $env:USERPROFILE
$env:RDM_BENCH_HOME = "$u\wp-home"
$env:RDM_BENCH_SHA = 'e6b4f0659015'
$env:RDM_BENCH_RUSTC = (rustc --version)
New-Item -ItemType Directory -Force "$u\wp-run" | Out-Null
Set-Location "$u\wp-run"
$reason = (Get-Content "$u\wp-skip.txt" -Raw).Trim()
$common = @('--host','bicmsi','--cells',"$u\wp-grid.csv",'--origin','real','--filesystem','ntfs','--av-state','off','--max-hours','7.5')
& "$u\rdm-bench-e6b4f0659015-on.exe" matrix @common --run-id on --out out_on *> matrix_on.log
$rc = $LASTEXITCODE
"on=$rc" | Out-File -Append -Encoding ascii steps.log
if ($rc -eq 0) {
  & "$u\rdm-bench-e6b4f0659015-off.exe" matrix @common --skip conc_procs_p30_w4 --reason $reason --run-id off --out out_off *> matrix_off.log
  $rc = $LASTEXITCODE
  "off=$rc" | Out-File -Append -Encoding ascii steps.log
}
"$rc" | Out-File -Encoding ascii run.exit
