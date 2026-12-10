# Run against the installed native build from an interactive Windows desktop.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet("Startup", "Model")][string]$Mode,
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Installer
)
$ErrorActionPreference = "Stop"
$exePath = (Resolve-Path -LiteralPath $Executable).Path
$setupFile = Get-Item -LiteralPath $Installer

Add-Type -AssemblyName System.Windows.Forms
if (-not ('MantisProbe' -as [type])) {
Add-Type -ReferencedAssemblies System.Drawing.dll -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;

public static class MantisProbe {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point p);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] private static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    private static readonly Bitmap bitmap = new Bitmap(24,24);
    private static readonly Graphics graphics = Graphics.FromImage(bitmap);

    public static void Click(Point p) {
        if (!SetCursorPos(p.X,p.Y)) throw new Exception("Cannot move test pointer");
        mouse_event(2,0,0,0,UIntPtr.Zero);
        mouse_event(4,0,0,0,UIntPtr.Zero);
    }
    public static uint Region(Point p) {
        graphics.CopyFromScreen(p.X-12,p.Y-12,0,0,bitmap.Size);
        uint hash = 2166136261;
        for(int y=0;y<24;y++)
            for(int x=0;x<24;x++) hash = unchecked((hash ^ (uint)bitmap.GetPixel(x,y).ToArgb()) * 16777619);
        return hash;
    }
}
'@
}
[void][MantisProbe]::SetProcessDPIAware()

function Start-App { Start-Process -FilePath $exePath -PassThru }
function Active($app) {
    $app.Refresh()
    return !$app.HasExited -and $app.MainWindowHandle -ne [IntPtr]::Zero -and [MantisProbe]::GetForegroundWindow() -eq $app.MainWindowHandle
}
function Mark($app) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 300 -and !$app.HasExited) {
        if (([MantisProbe]::GetAsyncKeyState(0x77) -lt 0) -and (Active $app)) {
            $point = New-Object Drawing.Point
            if (![MantisProbe]::GetCursorPos([ref]$point)) { throw "Cannot locate pointer" }
            while ([MantisProbe]::GetAsyncKeyState(0x77) -lt 0) { Start-Sleep -Milliseconds 10 }
            return $point
        }
        Start-Sleep -Milliseconds 10
    }
    throw "Calibration timed out waiting for F8 in the app"
}
function Close-App($app) {
    if (!$app.HasExited) { [void]$app.CloseMainWindow() }
    if (!$app.WaitForExit(10000)) { throw "Close the test window before retrying" }
}
function Await-Region($app, $point, $target, $timer, $timeoutMs) {
    while ($timer.Elapsed.TotalMilliseconds -lt $timeoutMs) {
        if (!(Active $app)) { throw "Test window lost focus" }
        if ([MantisProbe]::Region($point) -eq $target) { return $timer.Elapsed.TotalMilliseconds }
        [Threading.Thread]::Sleep(1)
    }
    throw "Timed out waiting for the calibrated visible change"
}
function Select-SliderNumber($point) {
    [MantisProbe]::Click($point)
    # Give the editor time to enter text mode before measuring any edits.
    Start-Sleep -Milliseconds 100
    [Windows.Forms.SendKeys]::SendWait("^a")
}
function Set-SliderNumber([string]$value) {
    [Windows.Forms.SendKeys]::SendWait($value)
    [Windows.Forms.SendKeys]::SendWait("{ENTER}")
}

$results = [ordered]@{ mode=$Mode; installer_bytes=$setupFile.Length; installer_sha256=(Get-FileHash -LiteralPath $setupFile.FullName).Hash; executable_sha256=(Get-FileHash -LiteralPath $exePath).Hash }
$passed = $setupFile.Length -le 8MB
if ($Mode -eq "Startup") {
    Write-Host "Calibration: in an empty Model, open Commands with Ctrl+K. Point at fixed lettering in its header and press F8 (avoid the text caret)."
    $app = Start-App
    $marker = Mark $app
    $expected = [MantisProbe]::Region($marker)
    [Windows.Forms.SendKeys]::SendWait("{ESC}")
    Start-Sleep -Milliseconds 350
    if ([MantisProbe]::Region($marker) -eq $expected) { throw "The marker must distinguish the open palette from the editor" }
    if (![MantisProbe]::ScreenToClient($app.MainWindowHandle,[ref]$marker)) { throw "Cannot locate client area" }
    Close-App $app

    $samples = @(for ($i=0; $i -lt 5; $i++) {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $app = Start-App
        while (!(Active $app) -and $timer.Elapsed.TotalMilliseconds -lt 10000) { [Threading.Thread]::Sleep(2) }
        if (!(Active $app)) { throw "The installed app did not acquire focus" }
        $pos = $marker
        if (![MantisProbe]::ClientToScreen($app.MainWindowHandle,[ref]$pos)) { throw "Cannot locate marker" }
        if ([MantisProbe]::Region($pos) -eq $expected) { throw "Palette was already open or marker is ambiguous" }
        # A visible native window can precede the first editable frame. The
        # Commands shortcut opens idempotently, so retry until it is rendered.
        $nextKeyMs = 0
        while ([MantisProbe]::Region($pos) -ne $expected) {
            if ($timer.Elapsed.TotalMilliseconds -gt 10000) { throw "Editor did not respond to Ctrl+K" }
            if (!(Active $app)) { throw "Test window lost focus" }
            if ($timer.Elapsed.TotalMilliseconds -ge $nextKeyMs) {
                [Windows.Forms.SendKeys]::SendWait("^k")
                $nextKeyMs = $timer.Elapsed.TotalMilliseconds + 75
            }
            [Threading.Thread]::Sleep(1)
        }
        $timer.Elapsed.TotalMilliseconds
        Close-App $app
    })
    $results.startup_ms = $samples
    $passed = $passed -and (($samples | Measure-Object -Maximum).Maximum -le 2000)
} else {
    Write-Host "Use a disposable 40-floor, 100-bay Model. Zoom in until the bay lines separate, then leave the camera fixed. Point at the numeric value next to Bays and press F8. Then point at an interior bay line that moves between 99 and 100 and press F8."
    $app = Start-App
    $number = Mark $app
    $marker = Mark $app
    $values = @('99', '100')
    $targets = @(foreach ($value in $values) {
        if (!(Active $app)) { throw "Test window lost focus" }
        Select-SliderNumber $number
        Set-SliderNumber $value
        Start-Sleep -Milliseconds 500
        [MantisProbe]::Region($marker)
    })
    if ($targets[0] -eq $targets[1]) { throw "Choose a marker that changes between 99 and 100 bays" }
    $ws = @()
    $samples = @(for ($i=0; $i -lt 40; $i++) {
        $state = $i % 2
        Select-SliderNumber $number
        if (!(Active $app) -or [MantisProbe]::Region($marker) -ne $targets[1-$state]) { throw "Viewport or focus changed during measurement" }
        $timer = [Diagnostics.Stopwatch]::StartNew()
        Set-SliderNumber ($values[$state])
        Await-Region $app $marker $targets[$state] $timer 5000
        if ($state -eq 1) {
            $app.Refresh()
            $ws += $app.WorkingSet64
        }
        Start-Sleep -Milliseconds 120
    })
    $results.edit_ms = $samples
    $results.p95_ms = ($samples | Sort-Object)[[int][Math]::Ceiling($samples.Length*0.95)-1]
    $results.working_set_bytes_at_100_bays = $ws
    $passed = $passed -and $results.p95_ms -le 100 -and (($ws | Measure-Object -Maximum).Maximum -le 250MB)
    Close-App $app
}
$results.passed = $passed
$results | ConvertTo-Json -Depth 3
if (!$passed) { exit 1 }
