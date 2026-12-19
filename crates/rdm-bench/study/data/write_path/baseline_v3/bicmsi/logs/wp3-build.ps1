$ErrorActionPreference = 'Continue'
$u = $env:USERPROFILE
$log = "$u\wp3-build.log"
$vc = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat'
$bat = "$u\wp3-build.cmd"
@"
@echo off
set VCToolsVersion=14.44.35207
call "$vc" >nul
set RDM_BENCH_SHA=7cc8a78f87bb
set CARGO_TARGET_DIR=$u\wp3-target
cd /d $u\wp3-src
cargo build --release -p rdm-bench --locked || exit /b 2
copy /y %CARGO_TARGET_DIR%\release\rdm-bench.exe $u\rdm-bench-7cc8a78f87bb-off.exe || exit /b 3
cargo build --release -p rdm-bench --locked --features profile || exit /b 4
copy /y %CARGO_TARGET_DIR%\release\rdm-bench.exe $u\rdm-bench-7cc8a78f87bb-on.exe || exit /b 5
exit /b 0
"@ | Out-File -Encoding ascii $bat
cmd /c "$bat" *> $log
"$LASTEXITCODE" | Out-File -Encoding ascii "$u\wp3-build.exit"
