#Requires -Version 5.1
<#
.SYNOPSIS
    Install the NativeView CLI (`nv.exe`) on Windows (x86_64-pc-windows-msvc) with SHA-256 verification.

.DESCRIPTION
    Downloads nv-v<VER>-x86_64-pc-windows-msvc.zip and SHA256SUMS.txt from GitHub Releases,
    verifies the archive using Get-FileHash -Algorithm SHA256, extracts nv.exe into
    NV_INSTALL_DIR (default: $env:LOCALAPPDATA\NativeView\bin), and adds the directory
    to the user PATH idempotently.

.EXAMPLE
    irm https://github.com/nativeview/nativeview/releases/latest/download/nativeview-installer.ps1 | iex

.EXAMPLE
    $env:NV_VERSION = "0.1.0"; .\nativeview-installer.ps1
#>

[CmdletBinding()]
param(
    [string]$Version = $env:NV_VERSION,
    [string]$InstallDir = $env:NV_INSTALL_DIR,
    [string]$BaseUrl = $env:NV_BASE_URL,
    [string]$GitHubApiUrl = $env:NV_GITHUB_API_URL,
    [switch]$Help
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($Help) {
    Write-Output @"
Usage: nativeview-installer.ps1 [-Version <X.Y.Z>] [-InstallDir <dir>] [-BaseUrl <url>] [-Help]

Environment variables:
  NV_VERSION          Release version (default: latest via GitHub API)
  NV_INSTALL_DIR      Install directory (default: `$env:LOCALAPPDATA\NativeView\bin)
  NV_BASE_URL         Base download URL (default: https://github.com/nativeview/nativeview/releases/download)
  NV_GITHUB_API_URL   GitHub latest release API endpoint
"@
    exit 0
}

function Fail([string]$Message) {
    throw "nativeview-installer: error: $Message"
}

function Assert-WindowsX64 {
    if (-not [Environment]::Is64BitOperatingSystem) {
        Fail "32-bit Windows is not supported (requires x86_64-pc-windows-msvc)."
    }
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($arch -ne 'AMD64' -and $env:PROCESSOR_ARCHITEW6432 -ne 'AMD64') {
        Fail "unsupported Windows architecture '$arch' (only x86_64-pc-windows-msvc is currently published)."
    }
}

function Resolve-LatestVersion([string]$ApiUrl) {
    Write-Host "Resolving latest NativeView release from $ApiUrl..."
    $headers = @{ 'User-Agent' = 'nativeview-installer' }
    $resp = Invoke-RestMethod -Uri $ApiUrl -Headers $headers -UseBasicParsing
    if (-not $resp.tag_name) {
        Fail "could not determine latest release tag_name from $ApiUrl"
    }
    return [string]$resp.tag_name
}

function Get-ExpectedChecksum([string]$ChecksumsPath, [string]$AssetName) {
    foreach ($line in Get-Content -Path $ChecksumsPath -Encoding UTF8) {
        $trimmed = $line.Trim()
        if ([string]::IsNullOrWhiteSpace($trimmed) -or $trimmed.StartsWith('#')) {
            continue
        }
        if ($trimmed -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
            $digest = $Matches[1].ToLowerInvariant()
            $file = [System.IO.Path]::GetFileName($Matches[2].Trim())
            if ($file -eq $AssetName) {
                return $digest
            }
        }
    }
    return $null
}

function Add-UserPathIdempotent([string]$Dir) {
    $normalizedTarget = $Dir.TrimEnd('\')
    $currentUserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $entries = @()
    if (-not [string]::IsNullOrWhiteSpace($currentUserPath)) {
        $entries = @($currentUserPath.Split(';') | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    }

    $alreadyPresent = $false
    foreach ($entry in $entries) {
        if ($entry.TrimEnd('\').Equals($normalizedTarget, [System.StringComparison]::OrdinalIgnoreCase)) {
            $alreadyPresent = $true
            break
        }
    }

    if (-not $alreadyPresent) {
        $newPath = if ($entries.Count -gt 0) {
            ($entries + $normalizedTarget) -join ';'
        } else {
            $normalizedTarget
        }
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        Write-Host "Added $normalizedTarget to User PATH."
    }

    # Ensure current session PATH also includes the install directory.
    $sessionEntries = @()
    if (-not [string]::IsNullOrWhiteSpace($env:Path)) {
        $sessionEntries = @($env:Path.Split(';') | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    }
    $inSession = $false
    foreach ($entry in $sessionEntries) {
        if ($entry.TrimEnd('\').Equals($normalizedTarget, [System.StringComparison]::OrdinalIgnoreCase)) {
            $inSession = $true
            break
        }
    }
    if (-not $inSession) {
        $env:Path = if ($sessionEntries.Count -gt 0) {
            "$normalizedTarget;$env:Path"
        } else {
            $normalizedTarget
        }
    }
}

Assert-WindowsX64

if ([string]::IsNullOrWhiteSpace($BaseUrl)) {
    $BaseUrl = 'https://github.com/nativeview/nativeview/releases/download'
}
$BaseUrl = $BaseUrl.TrimEnd('/')

if ([string]::IsNullOrWhiteSpace($GitHubApiUrl)) {
    $GitHubApiUrl = 'https://api.github.com/repos/nativeview/nativeview/releases/latest'
}

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        Fail "LOCALAPPDATA is unset; specify -InstallDir or NV_INSTALL_DIR."
    }
    $InstallDir = Join-Path $env:LOCALAPPDATA 'NativeView\bin'
}

# Ensure TLS 1.2+ on Windows PowerShell 5.1.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # PowerShell Core / .NET 6+ configures TLS automatically.
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = Resolve-LatestVersion -ApiUrl $GitHubApiUrl
}

$Version = $Version.Trim()
if ($Version.StartsWith('v')) {
    $Version = $Version.Substring(1)
}
if ($Version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$') {
    Fail "invalid semver version '$Version'"
}

$Triple = 'x86_64-pc-windows-msvc'
$ArchiveName = "nv-v$Version-$Triple.zip"
$ReleaseUrl = "$BaseUrl/v$Version"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("nv-installer-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $SumsPath = Join-Path $TmpDir 'SHA256SUMS.txt'
    $ArchivePath = Join-Path $TmpDir $ArchiveName
    $ExtractDir = Join-Path $TmpDir 'extract'

    Write-Host "Downloading SHA256SUMS.txt for v$Version..."
    Invoke-WebRequest -Uri "$ReleaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing

    $ExpectedSha = Get-ExpectedChecksum -ChecksumsPath $SumsPath -AssetName $ArchiveName
    if ([string]::IsNullOrWhiteSpace($ExpectedSha)) {
        Fail "checksum entry for $ArchiveName not found in SHA256SUMS.txt"
    }

    Write-Host "Downloading $ArchiveName..."
    Invoke-WebRequest -Uri "$ReleaseUrl/$ArchiveName" -OutFile $ArchivePath -UseBasicParsing

    $ActualSha = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($ActualSha -ne $ExpectedSha) {
        Fail "SHA-256 verification failed for $ArchiveName: expected $ExpectedSha, got $ActualSha"
    }
    Write-Host "Verified SHA-256 ($ActualSha)"

    Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force

    $NvExe = Get-ChildItem -Path $ExtractDir -Filter 'nv.exe' -File -Recurse | Select-Object -First 1
    if (-not $NvExe) {
        Fail "extracted archive $ArchiveName does not contain nv.exe"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $DestExe = Join-Path $InstallDir 'nv.exe'
    $StageExe = Join-Path $InstallDir (".nv.exe.tmp." + $PID)
    Copy-Item -Path $NvExe.FullName -Destination $StageExe -Force
    Move-Item -Path $StageExe -Destination $DestExe -Force

    Add-UserPathIdempotent -Dir $InstallDir

    Write-Host "Installed nv v$Version to $DestExe"
} finally {
    if (Test-Path -Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
