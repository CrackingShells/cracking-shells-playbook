$u = $env:USERPROFILE
$bat = "$u\wp3-seams.cmd"
@"
@echo off
set VCToolsVersion=14.44.35207
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
set RDM_BENCH_SHA=7cc8a78f87bb
set CARGO_TARGET_DIR=$u\wp3-target
cd /d $u\wp3-src\crates\rdm-bench\study
python seams.py --negative-control --host bicmsi --control-cells write_replace_process,write_batch_10_process --scratch $u\wp3-seams --clean
exit /b %ERRORLEVEL%
"@ | Out-File -Encoding ascii $bat
cmd /c "$bat" *> "$u\wp3-seams.log"
"$LASTEXITCODE" | Out-File -Encoding ascii "$u\wp3-seams.exit"
