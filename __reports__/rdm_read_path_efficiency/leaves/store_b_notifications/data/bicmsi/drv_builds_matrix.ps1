$d="$env:USERPROFILE\rdm-redesign\store_b_notifications"; Set-Location $d
$env:Path += ";$env:USERPROFILE\.cargo\bin"
$env:CARGO_TARGET_DIR="$d\target"; $env:RDM_BENCH_HOME="$d\home"; $env:RDM_BENCH_SHA="be62ca6ffc1b"
$env:RDM_BENCH_RUSTC=(rustc --version)
$o="$d\out"; New-Item -ItemType Directory -Force $o,"$o\probe","$o\matrix","$d\home\masters" | Out-Null
$t0=Get-Date
function L($m){ "$(Get-Date -Format s) $m" | Out-File -Append -Encoding ascii "$o\progress.log" }
function Fail($m){ L "FAIL $m"; "failed $m" | Set-Content "$o\job.exit"; exit 1 }
function El { ((Get-Date)-$t0).TotalMinutes }
# builds
Set-Location "$d\src"
cargo build --release --locked -p rdm-bench *> "$o\build_off.log"; if($LASTEXITCODE){Fail build_off}
Copy-Item "$d\target\release\rdm-bench.exe" "$d\bin_off.exe"
cargo build --release --locked -p rdm-bench --features profile *> "$o\build_on.log"; if($LASTEXITCODE){Fail build_on}
Copy-Item "$d\target\release\rdm-bench.exe" "$d\bin_on.exe"
Set-Location $d
robocopy "$d\src" "$d\probe_src" /E /MT:8 /NFL /NDL /NJH /NJS /NP | Out-Null
$f="$d\probe_src\crates\rdm-engine\src\watch\mod.rs"
(Get-Content $f -Raw).Replace("pub(crate) const BURST: usize = 2_048;","pub(crate) const BURST: usize = 65_536;") | Set-Content -NoNewline $f
New-Item -ItemType Directory -Force "$d\probe_src\crates\b-probe\src" | Out-Null
Copy-Item "$d\probe\Cargo.toml" "$d\probe_src\crates\b-probe\"; Copy-Item "$d\probe\main.rs" "$d\probe_src\crates\b-probe\src\"
Set-Location "$d\probe_src"
cargo build --release --offline -p b-probe *> "$o\probe_build.log"; if($LASTEXITCODE){Fail probe_build}
Set-Location $d
L "builds done $([int](El)) min"
# masters (shared bench home, read only)
$sh="$env:USERPROFILE\rdm-bench-home\masters"; $M="$d\home\masters"
foreach($s in "n160-h1","n160-h10","n1600-h1","n1600-h10","n16000-h10"){
  $n="$s-s20261204-gc6c094b823ae1805"
  robocopy "$sh\$n" "$M\$n" /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
  Copy-Item "$sh\$n.*" $M
}
L "masters copied $([int](El)) min"
# k probe: one clone for the three modes
$P="$d\probe_src\target\release\b-probe.exe"; if(-not (Test-Path $P)){ $P="$d\target\release\b-probe.exe" }
robocopy "$M\n16000-h10-s20261204-gc6c094b823ae1805" "$d\wk" /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
L "k clone ready $([int](El)) min"
foreach($m in "reread","burst","check"){
  $f="$o\probe\k_$m.csv"
  "load_before cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average) $(Get-Date -Format s)" | Out-File -Append -Encoding ascii $f
  & $P k "$d\wk" $m "1,16,128,512,1024,2048,4096,8192,16000" 3 2>&1 | Out-File -Append -Encoding ascii $f
  "load_after cpu% $((Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average) $(Get-Date -Format s)" | Out-File -Append -Encoding ascii $f
  L "k $m done $([int](El)) min"
}
Remove-Item -Recurse -Force "$d\wk"
"kprobe_done" | Set-Content "$o\k.exit"
# matrix
function Call($c,$n,$h,$s,$tag){
  if((El) -gt 170){ L "SKIP $c $n $h $s (cutoff)"; return }
  $b = if($c -eq "warm_read_nochange"){"$d\bin_off.exe"}else{"$d\bin_on.exe"}
  $dir="$o\matrix\${c}_${s}_${n}_${h}$tag"
  L "call $c $n $h $s $tag"
  & $b matrix --host bicmsi --cell $c --nodes $n --history $h --runs 3 --read-setting $s --origin real --filesystem ntfs --av-state off --out $dir --accept-projection 2>&1 | Out-File -Append -Encoding ascii "$o\matrix\matrix.log"
  L "  exit $LASTEXITCODE $([int](El)) min"
}
foreach($line in Get-Content "$d\table_bicmsi.tsv"){ $p=$line -split "`t"; Call $p[0] $p[1] $p[2] $p[3] "" }
git -C $env:RDM_BENCH_HOME init -q -b main; "m" | Set-Content "$env:RDM_BENCH_HOME\marker"
git -C $env:RDM_BENCH_HOME add marker; git -C $env:RDM_BENCH_HOME -c user.name=t -c user.email=t@example.com commit -q -m marker
foreach($s in "notify","check_nodes"){ Call warm_read_nochange 16000 10 $s "_stamp" }
Remove-Item -Recurse -Force "$env:RDM_BENCH_HOME\.git","$env:RDM_BENCH_HOME\marker"
"matrix_done" | Set-Content "$o\matrix.exit"
# optional sessions
if((El) -lt 90){
  New-Item -ItemType Directory -Force "$o\session" | Out-Null
  foreach($i in 1,2,3){ foreach($s in "notify","check_nodes"){
    if((El) -gt 170){ L "SKIP session $i $s (cutoff)"; continue }
    $c="$d\camp"; robocopy "$M\n16000-h10-s20261204-gc6c094b823ae1805" $c /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
    L "session $i $s start $([int](El)) min"
    & "$d\bin_on.exe" session --campaign $c --master "$M\n16000-h10-s20261204-gc6c094b823ae1805" --cells "tree_rev,warm_read_after_change" --read-setting $s --warmup 2 --k 10 2>&1 | Out-File -Encoding ascii "$o\session\${s}_$i.txt"
    Remove-Item -Recurse -Force $c
  }}
} else { L "sessions skipped (elapsed over 90 min)" }
"done" | Set-Content "$o\job.exit"
