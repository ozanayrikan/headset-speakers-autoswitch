# Removes the shortcuts and the autostart entry created by install.ps1 (settings in %LOCALAPPDATA%\HeadsetAutoswitch are kept).
# Ask a running Headset Autoswitch to quit cleanly first: it puts Windows back on the real device if Headset Autoswitch 7.1 was in use.
try { Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:5810/api/quit" -Headers @{ "X-Autoswitch-UI" = "1" } -ContentType "application/json" -Body "{}" -TimeoutSec 3 | Out-Null; Start-Sleep -Milliseconds 1500 } catch {}
Get-Process headset-autoswitch -ErrorAction SilentlyContinue | Stop-Process -Force
foreach ($dir in @([Environment]::GetFolderPath("Desktop"), [Environment]::GetFolderPath("Programs"))) {
    foreach ($pattern in @("Headset Autoswitch.lnk")) {
        Get-ChildItem -Path $dir -Filter $pattern -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item $_.FullName -Force; Write-Output "Removed $($_.FullName)" }
    }
}
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "Headset Autoswitch" -ErrorAction SilentlyContinue
