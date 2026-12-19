# Builds the SofaDesk installer for Windows (SofaDesk-Setup-<version>.exe).
#
# Usage (from the repository folder, in PowerShell):
#   packaging/windows/build-installer.ps1 [-Suffix test57] [-SkipBuild]
# The installer is written to target\installer\. Needs Rust and Inno Setup 6.3+
# (installed with Chocolatey if it is missing).
param(
    [string]$Suffix = "",
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $Root

$Version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$Name = "SofaDesk-Setup-$Version"
if ($Suffix) { $Name = "$Name-$Suffix" }

if (-not $SkipBuild) {
    cargo build --release --locked -p sofadesk-desktop -p sofadesk-service -p sofadesk-cli
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$Stage = Join-Path $Root "target\installer\files"
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item target\release\sofadesk-desktop.exe, target\release\sofadeskd.exe, target\release\sofadesk.exe, packaging\windows\README.txt $Stage

function Find-Iscc {
    $cmd = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup*\ISCC.exe", "$env:ProgramFiles\Inno Setup*\ISCC.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}
$Iscc = Find-Iscc
if (-not $Iscc) {
    choco install innosetup -y --no-progress
    $Iscc = Find-Iscc
}
if (-not $Iscc) { throw "Inno Setup (ISCC.exe) not found" }
Write-Host "Using $Iscc"

$Out = Join-Path $Root "target\installer"
& $Iscc "/DAppVersion=$Version" "/DOutputName=$Name" "/DSourceDir=$Stage" "/DOutputDir=$Out" packaging\windows\sofadesk.iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
Write-Host "Built target\installer\$Name.exe"
