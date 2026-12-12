[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Version,
    [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64',
    [Parameter(Mandatory)] [string] $OutputDir
)

$ErrorActionPreference = 'Stop'
$out = (Resolve-Path -LiteralPath $OutputDir).Path
$scratch = [IO.Directory]::CreateTempSubdirectory('zipwiz-package-test-')
$cliSmoke = Join-Path $PSScriptRoot '../test-cli.py'
function Test-Cli([string] $Directory, [switch] $Full) {
    $bin = Join-Path $Directory 'zipwiz.exe'
    if ($Full) {
        & python $cliSmoke $bin $Version (Join-Path $Directory 'backends/7zip/7z.exe')
    } else {
        & python $cliSmoke $bin $Version
    }
    if ($LASTEXITCODE -ne 0) { throw "Packaged ZipWiz CLI failed in $Directory." }
    if (-not (Test-Path -LiteralPath (Join-Path $Directory 'THIRD-PARTY-NOTICES.txt') -PathType Leaf)) {
        throw 'Third-party notices are missing.'
    }
}

function Test-ShellBatch([string] $Portable) {
    $folder = New-Item -ItemType Directory (Join-Path $scratch.FullName 'shell-fixture')
    $helper = Join-Path $folder 'zipwiz-shell.exe'
    Copy-Item -LiteralPath (Join-Path $Portable 'zipwiz-shell.exe') -Destination $helper
    $csc = Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    & $csc /nologo /target:winexe /platform:anycpu "/out:$folder\zipwiz-desktop.exe" (Join-Path $PSScriptRoot 'ShellFixture.cs')
    if ($LASTEXITCODE -ne 0) { throw 'Could not compile the Explorer launcher smoke fixture.' }
    $files = @('first test.txt', 'Ångström & 100%.txt', 'folder with spaces') |
        ForEach-Object { Join-Path $folder $_ }
    $workers = foreach ($file in $files) {
        Start-Process -FilePath $helper -ArgumentList @('--compress', ('"' + $file + '"')) -WindowStyle Hidden -PassThru
    }
    foreach ($worker in $workers) {
        if (-not $worker.WaitForExit(8000)) { throw 'Explorer launcher did not finish.' }
        if ($worker.ExitCode -ne 0) { throw 'Explorer launcher returned a failure.' }
    }
    $receipt = @()
    for ($attempt = 0; $attempt -lt 50; $attempt++) {
        $receipt = @(Get-ChildItem -LiteralPath $folder -Filter '*.args')
        if ($receipt.Count -gt 0) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($receipt.Count -ne 1) { throw 'Three Explorer launches must produce one desktop selection.' }
    $forwarded = @(Get-Content -LiteralPath $receipt[0].FullName -Encoding utf8)
    if ($forwarded.Count -ne 5 -or $forwarded[0] -ne '--compress' -or $forwarded[1] -ne '--' -or
        (Compare-Object @($files | Sort-Object) @($forwarded[2..4] | Sort-Object))) {
        throw 'The Explorer launcher did not preserve the full selection.'
    }
}

try {
    $cli = Join-Path $scratch.FullName 'cli'
    $portable = Join-Path $scratch.FullName 'portable'
    Expand-Archive -LiteralPath (Join-Path $out "zipwiz-windows-$Arch-cli.zip") -DestinationPath $cli
    Expand-Archive -LiteralPath (Join-Path $out "zipwiz-windows-$Arch-portable.zip") -DestinationPath $portable
    if (Test-Path -LiteralPath (Join-Path $cli 'zipwiz-desktop.exe')) { throw 'CLI archive contains the desktop UI.' }
    Test-Cli $cli
    Test-Cli $portable -Full
    Test-ShellBatch $portable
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
} finally {
    $scratch.Delete($true)
}
