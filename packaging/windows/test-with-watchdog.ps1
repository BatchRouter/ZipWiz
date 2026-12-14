<#
.SYNOPSIS
Run the workspace tests on Windows with a watchdog, so a hung test fails fast and names itself.

.DESCRIPTION
The hosted Windows ARM64 runner has hung inside `cargo test` until the job limit, and a hung
runner uploads no log. This script builds the test programs, then runs each one with
`--test-threads=1` (so its output shows which test started last) under a time limit. A program
that runs past the limit is killed with its child processes, and the end of its output is
printed before the step fails.
#>
param(
    [Parameter(Mandatory)][string]$Target,
    [int]$TimeoutSeconds = 600
)
$ErrorActionPreference = 'Stop'

$artifacts = cargo test --locked --release --workspace --all-targets --target $Target --no-run --message-format=json
if ($LASTEXITCODE -ne 0) { throw 'Building the tests failed.' }
$programs = foreach ($line in $artifacts) {
    if (-not $line.StartsWith('{')) { continue }
    $message = $line | ConvertFrom-Json
    if ($message.reason -eq 'compiler-artifact' -and $message.executable -and $message.profile.test) {
        [pscustomobject]@{ Path = $message.executable; Package = Split-Path $message.manifest_path }
    }
}
$programs = $programs | Sort-Object Path -Unique
Write-Host "Running $(@($programs).Count) test programs with a $TimeoutSeconds s limit each."

$failed = 0
foreach ($program in $programs) {
    $name = Split-Path $program.Path -Leaf
    $output = Join-Path $env:RUNNER_TEMP "$name.out"
    $errors = Join-Path $env:RUNNER_TEMP "$name.err"
    # Cargo runs each test program from its package folder and sets this variable.
    $env:CARGO_MANIFEST_DIR = $program.Package
    $process = Start-Process -FilePath $program.Path -ArgumentList '--test-threads=1' `
        -WorkingDirectory $program.Package -NoNewWindow -PassThru `
        -RedirectStandardOutput $output -RedirectStandardError $errors
    # Keep the process handle open, or ExitCode reads empty once the process has exited.
    $null = $process.Handle
    $clock = [Diagnostics.Stopwatch]::StartNew()
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        & taskkill.exe /T /F /PID $process.Id | Out-Null
        Write-Host "::error::$name was still running after $TimeoutSeconds s and was stopped. Its last output:"
        Get-Content $output -Tail 40
        Get-Content $errors -Tail 20
        exit 1
    }
    $process.WaitForExit()
    $summary = (Select-String -Path $output -Pattern '^test result:' | Select-Object -Last 1).Line
    Write-Host ("{0,-60} {1,6:N1} s  {2}" -f $name, $clock.Elapsed.TotalSeconds, $summary)
    if ($process.ExitCode -ne 0) {
        $failed++
        Write-Host "::error::$name failed with exit code $($process.ExitCode)."
        Get-Content $output -Tail 60
        Get-Content $errors -Tail 20
    }
}
if ($failed) { exit 1 }
