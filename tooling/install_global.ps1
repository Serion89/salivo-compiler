# SPDX-License-Identifier: FSL-1.1-Apache-2.0
# Install Salivo globally to $HOME/.salivo and configure environment variables
$ErrorActionPreference = "Stop"

$salHome = Join-Path $env:USERPROFILE ".salivo"
$salBin = Join-Path $salHome "bin"
$salStd = Join-Path $salHome "std"

Write-Host "Creating directories in $salHome..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $salBin | Out-Null
New-Item -ItemType Directory -Force -Path $salStd | Out-Null

Write-Host "Copying compiler executable..." -ForegroundColor Cyan
Copy-Item -Force (Join-Path $PSScriptRoot "..\target\release\sf.exe") "$salBin\sf.exe"

Write-Host "Copying standard library..." -ForegroundColor Cyan
Copy-Item -Force (Join-Path $PSScriptRoot "..\std\*") $salStd -Recurse

Write-Host "Configuring User PATH and Environment Variables..." -ForegroundColor Cyan
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$salBin*") {
    $newPath = "$salBin;$userPath"
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    Write-Host "Added $salBin to User PATH." -ForegroundColor Green
} else {
    Write-Host "$salBin is already present in User PATH." -ForegroundColor Green
}

[Environment]::SetEnvironmentVariable("SALIVO_HOME", $salHome, "User")
[Environment]::SetEnvironmentVariable("SALIVO_STD_PATH", $salStd, "User")

Write-Host "`nSalivo successfully installed globally!" -ForegroundColor Green
Write-Host "  Executable: $salBin\sf.exe"
Write-Host "  Standard Library: $salStd"
