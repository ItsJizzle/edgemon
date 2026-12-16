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
# Its first question is whether to install a driver for reading the processor.
# The test says no: there is nothing here for it to read.
Add-Type -AssemblyName System.Windows.Forms
$shell = New-Object -ComObject WScript.Shell
$data = $null
foreach ($i in 1..30) {
    try { $data = (Invoke-WebRequest "http://127.0.0.1:8085/data.json" -TimeoutSec 3).Content; break }
    catch { Start-Sleep -Seconds 1 }
    $lhm.Refresh()
    if ($i % 4 -eq 0 -and $shell.AppActivate($lhm.Id)) {
        Start-Sleep -Milliseconds 500
        [Windows.Forms.SendKeys]::SendWait("{ESC}")
    }
}
# What it is showing, which for a first start may be a question.
function Shot($name) {
    Add-Type -AssemblyName System.Drawing; Add-Type -AssemblyName System.Windows.Forms
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $drawing = [System.Drawing.Graphics]::FromImage($picture)
    $drawing.CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save((Join-Path (Resolve-Path $Out).Path "$name.png"))
    $drawing.Dispose(); $picture.Dispose()
}
Start-Sleep -Seconds 2
Shot "18-lhm"
if (-not $data) {
    Write-Host "LibreHardwareMonitor's web server did not answer."
    $lhm.Refresh()
    Write-Host "running $(-not $lhm.HasExited), window '$($lhm.MainWindowTitle)'"
    Get-Content (Join-Path $folder "LibreHardwareMonitor.config") -ErrorAction SilentlyContinue | Write-Host
    netsh http show servicestate view=requestq | Select-String "8085" | Write-Host
    exit 1
}
Set-Content (Join-Path $Out "lhm-data.json") $data
$types = [regex]::Matches($data, '"Type"\s*:\s*"(\w+)"') | ForEach-Object { $_.Groups[1].Value } | Group-Object
Write-Host "It answers with $($data.Length) characters. Sensors: $(($types | ForEach-Object { "$($_.Name) $($_.Count)" }) -join ', ')"
$readings = & $Exe --sensors 2>&1 | Out-String
Set-Content (Join-Path $Out "sensors-with-lhm.txt") $readings
Write-Host $readings
Stop-Process -Id $lhm.Id -Force
if ($readings -notmatch "clock_mhz") { Write-Host "No readings came back."; exit 1 }
Write-Host "EdgeMon read its sensors with LibreHardwareMonitor running."
