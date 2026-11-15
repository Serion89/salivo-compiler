# SPDX-License-Identifier: FSL-1.1-Apache-2.0
$settingsPath = Join-Path $env:APPDATA "Code\User\settings.json"
$settingsDir = Split-Path $settingsPath

if (!(Test-Path $settingsDir)) {
    New-Item -ItemType Directory -Force -Path $settingsDir | Out-Null
}

$settings = @{}
if (Test-Path $settingsPath) {
    try {
        $raw = Get-Content $settingsPath -Raw
        if ($raw.Trim().Length -gt 0) {
            $settings = $raw | ConvertFrom-Json -AsHashtable
        }
    } catch {
        $settings = @{}
    }
}

if (-not $settings.ContainsKey("code-runner.executorMap")) {
    $settings["code-runner.executorMap"] = @{}
}

$settings["code-runner.executorMap"]["salivo"] = "sf run"
$settings["code-runner.customCommand"] = "sf run `$fullFileName"

$jsonOut = $settings | ConvertTo-Json -Depth 10
Set-Content $settingsPath $jsonOut -Encoding utf8

Write-Host "Configured Code Runner for Salivo in $settingsPath successfully!" -ForegroundColor Green
