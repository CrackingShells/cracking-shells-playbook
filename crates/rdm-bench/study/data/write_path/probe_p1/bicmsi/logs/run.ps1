$u = $env:USERPROFILE
$O = "$u\cp-p1out"
New-Item -ItemType Directory -Force "$O\logs" | Out-Null
$env:RDM_BENCH_HOME = "$u\wp-home"
$env:RDM_BENCH_SHA = '2dde6a1c32a4'
$env:RDM_BENCH_RUSTC = (rustc --version)
$env:RDM_BENCH_PROBE_LOG = "$O\logs\probe.log"
$env:RDM_BENCH_READER_LOG = "$O\logs\readers.log"
Set-Location "$u\cp-src-p1"
[int][double]::Parse((Get-Date -UFormat %s)) | Out-File -Encoding ascii "$O\logs\start.epoch"
Get-Date -Format o | Out-File -Encoding ascii "$O\logs\start.time"
& "$u\cp-p1.exe" matrix --host bicmsi --cells "$u\cp-p1grid.csv" --out $O --origin real --filesystem ntfs --av-state off --accept-projection --cost-table crates\rdm-bench\study\cost_table.csv *> "$O\logs\matrix.log"
"$LASTEXITCODE" | Out-File -Encoding ascii "$O\logs\exit"
Get-Date -Format o | Out-File -Encoding ascii "$O\logs\end.time"
