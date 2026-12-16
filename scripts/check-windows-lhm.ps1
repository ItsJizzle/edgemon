# Runs a real copy of LibreHardwareMonitor with its web server on, as the README
# tells people to, and checks EdgeMon can read from it. A virtual machine has no
# temperature sensors, so this shows the connection and the format, no more.
# For a throwaway test machine.
param(
    [Parameter(Mandatory)] [string]$Exe,
    [string]$Out = "shots"
)
$ErrorActionPreference = "Stop"
$version = "v0.9.6"
$wanted = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001"

$Exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$folder = Join-Path $env:RUNNER_TEMP "lhm"
$zip = Join-Path $env:RUNNER_TEMP "lhm.zip"
Invoke-WebRequest "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/$version/LibreHardwareMonitor.zip" -OutFile $zip
$got = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
if ($got -ne $wanted) { throw "The download is not the expected file: $got" }
Expand-Archive $zip $folder -Force

Set-Content (Join-Path $folder "LibreHardwareMonitor.config") @'
<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <appSettings>
    <add key="runWebServerMenuItem" value="true" />
    <add key="listenerPort" value="8085" />
    <add key="startMinMenuItem" value="true" />
    <add key="minTrayMenuItem" value="true" />
  </appSettings>
</configuration>
'@
$lhm = Start-Process (Join-Path $folder "LibreHardwareMonitor.exe") -PassThru -WorkingDirectory $folder
$data = $null
foreach ($i in 1..60) {
    try { $data = (Invoke-WebRequest "http://127.0.0.1:8085/data.json" -TimeoutSec 3).Content; break }
    catch { Start-Sleep -Seconds 1 }
}
if (-not $data) { Write-Host "LibreHardwareMonitor's web server did not answer."; exit 1 }
Set-Content (Join-Path $Out "lhm-data.json") $data
$types = [regex]::Matches($data, '"Type"\s*:\s*"(\w+)"') | ForEach-Object { $_.Groups[1].Value } | Group-Object
Write-Host "It answers with $($data.Length) characters. Sensors: $(($types | ForEach-Object { "$($_.Name) $($_.Count)" }) -join ', ')"
$readings = & $Exe --sensors 2>&1 | Out-String
Set-Content (Join-Path $Out "sensors-with-lhm.txt") $readings
Write-Host $readings
Stop-Process -Id $lhm.Id -Force
if ($readings -notmatch "clock_mhz") { Write-Host "No readings came back."; exit 1 }
Write-Host "EdgeMon read its sensors with LibreHardwareMonitor running."
