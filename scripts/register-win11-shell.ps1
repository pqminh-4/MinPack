<#
.SYNOPSIS
    Registers or unregisters MinPack's Windows 11 top-level Explorer Context Menu
    (IExplorerCommand COM DLL via Sparse Package) with true fallback to clean
    cascading HKCU classic menu (never creating duplicate Explorer entries).
#>
param(
    [switch]$Uninstall,
    [switch]$ClassicOnly,
    [string]$BinDir = ""
)

$ErrorActionPreference = "Stop"

# Ensure Appx cmdlets work on both Windows PowerShell 5.1 and PowerShell 7+ (pwsh)
if ($PSVersionTable.PSEdition -eq "Core") {
    try {
        Import-Module Appx -UseWindowsPowerShell -WarningAction SilentlyContinue -ErrorAction SilentlyContinue
    } catch {
        # Handled gracefully below by classic fallback
    }
}

# Auto-detect portable/installed flat layout vs repository dev layout
if ([string]::IsNullOrWhiteSpace($BinDir)) {
    if (Test-Path (Join-Path $PSScriptRoot "minpack_shell_win.dll")) {
        $BinDir = $PSScriptRoot
    } else {
        $BinDir = Join-Path $PSScriptRoot "..\target\release"
    }
}

$BinDir = (Resolve-Path $BinDir).Path
$GuiExe = Join-Path $BinDir "MinPack.exe"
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

function Remove-ClassicMenuKeys {
    foreach ($sub in @(
        "HKCU:\Software\Classes\*\shell\MinPack",
        "HKCU:\Software\Classes\*\shell\MinPackMenu",
        "HKCU:\Software\Classes\Directory\shell\MinPack",
        "HKCU:\Software\Classes\Directory\shell\MinPackMenu"
    )) {
        if (Test-Path $sub) {
            Remove-Item -Path $sub -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    $sfaRoot = "HKCU:\Software\Classes\SystemFileAssociations"
    if (Test-Path $sfaRoot) {
        Get-ChildItem -Path $sfaRoot -ErrorAction SilentlyContinue | ForEach-Object {
            foreach ($name in @("MinPack", "MinPackMenu")) {
                $k = Join-Path $_.PSPath "shell\$name"
                if (Test-Path $k) {
                    Remove-Item -Path $k -Recurse -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }
}

function Register-ClassicMenu {
    if (-not (Test-Path $GuiExe)) {
        throw "MinPack.exe not found in '$BinDir'."
    }
    if (-not (Test-Path $MpkCli)) {
        throw "mpk.exe not found in '$BinDir'."
    }
    Write-Host "Registering clean cascading HKCU Explorer Context Menu via mpk.exe..." -ForegroundColor Cyan
    & $MpkCli shell install --app-exe $GuiExe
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
    Remove-ClassicMenuKeys
    $pkgs = @(Get-AppxPackage -Name "MinPack.ShellExtension" -ErrorAction SilentlyContinue)
    if ($pkgs.Count -gt 0) {
        $pkgs | Remove-AppxPackage
        Write-Host "Removed Windows 11 Sparse Shell Package." -ForegroundColor Green
    } else {
        Write-Host "No Windows 11 Sparse Shell Package was installed." -ForegroundColor DarkGray
    }
    exit 0
}

if (-not (Test-Path $GuiExe)) {
    throw "MinPack.exe not found in '$BinDir'. Build release binaries before registering shell integration."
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
    # Remove classic HKCU menu keys so Windows 11 Explorer never displays duplicate entries
    Remove-ClassicMenuKeys
    Write-Host "Registered MinPack Windows 11 Top-Level Context Menu! Restart Explorer if it does not appear immediately." -ForegroundColor Green
} catch {
    Write-Warning "Sparse Package registration failed ($($_.Exception.Message)). Falling back to HKCU cascading context menu..."
    Register-ClassicMenu
}
