# PowerShell twin of host_probe.py for bic-msi (no Python there). us per file; native robocopy and tar.exe, as the runs use.
$ErrorActionPreference = "Continue"; $n = 10000
$root = Join-Path $env:USERPROFILE ("hp_" + [guid]::NewGuid().ToString("N").Substring(0,8)); $src = "$root\src"
$ds = "nodes","_amendments","_comments"; foreach ($d in $ds) { [void][IO.Directory]::CreateDirectory("$src\$d") }
$body = [Text.Encoding]::ASCII.GetBytes('{"k":"' + ('x' * 460) + '"}'); $base = [DateTime]::new(2023,11,14,0,0,0,[DateTimeKind]::Utc)
function us($sw) { [math]::Round($sw.Elapsed.TotalMilliseconds * 1000 / $n, 1) }
$sw = [Diagnostics.Stopwatch]::StartNew()
for ($i = 0; $i -lt $n; $i++) { $p = "$src\$($ds[$i % 3])\{0:D8}.json" -f $i; [IO.File]::WriteAllBytes($p, $body); [IO.File]::SetLastWriteTimeUtc($p, $base.AddTicks($i)) }
"create+utime us/file " + (us $sw)
$sw = [Diagnostics.Stopwatch]::StartNew(); cmd /c "robocopy `"$src`" `"$root\copy`" /E /COPY:DAT /DCOPY:T /NFL /NDL /NJH /NJS /NP /MT:8 > nul"; "copy (robocopy /MT:8) us/file " + (us $sw) + " rc=" + $LASTEXITCODE
$sw = [Diagnostics.Stopwatch]::StartNew(); cmd /c "robocopy `"$src`" `"$root\copy1`" /E /COPY:DAT /DCOPY:T /NFL /NDL /NJH /NJS /NP > nul"; "copy (robocopy 1 thread) us/file " + (us $sw)
cmd /c "tar.exe -czf `"$root\a.tgz`" -C `"$src`" . 2>&1"
[void][IO.Directory]::CreateDirectory("$root\x"); $sw = [Diagnostics.Stopwatch]::StartNew(); cmd /c "tar.exe -xzf `"$root\a.tgz`" -C `"$root\x`" 2>&1"; "unpack (tar.exe) us/file " + (us $sw)
$files = [IO.Directory]::GetFiles("$root\x", "*.json", [IO.SearchOption]::AllDirectories)
$sw = [Diagnostics.Stopwatch]::StartNew(); foreach ($f in $files) { [void][IO.File]::GetLastWriteTimeUtc($f) }; "stat by path (GetFileAttributesEx) us/file " + (us $sw) + " files " + $files.Count
$sha = [Security.Cryptography.SHA256]::Create(); $sw = [Diagnostics.Stopwatch]::StartNew(); foreach ($f in $files) { [void]$sha.ComputeHash([IO.File]::ReadAllBytes($f)) }; "read+hash us/file " + (us $sw)
$a = [IO.File]::GetLastWriteTimeUtc("$src\nodes\00000000.json").Ticks; $b = [IO.File]::GetLastWriteTimeUtc("$root\x\nodes\00000000.json").Ticks; $c = [IO.File]::GetLastWriteTimeUtc("$root\copy\nodes\00000000.json").Ticks
"mtime kept: tar " + ($a -eq $b) + " robocopy " + ($a -eq $c) + " ($a $b $c)"
Remove-Item -Recurse -Force $root; "left=" + (Test-Path $root)
