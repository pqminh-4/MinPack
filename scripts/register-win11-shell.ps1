<#
.SYNOPSIS
    Registers or unregisters MinPack's Windows 11 top-level Explorer Context Menu
    (IExplorerCommand COM DLL via Sparse Package) with automatic fallback to clean
    cascading HKCU classic menu on Windows 10 or when Developer Mode is disabled.
#>
param(
    [switch]$Uninstall,
    [switch]$ClassicOnly,
    [string]$BinDir = ""
)

$ErrorActionPreference = "Stop"

# Auto-detect portable/installed flat layout vs repository dev layout
if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if (Test-Path (Join-Path $PSScriptRoot "minpack_shell_win.dll")) {
        $BinDir = $PSScriptRoot
    } else {
        $BinDir = Join-Path $PSScriptRoot "..\target\release"
    }
}

$BinDir = (Resolve-Path $BinDir).Path
$MpkCli = Join-Path $BinDir "mpk.exe"
$ShellDll = Join-Path $BinDir "minpack_shell_win.dll"

$ManifestCandidates = @(
    (Join-Path $BinDir "AppxManifest.xml"),
    (Join-Path $PSScriptRoot "AppxManifest.xml"),
    (Join-Path $PSScriptRoot "..\crates\minpack-shell-win\sparse\AppxManifest.xml")
)
$Manifest = $ManifestCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1

function Test-IsWindows11 {
    try {
        $build = [int](Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion" -ErrorAction Stop).CurrentBuildNumber
        return $build -ge 22000
    } catch {
        return $false
    }
}

function Test-DeveloperModeEnabled {
    try {
        $val = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock" -ErrorAction Stop).AllowDevelopmentWithoutDevLicense
        return ($val -eq 1)
    } catch {
        return $false
    }
}

function Register-ClassicMenu {
    if (-not (Test-Path $MpkCli)) {
        throw "mpk.exe not found in '$BinDir'."
    }
    Write-Host "Registering clean cascading HKCU Explorer Context Menu via mpk.exe..." -ForegroundColor Cyan
    & $MpkCli shell install
    if ($LASTEXITCODE -ne 0) {
        throw "mpk.exe shell install failed with exit code $LASTEXITCODE."
    }
    Write-Host "Registered MinPack HKCU Context Menu successfully." -ForegroundColor Green
}

if ($Uninstall) {
    if (Test-Path $MpkCli) {
        & $MpkCli shell uninstall
        if ($LASTEXITCODE -ne 0) {
            Write-Warning "mpk.exe shell uninstall returned exit code $LASTEXITCODE."
        }
    }
    $pkgs = @(Get-AppxPackage -Name "MinPack.ShellExtension" -ErrorAction SilentlyContinue)
    if ($pkgs.Count -gt 0) {
        $pkgs | Remove-AppxPackage
        Write-Host "Removed Windows 11 Sparse Shell Package." -ForegroundColor Green
    } else {
        Write-Host "No Windows 11 Sparse Shell Package was installed." -ForegroundColor DarkGray
    }
    exit 0
}

if ($ClassicOnly -or -not (Test-Path $ShellDll) -or -not $Manifest) {
    Register-ClassicMenu
    exit 0
}

if (-not (Test-IsWindows11)) {
    Write-Host "Windows 10 detected; registering classic HKCU cascading context menu..." -ForegroundColor Yellow
    Register-ClassicMenu
    exit 0
}

if (-not (Test-DeveloperModeEnabled)) {
    Write-Warning "Windows Developer Mode is disabled; unsigned Sparse Package registration requires Developer Mode. Falling back to clean HKCU cascading menu."
    Register-ClassicMenu
    exit 0
}

# Validate AppxManifest.xml before passing to Add-AppxPackage
try {
    [xml]$null = Get-Content -LiteralPath $Manifest -Raw -Encoding UTF8
} catch {
    throw "Invalid AppxManifest.xml at '$Manifest': $_"
}

Write-Host "Registering Windows 11 IExplorerCommand COM DLL ($ShellDll)..." -ForegroundColor Cyan
try {
    $existing = @(Get-AppxPackage -Name "MinPack.ShellExtension" -ErrorAction SilentlyContinue)
    if ($existing.Count -gt 0) {
        $existing | Remove-AppxPackage
    }
    Add-AppxPackage -Register $Manifest -ExternalLocation $BinDir
    Write-Host "Registered MinPack Windows 11 Top-Level Context Menu! Restart Explorer if it does not appear immediately." -ForegroundColor Green
} catch {
    Write-Warning "Sparse Package registration failed ($($_.Exception.Message)). Falling back to HKCU cascading context menu..."
    Register-ClassicMenu
}
