[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This protection setup runs only on a fresh GitHub-hosted Windows runner.'
}

# The stock runner image configures both whole-drive exclusions and disables
# Defender protection. Reverse those image defaults on this disposable runner.
# https://github.com/actions/runner-images/blob/main/images/windows/scripts/build/Configure-WindowsDefender.ps1
$preference = Get-MpPreference
$imageExclusions = @($preference.ExclusionPath | Where-Object { $_ -in 'C:\', 'D:\' })
if ($imageExclusions.Count) { Remove-MpPreference -ExclusionPath $imageExclusions }

$passivePolicy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows Advanced Threat Protection'
if ((Get-MpComputerStatus).AMRunningMode -ne 'Normal' -and (Test-Path -LiteralPath $passivePolicy)) {
    $passive = Get-ItemPropertyValue -LiteralPath $passivePolicy -Name ForceDefenderPassiveMode -ErrorAction SilentlyContinue
    if ($passive -eq 1) {
        Set-ItemProperty -LiteralPath $passivePolicy -Name ForceDefenderPassiveMode -Value 0
    }
}

$protection = @{}
foreach ($option in 'DisableArchiveScanning', 'DisableBehaviorMonitoring', 'DisableIOAVProtection',
    'DisableRealtimeMonitoring', 'DisableScriptScanning') {
    if ($preference.$option) { $protection[$option] = $false }
}
if ($protection.Count) { Set-MpPreference @protection }

for ($attempt = 0; $attempt -lt 30; $attempt++) {
    $status = Get-MpComputerStatus
    if ($status.AMServiceEnabled -and $status.AntivirusEnabled -and $status.RealTimeProtectionEnabled -and
        $status.AMRunningMode -eq 'Normal') {
        Write-Output "Defender is active on the isolated runner, signatures $($status.AntivirusSignatureVersion)."
        exit 0
    }
    Start-Sleep -Seconds 1
}
throw 'The hosted Windows image could not start active Microsoft Defender protection.'
