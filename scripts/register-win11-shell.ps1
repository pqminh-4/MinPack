<#
.SYNOPSIS
    Registers or unregisters MinPack's Windows 11 top-level Explorer Context Menu
    (IExplorerCommand COM DLL via Sparse Package) or fallback HKCU classic menu.
#>
param(
    [switch]$Uninstall,
    [switch]$ClassicOnly,
    [string]$BinDir = (Join-Path $PSScriptRoot "..\target\release")
)

$ErrorActionPreference = "Stop"
$BinDir = (Resolve-Path $BinDir).Path
$MpkCli = Join-Path $BinDir "mpk.exe"
$ShellDll = Join-Path $BinDir "minpack_shell_win.dll"
$Manifest = Join-Path $PSScriptRoot "..\crates\minpack-shell-win\sparse\AppxManifest.xml"

if ($Uninstall) {
    if (Test-Path $MpkCli) { & $MpkCli shell uninstall }
    $pkg = Get-AppxPackage -Name "MinPack.ShellExtension" -ErrorAction SilentlyContinue
    if ($pkg) {
        Remove-AppxPackage -Package $pkg.PackageFullName
        Write-Host "Removed Windows 11 Sparse Shell Package." -ForegroundColor Green
    }
    exit 0
}

if ($ClassicOnly -or -not (Test-Path $ShellDll)) {
    Write-Host "Registering HKCU Explorer Context Menu via mpk.exe..." -ForegroundColor Cyan
    & $MpkCli shell install
    exit 0
}

Write-Host "Registering Windows 11 IExplorerCommand COM DLL ($ShellDll)..." -ForegroundColor Cyan
# Note: Windows 11 Sparse Package requires Developer Mode enabled or a trusted code-signing certificate.
Add-AppxPackage -Register $Manifest -ExternalLocation $BinDir
Write-Host "Registered MinPack Windows 11 Context Menu! Restart Explorer if it does not appear immediately." -ForegroundColor Green
