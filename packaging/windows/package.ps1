[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Version,
    [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64',
    [Parameter(Mandatory)] [string] $BinaryDir,
    [Parameter(Mandatory)] [string] $NoticesDir,
    [Parameter(Mandatory)] [string] $BackendDir,
    [Parameter(Mandatory)] [string] $OutputDir,
    [string] $Compiler
)

$ErrorActionPreference = 'Stop'
if ($Version -cnotmatch '^\d+\.\d+\.\d+$') { throw 'Expected a semantic version.' }
if (-not $Compiler) {
    $programDirs = @([Environment]::GetFolderPath('ProgramFilesX86'), [Environment]::GetFolderPath('ProgramFiles'), $env:ProgramW6432)
    foreach ($directory in ($programDirs | Where-Object { $_ } | Select-Object -Unique)) {
        $candidate = Join-Path $directory 'Inno Setup 6/ISCC.exe'
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $Compiler = $candidate
            break
        }
    }
    if (-not $Compiler) { throw 'Inno Setup 6.6 or later is required. Pass its ISCC.exe path with -Compiler.' }
}
$compilerFile = Get-Item -LiteralPath $Compiler
$compilerVersion = [version]$compilerFile.VersionInfo.FileVersionRaw
if ($compilerVersion -lt [version]'6.6') { throw "Inno Setup 6.6 or later is required, found $compilerVersion." }
$Compiler = $compilerFile.FullName
Write-Host "Using Inno Setup $compilerVersion at $Compiler."

$out = New-Item -ItemType Directory -Force -Path $OutputDir
$binaries = (Resolve-Path -LiteralPath $BinaryDir).Path
$notices = (Resolve-Path -LiteralPath $NoticesDir).Path
$backend = (Resolve-Path -LiteralPath $BackendDir).Path
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$work = [IO.Directory]::CreateTempSubdirectory('zipwiz-package-')
$cli = New-Item -ItemType Directory (Join-Path $work.FullName 'cli')
$full = New-Item -ItemType Directory (Join-Path $work.FullName 'desktop')
try {
    foreach ($file in 'LICENSE', 'NOTICE') {
        $path = Join-Path $root $file
        if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination $cli }
    }
    foreach ($file in 'THIRD-PARTY-NOTICES.txt', 'COPYRIGHT-library.html') {
        Copy-Item -LiteralPath (Join-Path $notices $file) -Destination $cli
    }
    Copy-Item -LiteralPath (Join-Path $binaries 'zipwiz.exe') -Destination $cli
    Get-ChildItem -LiteralPath $cli -File | Copy-Item -Destination $full
    Copy-Item -LiteralPath (Join-Path $binaries 'zipwiz-desktop.exe') -Destination $full
    Copy-Item -LiteralPath (Join-Path $root 'site/assets/zipwiz.ico') -Destination (Join-Path $full 'zipwiz.ico')
    $backendTarget = New-Item -ItemType Directory -Force (Join-Path $full 'backends/7zip')
    Get-ChildItem -LiteralPath $backend -Force | Copy-Item -Destination $backendTarget -Recurse
    if (-not (Test-Path -LiteralPath (Join-Path $backendTarget '7z.exe'))) { throw 'Missing staged 7-Zip backend.' }

    $csc = Join-Path $env:SystemRoot 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    $shellSource = (Resolve-Path -LiteralPath (Join-Path $root 'integrations/windows/ZipWizShell.cs')).Path
    & $csc /nologo /target:winexe /platform:anycpu /optimize+ "/out:$full\zipwiz-shell.exe" $shellSource
    if ($LASTEXITCODE -ne 0) { throw 'Windows Explorer launcher compilation failed.' }

    $nativeArch = if ($Arch -eq 'x64') { 'x64compatible' } else { 'arm64' }
    & $Compiler "/DVersion=$Version" "/DArch=$Arch" "/DNativeArch=$nativeArch" "/DPayloadDir=$full" "/DDistDir=$out" (Join-Path $PSScriptRoot 'setup.iss')
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup exited with status $LASTEXITCODE." }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($cli.FullName, (Join-Path $out "zipwiz-windows-$Arch-cli.zip"))
    [IO.Compression.ZipFile]::CreateFromDirectory($full.FullName, (Join-Path $out "zipwiz-windows-$Arch-portable.zip"))
} finally {
    $work.Delete($true)
}
