$u = $env:USERPROFILE
$env:RDM_BENCH_HOME = "$u\wp-home"
$env:RDM_BENCH_SHA = '7cc8a78f87bb'
$env:RDM_BENCH_RUSTC = (rustc --version)
New-Item -ItemType Directory -Force "$u\wp3-run" | Out-Null
Set-Location "$u\wp3-run"
$common = @('--host','bicmsi','--cells',"$u\wp3-grid.csv",'--origin','real','--filesystem','ntfs','--av-state','off','--max-hours','7.5')
"start " + (Get-Date -Format o) | Out-File -Append -Encoding ascii steps.log
& "$u\rdm-bench-7cc8a78f87bb-on.exe" matrix @common --run-id on --out out_on *> matrix_on.log
$rc1 = $LASTEXITCODE
"on=$rc1 " + (Get-Date -Format o) | Out-File -Append -Encoding ascii steps.log
& "$u\rdm-bench-7cc8a78f87bb-off.exe" matrix @common --run-id off --out out_off *> matrix_off.log
$rc2 = $LASTEXITCODE
"off=$rc2 " + (Get-Date -Format o) | Out-File -Append -Encoding ascii steps.log
"$rc1 $rc2" | Out-File -Encoding ascii run.exit
