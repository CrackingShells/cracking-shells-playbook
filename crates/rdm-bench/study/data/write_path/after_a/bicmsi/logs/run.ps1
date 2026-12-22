$r='C:\Users\sshuser\wp-s2'
Set-Location $r
$env:RDM_BENCH_HOME='C:\Users\sshuser\wp-home'
$env:RDM_BENCH_SHA='1d11e782953f'
$env:RDM_BENCH_RUSTC=(rustc --version)
$c=@('--host','bicmsi','--cells',"$r\grid_bicmsi.csv",'--origin','real','--filesystem','ntfs','--av-state','off','--accept-projection','--max-hours','7.5')
$sk=@('--skip','project_outline','--reason','needs GraphView (graph_view)')
Get-Date -Format s | Out-File -Encoding ascii "$r\start.time"
(Get-Counter "\Processor(_Total)\% Processor Time").CounterSamples.CookedValue | Out-File -Encoding ascii "$r\cpu_start.txt"
& "$r\rdm-bench-on.exe" matrix @c @sk --run-id on --out "$r\out_on" *> "$r\matrix_on.log"
$rc=$LASTEXITCODE
"on=$rc" | Out-File -Append -Encoding ascii "$r\steps.log"
if ($rc -eq 0) {
  & "$r\rdm-bench-off.exe" matrix @c @sk --run-id off --out "$r\out_off" *> "$r\matrix_off.log"
  $rc=$LASTEXITCODE
  "off=$rc" | Out-File -Append -Encoding ascii "$r\steps.log"
}
Get-Date -Format s | Out-File -Encoding ascii "$r\end.time"
"$rc" | Out-File -Encoding ascii "$r\run.exit"
