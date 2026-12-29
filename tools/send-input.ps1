param(
  [Parameter(Mandatory=$true)][string]$Commands,
  [string]$ProcessName = "waterwolf",
  [switch]$Focus
)
if (-not $env:WATERWOLF_ALLOW_SYNTHETIC_INPUT) {
  Write-Output "disabled: synthetic keyboard/mouse input is off. Set WATERWOLF_ALLOW_SYNTHETIC_INPUT=1 only with explicit user consent."
  exit 4
}
# Tiny synthetic-input driver for UI smoke tests on this machine.
# Commands are separated by ';':
#   click:X,Y | rclick:X,Y | move:X,Y | wheel:X,Y,DELTA
#   key:ENTER | combo:CTRL+L | type:hello world | sleep:500
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WolfInput {
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Explicit)] public struct InputUnion { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public InputUnion u; }
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint uCode, uint uMapType);

  public static void Mouse(uint flags, int dx, int dy, uint data) {
    var input = new INPUT[1];
    input[0].type = 0;
    input[0].u.mi = new MOUSEINPUT { dx = dx, dy = dy, mouseData = data, dwFlags = flags, time = 0, dwExtraInfo = IntPtr.Zero };
    SendInput(1, input, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void MoveTo(int x, int y) {
    SetCursorPos(x, y);
    Mouse(0x0001, 0, 0, 0); // relative move of 0 px -> generates a mouse move message
  }
  public static void Click(int x, int y, bool right) {
    MoveTo(x, y);
    System.Threading.Thread.Sleep(40);
    if (right) { Mouse(0x0008, 0, 0, 0); System.Threading.Thread.Sleep(30); Mouse(0x0010, 0, 0, 0); }
    else { Mouse(0x0002, 0, 0, 0); System.Threading.Thread.Sleep(30); Mouse(0x0004, 0, 0, 0); }
  }
  public static void Wheel(int x, int y, int delta) {
    MoveTo(x, y);
    System.Threading.Thread.Sleep(40);
    Mouse(0x0800, 0, 0, unchecked((uint)delta));
  }
  public static void KeyDown(ushort vk) {
    var input = new INPUT[1];
    input[0].type = 1;
    input[0].u.ki = new KEYBDINPUT { wVk = vk, wScan = 0, dwFlags = 0, time = 0, dwExtraInfo = IntPtr.Zero };
    SendInput(1, input, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void KeyUp(ushort vk) {
    var input = new INPUT[1];
    input[0].type = 1;
    input[0].u.ki = new KEYBDINPUT { wVk = vk, wScan = 0, dwFlags = 0x0002, time = 0, dwExtraInfo = IntPtr.Zero };
    SendInput(1, input, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void TypeChar(char ch) {
    var down = new INPUT[1];
    down[0].type = 1;
    down[0].u.ki = new KEYBDINPUT { wVk = 0, wScan = (ushort)ch, dwFlags = 0x0004, time = 0, dwExtraInfo = IntPtr.Zero };
    var up = new INPUT[1];
    up[0].type = 1;
    up[0].u.ki = new KEYBDINPUT { wVk = 0, wScan = (ushort)ch, dwFlags = 0x0004 | 0x0002, time = 0, dwExtraInfo = IntPtr.Zero };
    SendInput(1, down, Marshal.SizeOf(typeof(INPUT)));
    System.Threading.Thread.Sleep(8);
    SendInput(1, up, Marshal.SizeOf(typeof(INPUT)));
    System.Threading.Thread.Sleep(8);
  }
}
"@

$vkMap = @{
  "CTRL" = 0x11; "SHIFT" = 0x10; "ALT" = 0x12; "ENTER" = 0x0D; "TAB" = 0x09; "ESC" = 0x1B
  "BACKSPACE" = 0x08; "DELETE" = 0x2E; "LEFT" = 0x25; "UP" = 0x26; "RIGHT" = 0x27; "DOWN" = 0x28
  "HOME" = 0x24; "END" = 0x23; "SPACE" = 0x20; "F5" = 0x74; "F11" = 0x7A; "F12" = 0x7B
  "PGUP" = 0x21; "PGDN" = 0x22
}
foreach ($c in 0..25) { $vkMap[[string][char](65 + $c)] = 0x41 + $c }
foreach ($d in 0..9) { $vkMap[[string]$d] = 0x30 + $d }
$vkMap["MINUS"] = 0xBD; $vkMap["EQUALS"] = 0xBB; $vkMap["PLUS"] = 0xBB; $vkMap["ZERO"] = 0x30

if ($Focus) {
  $procs = Get-Process $ProcessName -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 }
  foreach ($p in $procs) { [WolfInput]::ShowWindow($p.MainWindowHandle, 9) | Out-Null; [WolfInput]::SetForegroundWindow($p.MainWindowHandle) | Out-Null }
  Start-Sleep -Milliseconds 200
}


# Safety: never send synthetic input unless the target window is the foreground window.
$targetProc = Get-Process $ProcessName -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $targetProc) { Write-Output "ABORT: no window for $ProcessName"; exit 3 }
$targetHwnd = $targetProc.MainWindowHandle
if ([WolfInput]::GetForegroundWindow() -ne $targetHwnd) {
  Write-Output ("ABORT: foreground " + [WolfInput]::GetForegroundWindow() + " != " + $ProcessName + " " + $targetHwnd)
  exit 3
}

foreach ($raw in $Commands.Split(';')) {
  $cmd = $raw.Trim()
  if ($cmd -eq "") { continue }
  $idx = $cmd.IndexOf(':')
  if ($idx -lt 0) { Write-Output "bad command: $cmd"; continue }
  if ([WolfInput]::GetForegroundWindow() -ne $targetHwnd) {
    Write-Output "ABORT: focus left $ProcessName before command: $cmd"
    exit 3
  }
  $op = $cmd.Substring(0, $idx).ToLower()
  $arg = $cmd.Substring($idx + 1)
  switch ($op) {
    "click" { $xy = $arg.Split(','); [WolfInput]::Click([int]$xy[0], [int]$xy[1], $false); Write-Output "click $arg" }
    "rclick" { $xy = $arg.Split(','); [WolfInput]::Click([int]$xy[0], [int]$xy[1], $true); Write-Output "rclick $arg" }
    "move" { $xy = $arg.Split(','); [WolfInput]::MoveTo([int]$xy[0], [int]$xy[1]); Write-Output "move $arg" }
    "wheel" { $p = $arg.Split(','); [WolfInput]::Wheel([int]$p[0], [int]$p[1], [int]$p[2]); Write-Output "wheel $arg" }
    "drag" {
      $p = $arg.Split(',')
      $x1=[int]$p[0]; $y1=[int]$p[1]; $x2=[int]$p[2]; $y2=[int]$p[3]
      [WolfInput]::MoveTo($x1, $y1); Start-Sleep -Milliseconds 90
      [WolfInput]::Mouse(0x0002, 0, 0, 0); Start-Sleep -Milliseconds 140
      $steps = 14
      for ($i = 1; $i -le $steps; $i++) {
        $x = [int]($x1 + ($x2 - $x1) * $i / $steps); $y = [int]($y1 + ($y2 - $y1) * $i / $steps)
        [WolfInput]::MoveTo($x, $y); Start-Sleep -Milliseconds 35
      }
      Start-Sleep -Milliseconds 120
      [WolfInput]::Mouse(0x0004, 0, 0, 0)
      Write-Output "drag $arg"
    }
    "sleep" { Start-Sleep -Milliseconds ([int]$arg) }
    "type" { foreach ($ch in $arg.ToCharArray()) { [WolfInput]::TypeChar($ch) }; Write-Output "type $arg" }
    "key" {
      $name = $arg.ToUpper()
      if (-not $vkMap.ContainsKey($name)) { Write-Output "unknown key: $arg"; break }
      $vk = [uint16]$vkMap[$name]
      [WolfInput]::KeyDown($vk); Start-Sleep -Milliseconds 30; [WolfInput]::KeyUp($vk)
      Write-Output "key $arg"
    }
    "combo" {
      $keys = $arg.ToUpper().Split('+')
      $vks = @()
      foreach ($k in $keys) {
        if (-not $vkMap.ContainsKey($k)) { Write-Output "unknown key in combo: $k"; $vks = @(); break }
        $vks += [uint16]$vkMap[$k]
      }
      if ($vks.Count -gt 0) {
        foreach ($vk in $vks) { [WolfInput]::KeyDown($vk); Start-Sleep -Milliseconds 25 }
        [array]::Reverse($vks)
        foreach ($vk in $vks) { [WolfInput]::KeyUp($vk); Start-Sleep -Milliseconds 25 }
        Write-Output "combo $arg"
      }
    }
    default { Write-Output "unknown op: $op" }
  }
  Start-Sleep -Milliseconds 60
}
