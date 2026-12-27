[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Version,
    [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64',
    [Parameter(Mandatory)] [string] $OutputDir,
    [switch] $VerifyInstalled
)

$ErrorActionPreference = 'Stop'
$out = (Resolve-Path -LiteralPath $OutputDir).Path
$scratch = [IO.Directory]::CreateTempSubdirectory('zipwiz-package-test-')
$cliSmoke = Join-Path $PSScriptRoot '../test-cli.py'
function Test-Cli([string] $Directory, [switch] $Full, [switch] $VerifyVectors) {
    $bin = Join-Path $Directory 'zwz.exe'
    if ($Full) {
        & python $cliSmoke $bin $Version (Join-Path $Directory 'backends/7zip/7z.exe')
    } else {
        & python $cliSmoke $bin $Version
    }
    if ($LASTEXITCODE -ne 0) { throw "Packaged ZipWiz CLI failed in $Directory." }
    if (-not (Test-Path -LiteralPath (Join-Path $Directory 'THIRD-PARTY-NOTICES.txt') -PathType Leaf)) {
        throw 'Third-party notices are missing.'
    }
    if ($VerifyVectors) {
        foreach ($script in 'check-reader.py', 'check-workflows.py') {
            & python (Join-Path $PSScriptRoot "../../scripts/$script") --cli $bin
            if ($LASTEXITCODE -ne 0) { throw "Packaged Windows CLI failed $script." }
        }
    }
}

function Test-ShellBatch([string] $Portable, [string] $Action) {
    $folder = New-Item -ItemType Directory (Join-Path $scratch.FullName "shell-fixture-$Action")
    $helper = Join-Path $folder 'zipwiz-shell.exe'
    Copy-Item -LiteralPath (Join-Path $Portable 'zipwiz-shell.exe') -Destination $helper
    $csc = Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    & $csc /nologo /target:winexe /platform:anycpu "/out:$folder\zipwiz-desktop.exe" (Join-Path $PSScriptRoot 'ShellFixture.cs')
    if ($LASTEXITCODE -ne 0) { throw 'Could not compile the Explorer launcher smoke fixture.' }
    $files = @('first test.txt', 'Ångström & 100%.txt', 'folder with spaces') |
        ForEach-Object { Join-Path $folder $_ }
    $workers = [Collections.Generic.List[Diagnostics.Process]]::new()
    try {
        foreach ($file in $files) {
            $worker = Start-Process -FilePath $helper -ArgumentList @($Action, ('"' + $file + '"')) -WindowStyle Hidden -PassThru
            $workers.Add($worker)
        }
        foreach ($worker in $workers) {
            if (-not $worker.WaitForExit(30000)) { throw "Explorer launcher PID $($worker.Id) did not finish." }
            if ($worker.ExitCode -ne 0) { throw "Explorer launcher PID $($worker.Id) exited with $($worker.ExitCode)." }
        }
    } finally {
        foreach ($worker in $workers) {
            try {
                if (-not $worker.HasExited) { $worker.Kill(); $null = $worker.WaitForExit(3000) }
            } catch {
                Write-Warning "Could not stop the test Explorer launcher PID $($worker.Id): $_"
            } finally {
                $worker.Dispose()
            }
        }
    }
    $receipt = @()
    for ($attempt = 0; $attempt -lt 50; $attempt++) {
        $receipt = @(Get-ChildItem -LiteralPath $folder -Filter '*.args')
        if ($receipt.Count -gt 0) {
            # A second desktop process can finish writing after the first.
            Start-Sleep -Milliseconds 500
            $receipt = @(Get-ChildItem -LiteralPath $folder -Filter '*.args')
            break
        }
        Start-Sleep -Milliseconds 100
    }
    if ($receipt.Count -ne 1) { throw "Three Explorer $Action launches produced $($receipt.Count) desktop selections instead of one." }
    $forwarded = @(Get-Content -LiteralPath $receipt[0].FullName -Encoding utf8)
    if ($forwarded.Count -ne 5 -or $forwarded[0] -ne $Action -or $forwarded[1] -ne '--' -or
        (Compare-Object @($files | Sort-Object) @($forwarded[2..4] | Sort-Object))) {
        throw 'The Explorer launcher did not preserve the full selection.'
    }
}

# Serve this run's archive to the published script, and change nothing outside the test folder.
function Test-InstallScript {
    $archive = "zipwiz-windows-$Arch-portable.zip"
    $checksums = Join-Path $scratch.FullName 'install-SHA256SUMS'
    $release = "https://github.com/BatchRouter/ZipWiz/releases/download/v$Version"
    # The script calls the function below, which sees the script's variables first. This name is not one of them.
    $servedFiles = @{ "$release/SHA256SUMS" = $checksums; "$release/$archive" = Join-Path $out $archive }
    function Invoke-WebRequest {
        param([switch] $UseBasicParsing, [string] $Uri, [string] $OutFile)
        if (-not $servedFiles.ContainsKey($Uri)) { throw "Unexpected install URL: $Uri" }
        Copy-Item -LiteralPath $servedFiles[$Uri] -Destination $OutFile
    }
    # BuildWiz makes install.ps1 from packaging/app.toml and names it here.
    $script = $env:APP_INSTALL_PS1
    if (-not $script) { throw 'Set APP_INSTALL_PS1 to install.ps1, made with: python BuildWiz/scripts/app.py scripts target/scripts' }
    $target = Join-Path $scratch.FullName 'script install'
    "$((Get-FileHash -LiteralPath (Join-Path $out $archive) -Algorithm SHA256).Hash)  $archive" | Set-Content -LiteralPath $checksums -Encoding ascii
    # The second time replaces the first.
    foreach ($attempt in 1, 2) { & $script -Version "v$Version" -InstallDir $target -NoPathUpdate }
    Test-Cli $target -Full
    ('0' * 64) + "  $archive" | Set-Content -LiteralPath $checksums -Encoding ascii
    $refused = $false
    try {
        & $script -Version "v$Version" -InstallDir $target -NoPathUpdate
    } catch {
        if ($_.Exception.Message -ne "Checksum mismatch for $archive. The download is damaged, nothing was installed.") { throw }
        $refused = $true
    }
    if (-not $refused) { throw 'The PowerShell installer accepted a bad checksum.' }
    Test-Cli $target -Full
}

function Test-InstalledPackage([string] $Setup) {
    if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
        throw 'Setup lifecycle checks require a fresh GitHub-hosted runner.'
    }
    $target = Join-Path $scratch.FullName 'Installed ZipWiz'
    $uninstaller = Join-Path $target 'unins000.exe'
    $classes = 'HKCU:\Software\Classes'
    $association = "$classes\.zwz\OpenWithProgids"
    $progId = 'BatchRouter.ZipWiz.Archive'
    $hooks = @("$classes\*\shell\ZipWiz.Compress", "$classes\Directory\shell\ZipWiz.Compress")
    $hooks += foreach ($extension in 'zwz', 'zip', '7z', 'rar', 'cab', 'iso', 'tar', 'tgz') {
        "$classes\SystemFileAssociations\.$extension\shell\ZipWiz.Extract"
    }
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'ZipWiz.lnk'
    function Get-UserPathState {
        $registry = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
        if ($null -eq $registry) { return @{Value = $null; Kind = $null} }
        try {
            $value = $registry.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $kind = if ($null -ne $value) { $registry.GetValueKind('Path') }
            return @{Value = $value; Kind = $kind}
        } finally {
            $registry.Dispose()
        }
    }
    function Remove-TestInstall {
        if (Test-Path -LiteralPath $uninstaller) {
            $process = Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -WindowStyle Hidden -Wait -PassThru
            try {
                if ($process.ExitCode -ne 0) { throw "ZipWiz uninstaller returned $($process.ExitCode)." }
            } finally { $process.Dispose() }
        }
    }
    $previous = Get-UserPathState
    $failure = $false
    try {
        foreach ($hook in ($hooks + "$classes\$progId")) {
            if (Test-Path -LiteralPath $hook) { throw "A ZipWiz shell hook already exists at $hook." }
        }
        $process = Start-Process -FilePath $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=`"$target`"" -WindowStyle Hidden -Wait -PassThru
        try {
            if ($process.ExitCode -ne 0) { throw "ZipWiz setup returned $($process.ExitCode)." }
        } finally { $process.Dispose() }
        Test-Cli $target -Full
        if (-not (Test-Path -LiteralPath $shortcut -PathType Leaf)) { throw 'Missing ZipWiz Start menu shortcut.' }
        $installed = Get-UserPathState
        if (($installed.Value -split ';') -notcontains $target) { throw 'Setup did not add its directory to the user PATH.' }
        if ($null -ne $previous.Value -and $installed.Kind -ne $previous.Kind) { throw 'Setup changed the PATH registry type.' }
        foreach ($hook in $hooks) {
            $mode = (Get-ItemProperty -LiteralPath $hook -Name MultiSelectModel).MultiSelectModel
            $command = (Get-Item -LiteralPath "$hook\command").GetValue('')
            $action = if ($hook.EndsWith('.Compress')) { '--compress' } else { '--extract' }
            if ($mode -ne 'Player' -or $command -ne "`"$target\zipwiz-shell.exe`" $action `"%1`"") {
                throw "Unexpected Explorer registration at $hook."
            }
        }
        if ($progId -notin (Get-Item -LiteralPath $association).GetValueNames()) { throw 'Setup omitted .zwz Open with registration.' }
        $open = (Get-Item -LiteralPath "$classes\$progId\shell\open\command").GetValue('')
        if ($open -ne "`"$target\zipwiz-desktop.exe`" `"%1`"") { throw 'Setup registered the wrong .zwz document handler.' }
        Remove-TestInstall
        for ($attempt = 0; $attempt -lt 50 -and (Test-Path -LiteralPath $target); $attempt++) { Start-Sleep -Milliseconds 100 }
        foreach ($item in ($hooks + "$classes\$progId" + $shortcut + $target)) {
            if (Test-Path -LiteralPath $item) { throw "Uninstall left a ZipWiz item at $item." }
        }
        if ((Test-Path -LiteralPath $association) -and $progId -in (Get-Item -LiteralPath $association).GetValueNames()) {
            throw 'Uninstall left its .zwz handler registered.'
        }
        $removed = Get-UserPathState
        if ($removed.Value -cne $previous.Value -or $removed.Kind -ne $previous.Kind) { throw 'Uninstall did not restore the existing user PATH.' }
        Write-Output 'Verified installed ZipWiz binaries, Explorer registrations, PATH and uninstall on a fresh runner.'
    } catch {
        $failure = $true
        throw
    } finally {
        try { Remove-TestInstall } catch {
            if (-not $failure) { throw }
            Write-Warning "ZipWiz test uninstall also failed: $_"
        }
    }
}

try {
    $cli = Join-Path $scratch.FullName 'cli'
    $portable = Join-Path $scratch.FullName 'portable'
    Expand-Archive -LiteralPath (Join-Path $out "zipwiz-windows-$Arch-cli.zip") -DestinationPath $cli
    Expand-Archive -LiteralPath (Join-Path $out "zipwiz-windows-$Arch-portable.zip") -DestinationPath $portable
    if (Test-Path -LiteralPath (Join-Path $cli 'zipwiz-desktop.exe')) { throw 'CLI archive contains the desktop UI.' }
    $needsRuntime = Get-ChildItem -LiteralPath $cli, $portable -Recurse -File |
        Where-Object Extension -In '.exe', '.dll' | Select-String -SimpleMatch 'vcruntime140', 'msvcp140' -List
    if ($needsRuntime) { throw "A fresh Windows cannot start these, the Visual C++ runtime is missing: $($needsRuntime.Filename)" }
    Test-Cli $cli -VerifyVectors
    Test-Cli $portable -Full
    Test-InstallScript
    Test-ShellBatch $portable '--compress'
    Test-ShellBatch $portable '--extract'
    $setup = Join-Path $out "zipwiz-windows-$Arch-setup.exe"
    $stream = [IO.File]::OpenRead($setup)
    try {
        if ($stream.ReadByte() -ne 0x4d -or $stream.ReadByte() -ne 0x5a) {
            throw 'The packaged Windows setup is missing its PE signature.'
        }
    } finally {
        $stream.Dispose()
    }
    Write-Output 'Verified both Windows portable packages and the grouped Explorer selection.'
    if ($VerifyInstalled) { Test-InstalledPackage $setup }
} finally {
    for ($attempt = 0; $attempt -lt 12; $attempt++) {
        try {
            $scratch.Delete($true)
            break
        } catch {
            if ($attempt -eq 11) { Write-Warning "Could not remove the test directory $($scratch.FullName): $_" }
            else { Start-Sleep -Milliseconds 250 }
        }
    }
}
