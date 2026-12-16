# Installs EdgeMon from its installer, runs it, installs over the top of the
# running copy and removes it again. For a throwaway test machine.
param([Parameter(Mandatory)] [string]$Setup)
$ErrorActionPreference = "Stop"
$script:Failures = @()
function Check([bool]$ok, [string]$what) {
    if ($ok) { Write-Host "  ok    $what" }
    else { Write-Host "  FAIL  $what"; $script:Failures += $what }
}
function Running { @(Get-Process -Name EdgeMon -ErrorAction SilentlyContinue) }

$Setup = (Resolve-Path $Setup).Path
$folder = Join-Path $env:LOCALAPPDATA "Programs\EdgeMon"
$exe = Join-Path $folder "EdgeMon.exe"
$menu = Join-Path ([Environment]::GetFolderPath("Programs")) "EdgeMon.lnk"
$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

function Install {
    $p = Start-Process $Setup -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -PassThru -Wait
    Check ($p.ExitCode -eq 0) "the installer finishes (exit $($p.ExitCode))"
}

Install
Check (Test-Path $exe) "installed for this user, at $folder"
Check (Test-Path $menu) "with a Start menu entry"
# The program inside has to be the one for this processor.
$bytes = [IO.File]::ReadAllBytes($exe)
$machine = [BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 0x3C) + 4)
$wanted = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { 0xAA64 } else { 0x8664 }
Check ($machine -eq $wanted) ("built for this processor ({0:X4})" -f $machine)

Start-Process $exe
Start-Sleep -Seconds 6
Check ((Running).Count -eq 1) "the installed copy runs"
# As switching on "Start when you log in" does. A new account has no Run key yet.
if (-not (Test-Path $run)) { New-Item $run -Force | Out-Null }
New-ItemProperty $run -Name EdgeMon -Value "`"$exe`"" -Force | Out-Null

Install
Start-Sleep -Seconds 1
Check ((Running).Count -eq 0) "installing over a running copy closes it first"

Start-Process $exe
Start-Sleep -Seconds 4
$uninstall = Get-ChildItem $folder -Filter "unins*.exe" | Select-Object -First 1
Start-Process $uninstall.FullName -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait
# The uninstaller hands over to a copy of itself and returns early.
foreach ($i in 1..30) { if (-not (Test-Path $exe)) { break }; Start-Sleep -Seconds 1 }
Check (-not (Test-Path $exe)) "uninstalling removes the program"
Check ((Running).Count -eq 0) "and closes it"
Check (-not (Test-Path $menu)) "and the Start menu entry"
Check (-not (Get-ItemProperty $run -ErrorAction SilentlyContinue).EdgeMon) "and the start-up entry"

if ($script:Failures.Count) {
    Write-Host "$($script:Failures.Count) checks failed."
    exit 1
}
Write-Host "All checks passed."
