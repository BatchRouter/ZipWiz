# Test and build ZipWiz for one Windows system and make its packages. BuildWiz runs this.
# The jobs in build.yml then scan the packages with Microsoft Defender and test them under its protection.
param(
    [Parameter(Mandatory)] [string] $System,
    [Parameter(Mandatory)] [string] $Arch,
    [Parameter(Mandatory)] [string] $Target,
    [Parameter(Mandatory)] [string] $Version
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

$notices = 'target/release-notices'
New-Item -ItemType Directory -Force -Path $notices | Out-Null
& {
    $PSNativeCommandUseErrorActionPreference = $true
    # A fresh Windows does not have the Visual C++ runtime, so the programs bring it along.
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    # A watchdog per test program: a hang fails in minutes and names the test.
    pwsh -NoProfile -File packaging/windows/test-with-watchdog.ps1 -Target $Target
    cargo build --locked --release --target $Target -p zipwiz-cli -p zipwiz-desktop
    python scripts/third-party.py --out "$notices/THIRD-PARTY-NOTICES.txt"
    Copy-Item -LiteralPath (Join-Path (rustc --print sysroot) 'share/doc/rust/COPYRIGHT-library.html') -Destination $notices
    python scripts/stage-7zip.py --platform $System --out target/backend
}

$compiler = & "$env:BUILDWIZ/windows/install-compiler.ps1" -Destination "$env:RUNNER_TEMP/zipwiz-inno"
./packaging/windows/package.ps1 -Version $Version -Arch $Arch -BinaryDir "target/$Target/release" `
    -NoticesDir $notices -BackendDir target/backend -OutputDir dist -Compiler $compiler
& "$env:BUILDWIZ/windows/window.ps1" "target/$Target/release/zipwiz-desktop.exe"
