[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $OutputDir,
    [Parameter(Mandatory)] [string] $Receipt,
    [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64'
)

$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS -or -not $env:RUNNER_TEMP) {
    throw 'This release scan runs on a disposable GitHub-hosted Windows runner.'
}
$out = (Resolve-Path -LiteralPath $OutputDir).Path
$scratch = [IO.Directory]::CreateTempSubdirectory('zipwiz-defender-')
$receiptDir = Split-Path -Parent $Receipt
New-Item -ItemType Directory -Force -Path $receiptDir | Out-Null
$result = [ordered]@{
    result = 'scan-failed'
    architecture = $Arch
    started_utc = [DateTime]::UtcNow.ToString('o')
    assets = [ordered]@{}
}
try {
    $defender = Get-MpComputerStatus
    $result.defender_mode = $defender.AMRunningMode
    $result.engine = $defender.AMEngineVersion
    $result.intelligence = $defender.AntivirusSignatureVersion
    $result.real_time_protection = $defender.RealTimeProtectionEnabled
    if (!$defender.AMServiceEnabled -or !$defender.AntivirusEnabled -or
        !$defender.RealTimeProtectionEnabled -or $defender.AMRunningMode -ne 'Normal') {
        throw 'Microsoft Defender is not actively protecting the Windows runner.'
    }
    $platform = Join-Path $env:ProgramData 'Microsoft\Windows Defender\Platform'
    $scanner = Get-ChildItem -LiteralPath $platform -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'MpCmdRun.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (!$scanner) { $scanner = Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
    $names = "zipwiz-windows-$Arch-setup.exe", "zipwiz-windows-$Arch-portable.zip", "zipwiz-windows-$Arch-cli.zip"
    foreach ($name in $names) {
        $asset = Join-Path $out $name
        Copy-Item -LiteralPath $asset -Destination $scratch.FullName
        $result.assets[$name] = (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash
    }
    Expand-Archive -LiteralPath (Join-Path $scratch.FullName $names[1]) -DestinationPath (Join-Path $scratch.FullName 'portable')
    Expand-Archive -LiteralPath (Join-Path $scratch.FullName $names[2]) -DestinationPath (Join-Path $scratch.FullName 'cli')
    $files = @(Get-ChildItem -LiteralPath $scratch.FullName -Recurse -File)
    $digests = @{}
    # A release gate must fail if platform exclusions would suppress a scan.
    foreach ($file in $files | Where-Object { $_.Extension -in '.exe', '.dll', '.zip' }) {
        Write-Output "Checking Defender exclusions for $($file.Name)."
        # Defender can still be starting after the runner protection step enables it, and the
        # first answers are then inconclusive. Ask again a few times; only an explicit
        # "is not excluded" passes, as before.
        $verified = $false
        foreach ($attempt in 1..5) {
            $excluded = & $scanner -CheckExclusion -Path $file.FullName 2>&1
            if ($LASTEXITCODE -eq 1 -and ($excluded | Out-String) -match 'is not excluded') {
                $verified = $true
                break
            }
            Write-Output "Exclusion check attempt $attempt for $($file.Name) was inconclusive (exit $LASTEXITCODE): $(($excluded | Out-String).Trim())"
            Start-Sleep -Seconds 10
        }
        if (!$verified) {
            throw "Could not verify an active scan path for $($file.Name)."
        }
    }
    foreach ($file in $files) {
        $digests[$file.FullName] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    }
    Write-Output 'Starting the Defender custom scan of packages and unpacked contents.'
    & $scanner -Scan -ScanType 3 -File $scratch.FullName
    if ($LASTEXITCODE -ne 0) { throw "Microsoft Defender custom scan exited with $LASTEXITCODE." }

    Write-Output 'Checking Defender detections and comparing release hashes.'
    $targets = @($scratch.FullName, $out)
    $detections = @(Get-MpThreatDetection | Where-Object {
        foreach ($target in $targets) {
            if (($_.Resources -join ' ').IndexOf($target + '\', [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
        }
        return $false
    })
    $result.detection_count = $detections.Count
    if ($detections.Count) { throw 'Microsoft Defender recorded a detection for a package or its extracted contents.' }
    foreach ($file in $files) {
        if ((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash -ne $digests[$file.FullName]) {
            throw "A scanned file changed during verification: $($file.Name)."
        }
    }
    foreach ($name in $names) {
        if ((Get-FileHash -LiteralPath (Join-Path $out $name) -Algorithm SHA256).Hash -ne $result.assets[$name]) {
            throw "The published candidate changed during scanning: $name."
        }
    }
    $result.result = 'clean'
    Write-Output 'Microsoft Defender found no detections in the packaged and unpacked Windows artifacts.'
} finally {
    $result.finished_utc = [DateTime]::UtcNow.ToString('o')
    $result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Receipt -Encoding UTF8
    $scratch.Delete($true)
}
