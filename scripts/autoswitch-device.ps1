# Headset Autoswitch 7.1 virtual device setup. Run elevated, with one administrator prompt: by install.ps1, or by the app itself
# (setup.rs embeds this file). Exit code 3010 = VB-CABLE was installed just now and Windows needs a restart.
#   1. Installs VB-CABLE when it is missing. VB-CABLE is made by VB-Audio Software (www.vb-cable.com) and is donationware:
#      all participations are welcome. It is installed AS IS from the official package; its distribution terms allow this
#      (https://vb-audio.com/Services/licensing.htm, "VB-CABLE Distribution with another product").
#   2. Names its playback endpoint "Headset Autoswitch 7.1" in the Windows audio endpoint store, so every app and game lists it by that name.
# Headset Autoswitch switches the device to 7.1 itself on first use (no administrator rights needed for that).
param([string]$Exe = "", [string]$Package = "")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # Windows PowerShell 5 downloads many times slower while it draws a progress bar
Start-Transcript -Path (Join-Path $env:TEMP "headset-autoswitch-device.log") -Force | Out-Null
trap { Write-Output "Error: $_"; Stop-Transcript | Out-Null; exit 1 }
$name = "Headset Autoswitch 7.1"
$url = "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip"
$sha256 = "B950E39F01AF1D04EA623C8F6D8EB9B6EA5C477C637295FABF20631C85116BFB"
$descKey = "{a45c254e-df1c-4efd-8020-67d146a850e0},2"
$ifaceKey = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6"
$render = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render"

function Get-CableEndpoint {
    foreach ($k in Get-ChildItem $render) {
        $p = Get-ItemProperty (Join-Path $k.PSPath "Properties") -ErrorAction SilentlyContinue
        if ($p -and $p.$ifaceKey -like "*VB-Audio Virtual Cable*" -and $p.$descKey -notlike "*16*") { return $k }
    }
    return $null
}

$installedNow = $false
if (-not (Get-CableEndpoint)) {
    Write-Output "Headset Autoswitch 7.1 uses VB-CABLE by VB-Audio Software (www.vb-cable.com). VB-CABLE is a donationware, all participations are welcome."
    $dir = Join-Path $env:TEMP "headset-autoswitch-vbcable"
    New-Item -ItemType Directory -Force $dir | Out-Null
    $zip = if ($Package) { $Package } else { Join-Path $dir "VBCABLE_Driver_Pack45.zip" }
    if (-not $Package) { Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing }
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha256) { throw "The VB-CABLE package does not match the expected checksum; not installing it." }
    $x = Join-Path $dir "pack"
    Expand-Archive -Path $zip -DestinationPath $x -Force
    $setup = Join-Path $x "VBCABLE_Setup_x64.exe"
    $sig = Get-AuthenticodeSignature $setup
    if ($sig.Status -ne "Valid" -or $sig.SignerCertificate.Subject -notlike "*BUREL VINCENT*") { throw "VB-CABLE setup is not signed by VB-Audio; not installing it." }
    # -i -h: install without the setup window (Windows may still ask to trust the VB-Audio driver).
    $p = Start-Process -FilePath $setup -ArgumentList "-i", "-h" -WorkingDirectory $x -Wait -PassThru
    Write-Output "VB-CABLE setup finished (exit code $($p.ExitCode))."
    $installedNow = $true
    Start-Sleep -Seconds 3
}

$ep = Get-CableEndpoint
if ($ep -and (Get-ItemProperty (Join-Path $ep.PSPath "Properties")).$descKey -ne $name) {
    # The endpoint store is written through Windows' audio API (as the Sound control panel does), not the registry directly.
    if (-not $Exe -or -not (Test-Path $Exe)) { throw "headset-autoswitch.exe not found: $Exe" }
    $p = Start-Process -FilePath $Exe -ArgumentList "--name-device" -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Naming the device failed (exit code $($p.ExitCode))." }
    Write-Output "Named the VB-CABLE playback device '$name'."
} elseif ($ep) {
    Write-Output "The device is already named '$name'."
} elseif ($installedNow) {
    Write-Output "VB-CABLE is installed; after a Windows restart Headset Autoswitch names the device on first use."
}
if ($installedNow) { Write-Output "Restart Windows to finish the VB-CABLE installation." }
Stop-Transcript | Out-Null
if ($installedNow) { exit 3010 }
