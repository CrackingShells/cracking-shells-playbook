$u = $env:USERPROFILE
$bat = "$u\wp-seams.cmd"
@"
@echo off
set VCToolsVersion=14.44.35207
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
set RDM_BENCH_SHA=e6b4f0659015
cd /d $u\wp-src\crates\rdm-bench\study
python seams.py --negative-control --host bicmsi --control-cells write_refused_batch_10_process,write_dryrun_batch_10_process --scratch $u\wp-seams --clean
exit /b %ERRORLEVEL%
"@ | Out-File -Encoding ascii $bat
cmd /c "$bat" *> "$u\wp-seams.log"
"$LASTEXITCODE" | Out-File -Encoding ascii "$u\wp-seams.exit"
