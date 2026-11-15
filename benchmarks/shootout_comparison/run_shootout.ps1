# Multi-Language Shootout Benchmark Runner
# Salivo vs C (Clang -O3) vs Rust (opt-level 3) vs Go (1.22) vs Node.js (V8)
$ErrorActionPreference = "Stop"

$baseDir = $PSScriptRoot
$binDir = "$baseDir\bin"

$benchmarks = @(
    @{ Id = 1; Name = "Prime Sieve (20M Limit)";        Stem = "sieve";   Unit = "Primes Count"; Expected = "1270607" },
    @{ Id = 2; Name = "Recursive Fibonacci (fib 38)";   Stem = "fib";     Unit = "fib(38)";      Expected = "39088169" },
    @{ Id = 3; Name = "Matrix Multiply (400x400 Float)"; Stem = "matmul";  Unit = "Checksum";     Expected = "64.680000" },
    @{ Id = 4; Name = "Hash Map (1M Inserts + 1M Gets)"; Stem = "hashmap"; Unit = "Sum";          Expected = "1000000000000" }
)

$languages = @(
    @{ Name = "Salivo";  Target = "salivo"; Type = "native"; Bin = "$binDir\{0}_salivo.exe" },
    @{ Name = "C";       Target = "c";      Type = "native"; Bin = "$binDir\{0}_c.exe" },
    @{ Name = "Rust";    Target = "rs";     Type = "native"; Bin = "$binDir\{0}_rs.exe" },
    @{ Name = "Go";      Target = "go";     Type = "native"; Bin = "$binDir\{0}_go.exe" },
    @{ Name = "Node.js"; Target = "js";     Type = "jit";    Script = "$baseDir\{0}.js" }
)

function Run-Single-Iteration($cmd, $arg) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $cmd
    if ($arg) {
        $psi.Arguments = "`"$arg`""
    }
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = [System.Diagnostics.Process]::Start($psi)
    
    $maxRam = 0
    while (-not $proc.HasExited) {
        try {
            $ram = $proc.PeakWorkingSet64
            if ($ram -gt $maxRam) { $maxRam = $ram }
        } catch {}
        Start-Sleep -Milliseconds 1
    }

    $stdout = $proc.StandardOutput.ReadToEnd()
    $proc.WaitForExit()
    $sw.Stop()

    try {
        $ram = $proc.PeakWorkingSet64
        if ($ram -gt $maxRam) { $maxRam = $ram }
    } catch {}

    $computeMs = 0.0
    if ($stdout -match "compute_ms=(?<ms>[\d.]+)") {
        $computeMs = [double]$matches["ms"]
    }

    return @{
        TotalMs   = $sw.Elapsed.TotalMilliseconds
        ComputeMs = $computeMs
        RamBytes  = $maxRam
        Output    = $stdout.Trim()
    }
}

function Measure-Language($b, $lang, $trials = 5) {
    $stem = $b.Stem
    $isNode = ($lang.Type -eq "jit")
    $cmd = if ($isNode) { "node.exe" } else { [string]::Format($lang.Bin, $stem) }
    $arg = if ($isNode) { [string]::Format($lang.Script, $stem) } else { $null }

    # Executable size
    $exeSizeKb = 0
    if (-not $isNode -and (Test-Path $cmd)) {
        $exeSizeKb = [Math]::Round((Get-Item $cmd).Length / 1024, 1)
    }

    # Cold run
    $coldRun = Run-Single-Iteration $cmd $arg
    $coldMs = [Math]::Round($coldRun.TotalMs, 2)
    $peakRam = $coldRun.RamBytes

    # Warm runs (5 trials)
    $computeList = @()
    $warmList = @()
    $lastOutput = $coldRun.Output

    for ($i = 0; $i -lt $trials; $i++) {
        $run = Run-Single-Iteration $cmd $arg
        $warmList += $run.TotalMs
        if ($run.ComputeMs -gt 0) {
            $computeList += $run.ComputeMs
        }
        if ($run.RamBytes -gt $peakRam) {
            $peakRam = $run.RamBytes
        }
        $lastOutput = $run.Output
    }

    # Average Compute
    $avgCompute = 0.0
    if ($computeList.Count -gt 0) {
        $sum = 0.0
        foreach ($c in $computeList) { $sum += $c }
        $avgCompute = [Math]::Round($sum / $computeList.Count, 2)
    }

    # Average Warm
    $avgWarm = 0.0
    if ($warmList.Count -gt 0) {
        $sum = 0.0
        foreach ($w in $warmList) { $sum += $w }
        $avgWarm = [Math]::Round($sum / $warmList.Count, 2)
    }

    $peakRamMb = [Math]::Round($peakRam / 1048576, 2)

    return [PSCustomObject]@{
        Benchmark  = $b.Name
        Language   = $lang.Name
        ComputeMs  = $avgCompute
        WarmMs     = $avgWarm
        ColdMs     = $coldMs
        PeakRamMb  = $peakRamMb
        ExeSizeKb  = if ($isNode) { "N/A" } else { "$exeSizeKb KB" }
        Output     = $lastOutput
    }
}

Write-Host "==========================================================================" -ForegroundColor Cyan
Write-Host "     RUNNING RIGOROUS 5-LANGUAGE SHOOTOUT (SALIVO / C / RUST / GO / NODE) " -ForegroundColor Cyan
Write-Host "==========================================================================" -ForegroundColor Cyan

$allResults = @()

foreach ($b in $benchmarks) {
    Write-Host "`n>>> Benchmark: $($b.Name) <<<" -ForegroundColor Yellow
    foreach ($lang in $languages) {
        Write-Host -NoNewline "  Testing $($lang.Name)... "
        $res = Measure-Language $b $lang 5
        $allResults += $res
        Write-Host "Compute: $($res.ComputeMs) ms | Warm: $($res.WarmMs) ms | RAM: $($res.PeakRamMb) MB" -ForegroundColor Green
    }
}

# Export results to JSON
$jsonPath = "$baseDir\shootout_results.json"
$allResults | ConvertTo-Json -Depth 4 | Set-Content $jsonPath -Encoding utf8
Write-Host "`nAll results saved to $jsonPath" -ForegroundColor Cyan
