#Requires -Version 5.1
<#
.SYNOPSIS
Installs the gpk-tui binary on Windows straight from GitHub Releases.
No npm, no Node.js, no Rust toolchain required.

.DESCRIPTION
Downloads gpk-tui-<tag>-windows-<arch>.exe for the current architecture
(x64, x86 or ARM64), installs it as gpk-tui.exe, and adds the install
directory to the user PATH.

.PARAMETER Version
Release tag to install, e.g. v0.1.21. Defaults to the latest release.

.PARAMETER InstallDir
Destination directory. Defaults to %LOCALAPPDATA%\gpk-tui\bin.

.PARAMETER Repo
owner/repo to download from. Defaults to yuuki-kagura/gpk-tui.

.PARAMETER NoPathUpdate
Do not touch the user PATH.

.EXAMPLE
irm https://raw.githubusercontent.com/yuuki-kagura/gpk-tui/main/install.ps1 | iex

.EXAMPLE
.\install.ps1 -Version v0.1.21 -InstallDir C:\tools\gpk-tui
#>
[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "gpk-tui\bin"),
    [string]$Repo = "yuuki-kagura/gpk-tui",
    [switch]$NoPathUpdate
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Get-AssetArch {
    $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture
    switch ($arch) {
        "X64" { "x64" }
        "X86" { "x86" }
        "Arm64" { "arm64" }
        default { throw "install.ps1: unsupported architecture: $arch" }
    }
}

$assetArch = Get-AssetArch

if ($Version -eq "latest") {
    $api = "https://api.github.com/repos/$Repo/releases/latest"
    $release = Invoke-RestMethod -Uri $api -UseBasicParsing
    $tag = $release.tag_name
} else {
    $tag = $Version
    if (-not $tag.StartsWith("v")) { $tag = "v$tag" }
}

$asset = "gpk-tui-$tag-windows-$assetArch.exe"
$url = "https://github.com/$Repo/releases/download/$tag/$asset"

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$target = Join-Path $InstallDir "gpk-tui.exe"

Write-Host "Installing gpk-tui $tag (windows-$assetArch) -> $target"
Invoke-WebRequest -Uri $url -OutFile $target -UseBasicParsing

if (-not $NoPathUpdate) {
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @($userPath -split ";" | Where-Object { $_ -and $_.Trim() -ne "" })
    $already = $entries | Where-Object { $_.TrimEnd("\") -ieq $InstallDir.TrimEnd("\") }
    if (-not $already) {
        $newPath = (@($entries) + $InstallDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        $env:Path = "$env:Path;$InstallDir"
        Write-Host "Added $InstallDir to the user PATH (open a new terminal to use it)."
    }
}

& $target --version
Write-Host "Installed gpk-tui $tag to $target"
