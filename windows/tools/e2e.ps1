# End-to-end smoke test for the dictation chain (debug build only).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows\tools\e2e.ps1 [-Shots]
#
# 1. writes a config with mock recognition enabled (no ASR credentials needed)
# 2. opens a scratch text box as the "focused application"
# 3. holds the trigger key, then exercises tap-to-lock and Esc-to-cancel
# 4. reads the text box back and asserts what landed there
#
# Only debug builds accept injected keystrokes, which is what lets the trigger key be
# pressed programmatically here. -Shots additionally captures PNGs into windows\tmp; on a
# 4K screen each capture takes seconds, which distorts the timing of the checks, so it is
# off by default.

param([switch]$Shots)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$exe = Join-Path $root "windows\src-tauri\target\debug\tapsay.exe"
$out = Join-Path $root "windows\tmp"
New-Item -ItemType Directory -Force -Path $out | Out-Null

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Dpi {
    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    public static void MakeAware() { SetProcessDpiAwarenessContext(new IntPtr(-4)); }
}
"@
# Without this every coordinate and screenshot below is virtualised: on a 150% display
# Screen.Bounds reports 2560x1440 for a 3840x2160 screen and captures the wrong region.
[Dpi]::MakeAware()

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Native {
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint attach, uint to, bool on);
    public static string ForegroundTitle() {
        var sb = new System.Text.StringBuilder(256);
        GetWindowTextW(GetForegroundWindow(), sb, 256);
        return sb.ToString();
    }
    // Windows refuses to move the foreground away from another process unless the caller
    // owns it. Tapping ALT unlocks that, and joining the foreground thread's input queue
    // covers the rest. Returns whether the window really ended up in the foreground.
    public static bool ForceForeground(IntPtr hwnd) {
        for (int attempt = 0; attempt < 6; attempt++) {
            if (GetForegroundWindow() == hwnd) return true;
            IntPtr fg = GetForegroundWindow();
            uint pid;
            uint fgThread = GetWindowThreadProcessId(fg, out pid);
            uint me = GetCurrentThreadId();
            AttachThreadInput(me, fgThread, true);
            keybd_event(0x12, 0, 0, UIntPtr.Zero);   // ALT down
            SetForegroundWindow(hwnd);
            keybd_event(0x12, 0, 2, UIntPtr.Zero);   // ALT up
            AttachThreadInput(me, fgThread, false);
            System.Threading.Thread.Sleep(180);
        }
        return GetForegroundWindow() == hwnd;
    }
}
"@

function Save-Shot([string]$name) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $path = Join-Path $out $name
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "screenshot: $path"
}

# A full 4K capture takes seconds; the bar is always at the bottom centre of the screen.
function Save-BarShot([string]$name) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $w = [Math]::Min(1600, $bounds.Width)
    $h = 420
    $x = [int](($bounds.Width - $w) / 2)
    $y = [int]($bounds.Height - $h)
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen((New-Object System.Drawing.Point $x, $y), [System.Drawing.Point]::Empty, (New-Object System.Drawing.Size $w, $h))
    $path = Join-Path $out $name
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "screenshot: $path"
}

function Pump([int]$milliseconds) {
    $until = [DateTime]::Now.AddMilliseconds($milliseconds)
    while ([DateTime]::Now -lt $until) {
        [System.Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 25
    }
}

# --- 1. configuration pointed at a local stub recogniser ---------------------
# Run against a throwaway profile: the test rewrites config.json, wipes history and
# generates a new pairing secret, none of which may leak into the real %APPDATA%\TapSay.
$scratchRoot = Join-Path $env:TEMP "tapsay-e2e"
Remove-Item -Recurse -Force $scratchRoot -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $scratchRoot | Out-Null
$env:APPDATA = $scratchRoot

$dataDir = Join-Path $env:APPDATA "TapSay"
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$config = [ordered]@{
    asr                    = [ordered]@{
        provider = "openai"
        doubao   = [ordered]@{ api_key = ""; resource_id = "volc.seedasr.sauc.duration"; endpoint = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async" }
        qwen     = [ordered]@{ api_key = ""; workspace = ""; region = "cn-beijing"; model = "qwen3-asr-flash-realtime"; language = "zh" }
        openai   = [ordered]@{ base_url = "http://localhost:8123/v1"; api_key = ""; model = "whisper-1"; language = "zh" }
    }
    hotkey_vk              = 165          # Right Alt
    trigger_mode           = "hybrid"
    tap_threshold_ms       = 300
    remove_trailing_period = $false
    hotwords               = @("豆包")
    punctuation_to_space   = $false
    autostart              = $false
    mic_device             = ""
    history_limit          = 500
    lan_enabled            = $false
    lan_port               = 47654
    pair_id                = ""
    pair_secret            = ""
    theme                  = "dark"
}
$json = $config | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText(
    (Join-Path $dataDir "config.json"),
    $json,
    (New-Object System.Text.UTF8Encoding($false))
)
Remove-Item (Join-Path $dataDir "history.json") -ErrorAction SilentlyContinue

# The stub answers every transcription request with a fixed sentence.
$stub = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList @(
    "-NoProfile", "-ExecutionPolicy", "Bypass",
    "-File", (Join-Path $PSScriptRoot "stub_asr.ps1")
)
Start-Sleep -Milliseconds 800

# --- 2. start the app, then a scratch text box as the target -----------------
Get-Process tapsay -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400
$app = Start-Process -FilePath $exe -PassThru
Pump 3000
if ($app.HasExited) { throw "tapsay exited with code $($app.ExitCode)" }

$form = New-Object System.Windows.Forms.Form
$form.Text = "TapSay typing target"
$form.Width = 900
$form.Height = 240
$form.StartPosition = "CenterScreen"
$box = New-Object System.Windows.Forms.TextBox
$box.Multiline = $true
$box.Dock = "Fill"
$box.Font = New-Object System.Drawing.Font("Microsoft YaHei UI", 14)
$form.Controls.Add($box)
$form.Show()
$form.TopMost = $true
Pump 300
if (-not [Native]::ForceForeground($form.Handle)) {
    throw "could not take the foreground; refusing to type into an unknown window"
}
$box.Focus()
Pump 900
Write-Host "foreground before dictation: '$([Native]::ForegroundTitle())'"

# --- 3. hold the trigger, optionally screenshot, release --------------------
Write-Host "pressing Right Alt (hold 1.2 s)"
[Native]::keybd_event(0xA5, 0, 0, [UIntPtr]::Zero)
Pump 1200
if ($Shots) { Save-BarShot "during-recording.png" }
[Native]::keybd_event(0xA5, 0, 2, [UIntPtr]::Zero)

Pump 2800
if ($Shots) { Save-Shot "after-typing.png" }
Write-Host "foreground after dictation: '$([Native]::ForegroundTitle())'"

$typed = $box.Text
Write-Host "--- text box contents ---"
Write-Host $typed
Write-Host "--- length: $($typed.Length) ---"

# --- 4. toggle mode: quick tap starts, next tap stops -----------------------
$before = $box.Text.Length
Write-Host "toggle: tap, wait, tap"
[Native]::keybd_event(0xA5, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 120
[Native]::keybd_event(0xA5, 0, 2, [UIntPtr]::Zero)
Pump 900
if ($Shots) { Save-BarShot "toggle-recording.png" }
[Native]::keybd_event(0xA5, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 80
[Native]::keybd_event(0xA5, 0, 2, [UIntPtr]::Zero)
Pump 2200
$afterToggle = $box.Text.Length
Write-Host "toggle added $($afterToggle - $before) chars"

# --- 5. Esc cancels ---------------------------------------------------------
$beforeCancel = $box.Text.Length
Write-Host "escape: hold then Esc"
[Native]::keybd_event(0xA5, 0, 0, [UIntPtr]::Zero)
Pump 700
[Native]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[Native]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 120
[Native]::keybd_event(0xA5, 0, 2, [UIntPtr]::Zero)
Pump 1600
$afterCancel = $box.Text.Length
Write-Host "cancel added $($afterCancel - $beforeCancel) chars"
if ($Shots) { Save-BarShot "after-cancel.png" }

# --- 6. verdict -------------------------------------------------------------
$ok = ($typed.Length -gt 0) -and (($afterToggle - $before) -gt 0) -and (($afterCancel - $beforeCancel) -eq 0)
Write-Host ""
if ($ok) {
    Write-Host "RESULT: PASS  push-to-talk, tap-to-lock and Esc-cancel all behaved"
} else {
    Write-Host "RESULT: FAIL  see the log below"
}

Write-Host "--- log ---"
Get-Content (Join-Path $dataDir "tapsay.log") -Tail 25 -Encoding UTF8

$form.Close()
if ($stub) { Stop-Process -Id $stub.Id -Force -ErrorAction SilentlyContinue }
if (-not $ok) { exit 1 }
