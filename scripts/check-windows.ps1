# Drives a built EdgeMon on a real Windows desktop and checks what happens:
# where the window goes, the room it reserves, the mouse and hotkey, full-screen
# programs, the colour picker, the music controls and what it costs to run.
# Meant for a throwaway test machine: it changes the screen size and scale,
# deletes EdgeMon's settings and clicks and types as a person would.
#
#   pwsh scripts/check-windows.ps1 -Exe path\EdgeMon.exe -Player path\pretend_player.exe -Out shots
param(
    [Parameter(Mandatory)] [string]$Exe,
    [Parameter(Mandatory)] [string]$Player,
    [string]$Out = "shots"
)
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public class Win {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    public class Info {
        public IntPtr Handle; public bool Visible; public string Title;
        public int X, Y, W, H; public long Style, ExStyle;
        public override string ToString() {
            return string.Format("{0}x{1} at {2},{3} style {4:X8} ex {5:X8} visible {6}", W, H, X, Y, Style, ExStyle, Visible);
        }
    }
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint param, ref RECT rect, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();

    public static List<Info> Windows(int process) {
        var found = new List<Info>();
        EnumWindows((window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner != process) return true;
            RECT r; GetWindowRect(window, out r);
            var title = new StringBuilder(128); GetWindowText(window, title, 128);
            found.Add(new Info {
                Handle = window, Visible = IsWindowVisible(window), Title = title.ToString(),
                X = r.Left, Y = r.Top, W = r.Right - r.Left, H = r.Bottom - r.Top,
                Style = GetWindowLongPtr(window, -16).ToInt64() & 0xFFFFFFFFL,
                ExStyle = GetWindowLongPtr(window, -20).ToInt64() & 0xFFFFFFFFL });
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static int ForegroundProcess() {
        uint owner; GetWindowThreadProcessId(GetForegroundWindow(), out owner); return (int)owner;
    }
    public static RECT WorkArea() { var r = new RECT(); SystemParametersInfo(0x30, 0, ref r, 0); return r; }
    public static void Down() { mouse_event(2, 0, 0, 0, UIntPtr.Zero); }
    public static void Up() { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
    public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 0, 0, 0, UIntPtr.Zero); }
    public static void Key(byte key, bool down) { keybd_event(key, 0, down ? 0u : 2u, UIntPtr.Zero); }

    // The screen's scale, changed the way the Settings app does it.
    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint paths, IntPtr pathList, ref uint modes, IntPtr modeList, IntPtr topology);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(IntPtr request);
    [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(IntPtr request);
    static IntPtr Request(int type, int size) {
        uint paths, modes;
        GetDisplayConfigBufferSizes(2, out paths, out modes);
        IntPtr pathList = Marshal.AllocHGlobal((int)paths * 72), modeList = Marshal.AllocHGlobal((int)modes * 64);
        QueryDisplayConfig(2, ref paths, pathList, ref modes, modeList, IntPtr.Zero);
        IntPtr request = Marshal.AllocHGlobal(size);
        Marshal.WriteInt32(request, 0, type);
        Marshal.WriteInt32(request, 4, size);
        Marshal.WriteInt64(request, 8, Marshal.ReadInt64(pathList, 0));
        Marshal.WriteInt32(request, 16, Marshal.ReadInt32(pathList, 8));
        return request;
    }
    // Steps relative to the recommended scale: minimum, current, maximum.
    public static int[] Scales() {
        IntPtr get = Request(-3, 32);
        if (DisplayConfigGetDeviceInfo(get) != 0) return null;
        return new[] { Marshal.ReadInt32(get, 20), Marshal.ReadInt32(get, 24), Marshal.ReadInt32(get, 28) };
    }
    public static bool SetScale(int step) {
        IntPtr set = Request(-4, 24);
        Marshal.WriteInt32(set, 20, step);
        return DisplayConfigSetDeviceInfo(set) == 0;
    }
}
'@
[void][Win]::SetProcessDpiAwarenessContext([IntPtr](-4))

$script:Failures = @()
function Check([bool]$ok, [string]$what) {
    if ($ok) { Write-Host "  ok    $what" }
    else { Write-Host "  FAIL  $what"; $script:Failures += $what }
}
function Section($name) { Write-Host "`n== $name" }

$Exe = (Resolve-Path $Exe).Path
$Player = (Resolve-Path $Player).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$Settings = Join-Path $env:APPDATA "edgemon\native.json"
$script:App = $null

function Shot($name) {
    $w = [Win]::GetSystemMetrics(0); $h = [Win]::GetSystemMetrics(1)
    $picture = New-Object System.Drawing.Bitmap $w, $h
    $drawing = [System.Drawing.Graphics]::FromImage($picture)
    try { $drawing.CopyFromScreen(0, 0, 0, 0, $picture.Size) } catch { Write-Host "  no picture: $_" }
    $picture.Save((Join-Path $Out "$name.png"))
    $drawing.Dispose(); $picture.Dispose()
}
function Screen-Size { , @([Win]::GetSystemMetrics(0), [Win]::GetSystemMetrics(1)) }
function Area { $r = [Win]::WorkArea(); , @($r.Left, $r.Top, $r.Right, $r.Bottom) }
# The window library keeps a see-through helper of its own (0x20 is "clicks
# pass through"), which is not one of EdgeMon's windows.
function Shown { @([Win]::Windows($script:App.Id) | Where-Object { $_.Visible -and $_.W -gt 1 -and $_.H -gt 1 -and ($_.ExStyle -band 0x20) -eq 0 }) }
# Another program's window for EdgeMon to meet. A process started hidden has its
# first window hidden too, so one is opened and dropped before the real one.
function Start-Window($title, $setup) {
    $code = 'Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; ' +
        '$d = New-Object Windows.Forms.Form; $d.ShowInTaskbar = $false; $d.Show(); $d.Close(); ' +
        "`$f = New-Object Windows.Forms.Form; `$f.Text = '$title'; $setup; [Windows.Forms.Application]::Run(`$f)"
    $p = Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile", "-EncodedCommand", ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))
    $there = Wait-Until { @([Win]::Windows($p.Id) | Where-Object { $_.Title -eq $title -and $_.Visible }).Count -gt 0 } 20
    Check $there "a test window '$title' opens"
    Start-Sleep -Seconds 2
    $p
}
function Setting($name) { (Get-Content $Settings -Raw | ConvertFrom-Json).$name }
# Commands go to the running copy. Piping makes the shell wait for them.
function Tell { & $Exe @args 2>&1 | Out-String | Write-Host -NoNewline }
function Wait-Until([scriptblock]$test, [int]$seconds = 10) {
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        if (& $test) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}
function Start-App {
    $extra = $args
    $options = @{ FilePath = $Exe; PassThru = $true
        RedirectStandardOutput = (Join-Path $Out "app.log"); RedirectStandardError = (Join-Path $Out "app.err") }
    if ($extra.Count) { $options.ArgumentList = $extra }
    $script:App = Start-Process @options
    Check (Wait-Until { (Shown).Count -ge 1 } 20) "the strip appears"
    Start-Sleep -Seconds 2
}
function Stop-App {
    Tell --quit
    if (-not (Wait-Until { $script:App.HasExited } 10)) {
        Check $false "--quit ends the program"
        Stop-Process -Id $script:App.Id -Force
    }
}
# The strip is the window lying along an edge.
function Strip { Shown | Sort-Object { $_.W * $_.H } -Descending | Select-Object -First 1 }
function Click([int]$x, [int]$y) {
    [Win]::Move($x, $y); Start-Sleep -Milliseconds 150
    [Win]::Down(); Start-Sleep -Milliseconds 60; [Win]::Up(); Start-Sleep -Milliseconds 500
}
function Hotkey([byte[]]$keys) {
    foreach ($k in $keys) { [Win]::Key($k, $true); Start-Sleep -Milliseconds 30 }
    [array]::Reverse($keys)
    foreach ($k in $keys) { [Win]::Key($k, $false) }
    Start-Sleep -Milliseconds 800
}
# A new Windows 11 machine opens its Start menu when it feels like it, over
# whatever is being tried.
function Front { (Get-Process -Id ([Win]::ForegroundProcess()) -ErrorAction SilentlyContinue).ProcessName }
function Close-Start {
    foreach ($try in 1..3) {
        if ((Front) -notin "StartMenuExperienceHost", "SearchHost") { return }
        Write-Host "  closing the Start menu"
        Hotkey 0x1B
    }
}
# Is the strip where docking to this edge should put it, `thick` pixels wide?
function Check-Docked($edge, [int]$thick, $area, [string]$what) {
    $s = Strip
    if (-not $s) { Check $false "$what - there is a strip"; return }
    $l, $t, $r, $b = $area
    $want = switch ($edge) {
        "left"   { @($l, $t, $thick, ($b - $t)) }
        "right"  { @(($r - $thick), $t, $thick, ($b - $t)) }
        "top"    { @($l, $t, ($r - $l), $thick) }
        "bottom" { @($l, ($b - $thick), ($r - $l), $thick) }
    }
    $got = @($s.X, $s.Y, $s.W, $s.H)
    Check (($got -join ",") -eq ($want -join ",")) "$what - strip at $($want -join ',') (found $($got -join ','))"
}

Section "The machine"
Get-CimInstance Win32_OperatingSystem | ForEach-Object { Write-Host "$($_.Caption) $($_.Version) $($_.OSArchitecture)" }
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) {
    Write-Host "No desktop shell running; starting one."
    Start-Process explorer.exe; Start-Sleep -Seconds 8
}
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force | Out-Null } catch { Write-Host "Screen size not changed: $_" }
Start-Sleep -Seconds 3
$size = Screen-Size
$scales = [Win]::Scales()
Write-Host "Screen $($size -join 'x'), usable $((Area) -join ','), scale steps $($scales -join ' ')"
# A new Windows 11 machine may show its first-run questions over the whole
# screen, also again after the shell restarts; close them so there is a desktop
# to test on.
function Close-Setup {
    foreach ($name in "WWAHost", "CloudExperienceHostBroker", "UserOOBEBroker", "msoobe") {
        Get-Process -Name $name -ErrorAction SilentlyContinue | ForEach-Object {
            Write-Host "Closing $($_.ProcessName)"; Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
        }
    }
}
Close-Setup
# Close anything the machine opened by itself.
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 2
Remove-Item -Recurse -Force (Join-Path $env:APPDATA "edgemon") -ErrorAction SilentlyContinue
$free = Area

Section "Readings"
& $Exe --sensors 2>&1 | Out-String | Tee-Object -FilePath (Join-Path $Out "sensors.txt") | Write-Host
& $Exe --report --quiet 2>&1 | Out-String | Write-Host
$report = Join-Path ([Environment]::GetFolderPath("Desktop")) "EdgeMon-report.txt"
Check (Test-Path $report) "a problem report lands on the desktop"
if (Test-Path $report) { Copy-Item $report $Out }

Section "First start"
Start-App
$s = Strip
Write-Host "  $s"
Check ((Shown).Count -eq 1) "one window"
Check (($s.ExStyle -band 0x80) -ne 0) "kept off the taskbar (tool window)"
Check (($s.ExStyle -band 0x8) -ne 0) "stays on top"
Check (($s.ExStyle -band 0x08000000) -ne 0) "never takes the keyboard"
Check (($s.Style -band 0x00C00000) -ne 0x00C00000) "no title bar"
Check-Docked "right" 96 $free "docked right"
Check ([Win]::GetForegroundWindow() -ne $s.Handle) "did not take focus"
Shot "01-first-start"

Section "Reserving room"
Tell --reserve
[void](Wait-Until { (Area)[2] -ne $free[2] } 8)
Start-Sleep -Seconds 1
$now = Area
Check (($now[2]) -eq ($free[2] - 96)) "usable area gives up 96 pixels on the right (now $($now -join ','))"
Check-Docked "right" 96 $free "the strip stays at the screen's edge"
foreach ($edge in "left", "top", "right", "bottom") {
    Tell --dock $edge
    Start-Sleep -Seconds 2
    $now = Area
    $want = @($free[0], $free[1], $free[2], $free[3])
    switch ($edge) {
        "left" { $want[0] += 96 } "top" { $want[1] += 96 } "right" { $want[2] -= 96 } "bottom" { $want[3] -= 96 }
    }
    Check (($now -join ",") -eq ($want -join ",")) "reserved $edge - usable $($want -join ',') (found $($now -join ','))"
    Check-Docked $edge 96 $free "reserved $edge"
    # A maximised window keeps clear of it.
    $max = Start-Window "EdgeMon-max" '$f.BackColor = "DimGray"; $f.WindowState = "Maximized"'
    $m = [Win]::Windows($max.Id) | Where-Object { $_.Title -eq "EdgeMon-max" } | Select-Object -First 1
    $st = Strip
    $overlap = $m -and $st -and ($m.X + 12 -lt $st.X + $st.W) -and ($st.X + 12 -lt $m.X + $m.W) -and ($m.Y + 12 -lt $st.Y + $st.H) -and ($st.Y + 12 -lt $m.Y + $m.H)
    Check ($m -and -not $overlap) "a maximised window stays beside the $edge strip ($m)"
    Shot "02-reserved-$edge"
    Stop-Process -Id $max.Id -Force
}

Section "Hide and show"
Tell --dock right
Start-Sleep -Seconds 2
Tell --hide
Check (Wait-Until { (Shown).Count -eq 0 } 8) "--hide removes the strip"
Start-Sleep -Seconds 1
Check (((Area) -join ",") -eq ($free -join ",")) "and gives its room back"
Tell --show
Check (Wait-Until { (Shown).Count -eq 1 } 8) "--show brings it back"
Start-Sleep -Seconds 2
Check ((Area)[2] -eq ($free[2] - 96)) "with its room"
Check-Docked "right" 96 $free "after showing"
Hotkey 0x11, 0x12, 0x45
Check (Wait-Until { (Shown).Count -eq 0 } 8) "Ctrl+Alt+E hides it"
Start-Sleep -Seconds 1
Hotkey 0x11, 0x12, 0x45
Check (Wait-Until { (Shown).Count -eq 1 } 8) "Ctrl+Alt+E shows it"
Start-Sleep -Seconds 2
Tell --toggle
Check (Wait-Until { (Shown).Count -eq 0 } 8) "--toggle hides it"
Start-Sleep -Seconds 1
Tell
Check (Wait-Until { (Shown).Count -eq 1 } 8) "starting EdgeMon again shows the running one"
Check (@(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($Exe))).Count -eq 1) "and leaves one copy running"
Start-Sleep -Seconds 2
Tell --reserve
Start-Sleep -Seconds 2
Check (((Area) -join ",") -eq ($free -join ",")) "reserving off gives the room back"

Section "Full-screen programs"
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 1
Close-Start
$full = Start-Window "EdgeMon-full" '$f.FormBorderStyle = "None"; $f.BackColor = "Black"; $f.StartPosition = "Manual"; $f.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds'
Close-Start
Click ([int]($size[0] / 3)) ([int]($size[1] / 2))
Close-Start
Write-Host "  in front: $(Front)"
Check (Wait-Until { (Shown).Count -eq 0 } 8) "the strip stands aside"
Shot "03-full-screen"
Stop-Process -Id $full.Id -Force
Check (Wait-Until { (Shown).Count -eq 1 } 8) "and comes back"
Start-Sleep -Seconds 2
Check-Docked "right" 96 $free "after full screen"

Section "Mouse"
$s = Strip
$mid = $s.X + 48
$before = Setting "clock_12h"
Click $mid ($s.Y + 24)
Start-Sleep -Seconds 1
Check ((Setting "clock_12h") -ne $before) "a click on the clock changes its hours"
Check ([Win]::GetForegroundWindow() -ne $s.Handle) "clicking did not take focus"
# Press and hold the clock, then carry it down.
$order = (Setting "cards") -join ","
[Win]::Move($mid, $s.Y + 24); Start-Sleep -Milliseconds 200
[Win]::Down(); Start-Sleep -Milliseconds 700
foreach ($step in 1..20) { [Win]::Move($mid, $s.Y + 24 + 10 * $step); Start-Sleep -Milliseconds 30 }
Shot "04-dragging"
Start-Sleep -Milliseconds 300
[Win]::Up(); Start-Sleep -Seconds 2
$after = (Setting "cards") -join ","
Check ($after -ne $order) "dragging a card moves it ($after)"
# The menu button, then the page buttons stacked above it.
$bottom = $s.Y + $s.H
Click $mid ($bottom - 17)
Start-Sleep -Seconds 1
Shot "05-menu-buttons"
Click $mid ($bottom - 137)
Check (Wait-Until { (Shown).Count -eq 2 } 8) "a page button opens its page"
Start-Sleep -Seconds 2
Shot "06-page-by-click"
Click $mid ($bottom - 17)
Check (Wait-Until { (Shown).Count -eq 1 } 8) "the menu button closes the menu"

Section "Menu pages"
foreach ($page in "cards", "themes", "position", "settings") {
    Tell --page $page
    Check (Wait-Until { (Shown).Count -eq 2 } 8) "the $page page opens"
    Start-Sleep -Seconds 2
    $panel = Shown | Where-Object { $_.W -gt 200 } | Select-Object -First 1
    $st = Strip
    Write-Host "  page $panel"
    Check ($panel -and $panel.X -ge 0 -and $panel.Y -ge 0 -and ($panel.X + $panel.W) -le ($size[0] - 96) -and ($panel.Y + $panel.H) -le $size[1]) "it is on screen, beside the strip"
    Shot "07-page-$page"
    if ($page -eq "settings" -and $panel) {
        $run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
        Close-Start
        Click ($panel.X + $panel.W - 40) ($panel.Y + 32)
        Start-Sleep -Seconds 1
        $entry = (Get-ItemProperty $run -ErrorAction SilentlyContinue).EdgeMon
        Write-Host "  start-up entry: $entry"
        Shot "08-startup-on"
        Check ([bool]$entry) "switching on start at log in adds the start-up entry"
        Close-Start
        Click ($panel.X + $panel.W - 40) ($panel.Y + 32)
        Check (Wait-Until { -not (Get-ItemProperty $run -ErrorAction SilentlyContinue).EdgeMon } 5) "switching it off removes it"
        Shot "08-startup-off"
    }
    if ($page -eq "settings" -and $panel) {
        # Choosing another key: press Change, then the new keys.
        Close-Start
        Click ($panel.X + 160) ($panel.Y + 122)
        Start-Sleep -Seconds 1
        Shot "08-waiting-for-keys"
        Hotkey 0x11, 0x10, 0x4B
        $key = Setting "hotkey"
        Check ($key -match "KeyK") "a new show and hide key is taken from the keyboard ($key)"
        Shot "08-new-key"
        Hotkey 0x11, 0x10, 0x4B
        Check (Wait-Until { (Shown).Count -eq 0 } 8) "Ctrl+Shift+K now hides the strip"
        Start-Sleep -Seconds 1
        Hotkey 0x11, 0x10, 0x4B
        Check (Wait-Until { (Shown).Count -eq 1 } 8) "and shows it"
        Start-Sleep -Seconds 2
        # Back to the usual key, then leave the page with Escape.
        Tell --page settings
        Start-Sleep -Seconds 2
        $panel = Shown | Where-Object { $_.W -gt 200 } | Select-Object -First 1
        Close-Start
        Shot "08-new-key-page"
        Click ($panel.X + 160) ($panel.Y + 157)
        Start-Sleep -Seconds 1
        Check (-not (Setting "hotkey")) "the usual key can be had back"
        Hotkey 0x1B
        Check (Wait-Until { (Shown).Count -eq 1 } 8) "Escape closes the menu"
    } else {
        Tell --page $page
        Check (Wait-Until { (Shown).Count -eq 1 } 8) "and closes"
    }
}
Tell --menu
Start-Sleep -Seconds 1

Section "Thickness, themes and floating"
foreach ($t in 1..4) {
    Tell --size
    Start-Sleep -Seconds 2
    $s = Strip
    Write-Host "  $s"
    Shot "09-thickness-$($s.W)"
}
Tell --size
Start-Sleep -Seconds 2
Check ((Strip).W -eq 96) "the sizes come round to 96"
foreach ($n in 1..4) { Tell --theme; Start-Sleep -Seconds 1; Shot "10-theme-$(Setting 'theme')" }
Tell --pin
Start-Sleep -Seconds 3
$s = Strip
Write-Host "  $s"
Check (($s.Style -band 0x00C00000) -eq 0x00C00000) "floating has a title bar"
Check (($s.ExStyle -band 0x8) -eq 0) "and is not held on top"
Check (((Area) -join ",") -eq ($free -join ",")) "and reserves nothing"
Shot "11-floating"
Tell --pin
Start-Sleep -Seconds 3
Check-Docked "right" 96 $free "docked again"

Section "Colour picker"
$swatch = Start-Window "EdgeMon-colour" '$f.FormBorderStyle = "None"; $f.BackColor = [Drawing.Color]::FromArgb(51, 102, 204); $f.StartPosition = "Manual"; $f.Bounds = New-Object Drawing.Rectangle 300, 300, 300, 300; $f.TopMost = $true'
Stop-App
Start-App
Tell --pick main
Check (Wait-Until { @(Shown | Where-Object { $_.W -ge $size[0] }).Count -eq 1 } 8) "the picker covers the screen"
Start-Sleep -Seconds 1
Shot "12a-picking"
Check (@(Shown | Where-Object { $_.W -ge $size[0] }).Count -eq 1) "the picker is still there"
Click 450 450
Check (Wait-Until { @(Shown | Where-Object { $_.W -ge $size[0] }).Count -eq 0 } 8) "and goes after a click"
Start-Sleep -Seconds 1
$picked = Setting "wallpaper_main"
Check ($picked -eq "#3366cc") "the colour clicked is the colour kept ($picked)"
Stop-Process -Id $swatch.Id -Force
Tell --pick second
Start-Sleep -Seconds 2
Hotkey 0x1B
Check (Wait-Until { @(Shown | Where-Object { $_.W -ge $size[0] }).Count -eq 0 } 8) "Escape dismisses the picker"
Shot "12-wallpaper-theme"

Section "Screen scale"
if ($scales -and $scales[2] -ge $scales[1] + 2) {
    Check ([Win]::SetScale($scales[1] + 2)) "scale raised two steps"
    Start-Sleep -Seconds 6
    $free150 = Area
    $s = Strip
    Write-Host "  $s, usable $($free150 -join ',')"
    Check-Docked "right" 144 $free150 "the strip follows the new scale"
    Shot "13-scale-150"
    Tell --menu
    Start-Sleep -Seconds 1
    Tell --page themes
    Start-Sleep -Seconds 3
    Shot "14-scale-150-themes"
    Tell --menu
    Start-Sleep -Seconds 1
    [void][Win]::SetScale($scales[1])
    Start-Sleep -Seconds 6
    $free = Area
    Check-Docked "right" 96 $free "and back"
} else {
    Write-Host "  This screen offers no larger scale; not checked."
}

Section "Music"
Stop-App
& $Player check 2>&1 | Out-String | Tee-Object -FilePath (Join-Path $Out "music-check.txt") | Write-Host
Check ($LASTEXITCODE -eq 0) "the card's reader sees a player, its cover, and presses its buttons"
Remove-Item -Recurse -Force (Join-Path $env:APPDATA "edgemon") -ErrorAction SilentlyContinue
$presses = Join-Path $Out "player.log"
$playing = Start-Process $Player -PassThru -WindowStyle Hidden -RedirectStandardOutput $presses
Start-Sleep -Seconds 3
Start-App
Start-Sleep -Seconds 4
Shot "15-music"
Stop-App
Stop-Process -Id $playing.Id -Force

Section "Cost while running"
Start-App
Start-Sleep -Seconds 10
$cores = [Environment]::ProcessorCount
function Cost($label, $seconds) {
    $p = Get-Process -Id $script:App.Id
    $cpu = $p.TotalProcessorTime.TotalSeconds; $began = Get-Date
    Start-Sleep -Seconds $seconds
    $p.Refresh()
    $share = 100 * ($p.TotalProcessorTime.TotalSeconds - $cpu) / ((Get-Date) - $began).TotalSeconds / $cores
    $ws = $p.WorkingSet64 / 1MB; $private = $p.PrivateMemorySize64 / 1MB
    Write-Host ("  {0}: CPU {1:N2} % of {2} cores, working set {3:N1} MB, private {4:N1} MB, {5} threads" -f $label, $share, $cores, $ws, $private, $p.Threads.Count)
    Add-Content (Join-Path $Out "cost.txt") ("{0}: CPU {1:N2} %, working set {2:N1} MB, private {3:N1} MB, {4} cores" -f $label, $share, $ws, $private, $cores)
    # Moving graphs are not idling; a slow virtual machine pays more for them.
    $limit = if ($label -like "*graphs") { 2.0 } else { 1.0 }
    Check ($share -lt $limit) "$label under $limit % of the processor"
    Check ($ws -lt 150) "$label under 150 MB"
}
Cost "showing" 60
Tell --graph cpu
Tell --graph ram
Tell --graph network
Start-Sleep -Seconds 5
Shot "16-graphs"
Cost "showing three graphs" 45
Tell --hide
Start-Sleep -Seconds 3
Cost "hidden" 30
Tell --show
Start-Sleep -Seconds 3

Section "The desktop shell restarting"
Tell --reserve
Start-Sleep -Seconds 3
Check ((Area)[2] -eq ($free[2] - 96)) "room is held"
Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 5
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
Start-Sleep -Seconds 5
Close-Setup
Check (Wait-Until { (Area)[2] -eq ($free[2] - 96) } 30) "room is held again after it restarts (usable $((Area) -join ','))"
Start-Sleep -Seconds 2
Check-Docked "right" 96 $free "still docked"
Shot "17-after-shell-restart"

Section "Killed while holding room"
Check ((Area)[2] -eq ($free[2] - 96)) "room is held"
Stop-Process -Id $script:App.Id -Force
Start-Sleep -Seconds 4
Write-Host "  usable after a forced end: $((Area) -join ',')"
Start-App
Start-Sleep -Seconds 2
Check ((Area)[2] -eq ($free[2] - 96)) "starting again holds one strip's room, not two"
Check-Docked "right" 96 $free "and docks at the edge"
Stop-App
Start-Sleep -Seconds 3
Check (((Area) -join ",") -eq ($free -join ",")) "quitting gives the room back"

Section "Started from the desktop, and without administrator rights"
Remove-Item (Join-Path $env:APPDATA "edgemon\log.txt") -ErrorAction SilentlyContinue
# As a double click does: Explorer starts it, with no console behind it.
Start-Process explorer.exe -ArgumentList "`"$Exe`""
$name = [IO.Path]::GetFileNameWithoutExtension($Exe)
Check (Wait-Until { @(Get-Process -Name $name -ErrorAction SilentlyContinue).Count -eq 1 } 15) "it starts"
$script:App = Get-Process -Name $name
Check (Wait-Until { (Shown).Count -eq 1 } 15) "and shows the strip"
Start-Sleep -Seconds 2
$log = Get-Content (Join-Path $env:APPDATA "edgemon\log.txt") -Raw -ErrorAction SilentlyContinue
Write-Host $log
Check ([bool]("$log" -match "hotkey")) "and writes its log beside the settings"
Copy-Item (Join-Path $env:APPDATA "edgemon\log.txt") $Out -ErrorAction SilentlyContinue
Stop-App
$public = "C:\Users\Public\edgemon-check"
New-Item -ItemType Directory -Force $public | Out-Null
Copy-Item $Exe (Join-Path $public "EdgeMon.exe")
icacls $public /grant "*S-1-5-32-545:(OI)(CI)M" | Out-Null
Set-Content (Join-Path $public "run.cmd") "`"$public\EdgeMon.exe`" --sensors > `"$public\plain.txt`" 2>&1`r`necho done > `"$public\done.txt`""
runas /trustlevel:0x20000 "$public\run.cmd" | Write-Host
$ran = Wait-Until { Test-Path "$public\done.txt" } 45
$plain = "$(Get-Content "$public\plain.txt" -Raw -ErrorAction SilentlyContinue)"
if ($ran) { Check ([bool]($plain -match "clock_mhz")) "readings work without administrator rights" }
else { Write-Host "  This machine would not start a program with fewer rights; not checked." }
Set-Content (Join-Path $Out "sensors-plain-user.txt") "$plain"

Section "Result"
if ($script:Failures.Count) {
    Write-Host "$($script:Failures.Count) checks failed:"
    $script:Failures | ForEach-Object { Write-Host "  - $_" }
    exit 1
}
Write-Host "All checks passed."
