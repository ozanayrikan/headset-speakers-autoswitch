param([switch]$NoDevice)
# Builds Headset Autoswitch (release) and creates the Desktop / Start menu shortcuts and the autostart entry (tray only).
# Undo with: powershell -File uninstall.ps1
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
# Stop running copies so the exe can be replaced and only one instance runs.
# Ask a running Headset Autoswitch to quit cleanly first: it puts Windows back on the real device if Headset Autoswitch 7.1 was in use.
try { Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:5810/api/quit" -Headers @{ "X-Autoswitch-UI" = "1" } -ContentType "application/json" -Body "{}" -TimeoutSec 3 | Out-Null; Start-Sleep -Milliseconds 1500 } catch {}
Get-Process headset-autoswitch -ErrorAction SilentlyContinue | Stop-Process -Force
Push-Location $here
try { cargo build --release; if ($LASTEXITCODE -ne 0) { throw "build failed" } } finally { Pop-Location }
$exe = Join-Path $here "target\x86_64-pc-windows-msvc\release\headset-autoswitch.exe"
$desktop = [Environment]::GetFolderPath("Desktop")
$programs = [Environment]::GetFolderPath("Programs")
$wsh = New-Object -ComObject WScript.Shell
function New-Link($path, $arguments, $desc) {
    $l = $wsh.CreateShortcut($path)
    $l.TargetPath = $exe; $l.Arguments = $arguments; $l.WorkingDirectory = (Split-Path $exe)
    $l.IconLocation = "$exe,0"; $l.Description = $desc
    $l.Save()
}
New-Link (Join-Path $desktop "Headset Autoswitch.lnk") "" "Headset Autoswitch"
New-Link (Join-Path $programs "Headset Autoswitch.lnk") "" "Headset Autoswitch"
# Start with Windows (tray only): the per-user Run key, the same switch as "Start with Windows" in the app.
Set-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "Headset Autoswitch" -Value "`"$exe`" --background"
# Headset Autoswitch 7.1: install VB-CABLE if needed and name the device (one administrator prompt). Skip with -NoDevice.
# Only when needed: VB-CABLE missing, or its playback device not yet named (reading the endpoint store needs no rights).
$named = $false
foreach ($k in Get-ChildItem "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render" -ErrorAction SilentlyContinue) {
    $pr = Get-ItemProperty (Join-Path $k.PSPath "Properties") -ErrorAction SilentlyContinue
    if ($pr -and $pr."{a45c254e-df1c-4efd-8020-67d146a850e0},2" -eq "Headset Autoswitch 7.1" -and $pr."{b3f8fa53-0004-438e-9003-51a46e139bfc},6" -like "*VB-Audio*") { $named = $true }
}
if ($named) { Write-Output "Headset Autoswitch 7.1 device: ready." }
if (-not $NoDevice -and -not $named) {
    $log = Join-Path $env:TEMP "headset-autoswitch-device.log"
    try {
        Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$(Join-Path $here 'scripts\autoswitch-device.ps1')`"", "-Exe", "`"$exe`""
        if (Test-Path $log) { Get-Content $log | Where-Object { $_ -notmatch '^\*{5,}|^(Windows PowerShell transcript|Start time|End time|Username|RunAs User|Configuration Name|Machine|Host Application|Process ID|PSVersion|PSEdition|PSCompatible|BuildVersion|CLRVersion|WSManStack|PSRemoting|SerializationVersion|Transcript started)' } }
    } catch { Write-Output "Headset Autoswitch 7.1 device setup skipped: $_" }
}
# Start it now in the tray (it was stopped above), so switching works right away and not only after the next sign-in.
Start-Process -FilePath $exe -ArgumentList "--background" -WorkingDirectory (Split-Path $exe)
Write-Output "Installed and started: $exe + Desktop / Start menu shortcuts + autostart (tray, no window)."
