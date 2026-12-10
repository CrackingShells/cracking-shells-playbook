$d="$env:USERPROFILE\rdm-redesign\store_b_notifications"; Set-Location $d
$o="$d\out"; $M="$d\home\masters"
function L($m){ "$(Get-Date -Format s) $m" | Out-File -Append -Encoding ascii "$o\progress2.log" }
Remove-Item -Recurse -Force "$d\wk_t" -ErrorAction SilentlyContinue
Remove-Item "$o\probe\k_*.csv","$o\k.exit" -ErrorAction SilentlyContinue
$P="$d\probe_src\target\release\b-probe.exe"; if(-not (Test-Path $P)){ $P="$d\target\release\b-probe.exe" }
foreach($mode in "reread","burst","check"){
  Remove-Item -Recurse -Force "$d\wk" -ErrorAction SilentlyContinue
  robocopy "$M\n16000-h10-s20261204-gc6c094b823ae1805" "$d\wk" /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
  attrib -R "$d\wk\*" /S /D | Out-Null
  $f="$o\probe\k_$mode.csv"
  "load_before cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average) $(Get-Date -Format s)" | Out-File -Append -Encoding ascii $f
  $ErrorActionPreference="Continue"
  & $P k "$d\wk" $mode "1,16,128,512,1024,2048,4096,8192,16000" 3 2>&1 | % { "$_" } | Out-File -Append -Encoding ascii $f
  "load_after cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average) $(Get-Date -Format s)" | Out-File -Append -Encoding ascii $f
  L "k $mode done"
}
Remove-Item -Recurse -Force "$d\wk"
"kdone" | Set-Content "$o\k2.exit"

$t0=Get-Date
function El { ((Get-Date)-$t0).TotalMinutes }
Remove-Item -Recurse -Force "$o\session" -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$o\session" | Out-Null
$env:Path += ";$env:USERPROFILE\.cargo\bin"; $env:RDM_BENCH_HOME="$d\home"; $env:RDM_BENCH_SHA="be62ca6ffc1b"; $env:RDM_BENCH_RUSTC=(rustc --version)
$MM="$M\n16000-h10-s20261204-gc6c094b823ae1805"
foreach($i in 1,2,3){ foreach($s in "notify","check_nodes"){
  if((El) -gt 100){ L "SKIP session $i $s (cutoff)"; continue }
  $c="$d\camp"; Remove-Item -Recurse -Force $c -ErrorAction SilentlyContinue
  robocopy $MM $c /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
  attrib -R "$c\*" /S /D | Out-Null
  L "session $i $s start $([int](El)) min"
  & "$d\bin_on.exe" session --campaign $c --master $MM --cells "tree_rev,warm_read_after_change" --read-setting $s --warmup 2 --k 10 2>&1 | % { "$_" } | Out-File -Encoding ascii "$o\session\${s}_$i.txt"
  Remove-Item -Recurse -Force $c
}}
"done2" | Set-Content "$o\job2.exit"
