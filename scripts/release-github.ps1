<#
.SYNOPSIS
    1-Command Automated Release Pipeline for MinPack (Pure Rust Iced 0.14):
    - Updates workspace version & runs `cargo test --workspace`
    - Builds Release `MinPack.exe`, `mpk.exe`, `minpack_shell_win.dll`, and 1-file `MinPack_X.Y.Z_x64-setup.exe`
    - Packages `MinPack-vX.Y.Z-windows-x64-portable.zip`
    - Generates bilingual `latest.json` (Dual SHA-256 + BLAKE3) & Ed25519 signature `latest.json.sig`
    - Publishes GitHub Release via `gh release create --latest`
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$NotesVi = "- Cải tiến hiệu năng lõi nén đa nhân Rust và nâng cấp hệ thống Tự động Cập nhật an toàn Ed25519.",
    [string]$NotesEn = "- Multi-core Rust engine improvements and Ed25519-signed Auto-Update release.",
    [string]$Repo = "pqminh-4/MinPack",
    [string]$KeyPath = (Join-Path $env:USERPROFILE ".minpack-signing\release.key"),
    [switch]$SkipTests,
    [switch]$SkipGitPush
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $Root

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be strict SemVer X.Y.Z (got '$Version')"
}
if (-not (Test-Path $KeyPath)) {
    throw "Ed25519 private signing key not found at '$KeyPath'. Run: cargo run -p minpack-cli -- release-keygen"
}

Write-Host "=== [1/7] Checking GitHub CLI auth ===" -ForegroundColor Cyan
gh auth status | Out-Null
if ($LASTEXITCODE -ne 0) { throw "GitHub CLI not authenticated. Run 'gh auth login'." }

Write-Host "=== [2/7] Updating workspace version to $Version ===" -ForegroundColor Cyan
$cargoTomlPath = Join-Path $Root "Cargo.toml"
$cargoToml = Get-Content $cargoTomlPath -Raw -Encoding UTF8
$cargoToml = [regex]::Replace($cargoToml, '(?m)^version = "[^"]+"', "version = `"$Version`"", 1)
[System.IO.File]::WriteAllText($cargoTomlPath, $cargoToml, (New-Object System.Text.UTF8Encoding($false)))

$manifestXmlPath = Join-Path $Root "crates\minpack-shell-win\sparse\AppxManifest.xml"
$manifestXml = Get-Content $manifestXmlPath -Raw -Encoding UTF8
$manifestXml = [regex]::Replace($manifestXml, 'Version="[^"]+"', "Version=`"$Version.0`"", 1)
[System.IO.File]::WriteAllText($manifestXmlPath, $manifestXml, (New-Object System.Text.UTF8Encoding($false)))

if (-not $SkipTests) {
    Write-Host "=== [3/7] Running cargo test --workspace ===" -ForegroundColor Cyan
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "Workspace tests failed!" }
}

Write-Host "=== [4/7] Building Release binaries (MinPack.exe, mpk.exe, minpack_shell_win.dll) ===" -ForegroundColor Cyan
cargo build --release -p minpack-ui -p minpack-cli -p minpack-shell-win
if ($LASTEXITCODE -ne 0) { throw "Release build failed!" }

Write-Host "=== [5/7] Staging Portable ZIP & Building 1-File Pure-Rust Setup ===" -ForegroundColor Cyan
$stageRoot = Join-Path $Root "target\release-stage-v$Version"
$bundleDir = Join-Path $stageRoot "bundle"
if (Test-Path $stageRoot) { Remove-Item -Recurse -Force $stageRoot }
New-Item -ItemType Directory -Force -Path (Join-Path $bundleDir "icons") | Out-Null

$relDir = Join-Path $Root "target\release"
Copy-Item (Join-Path $relDir "MinPack.exe") $bundleDir
Copy-Item (Join-Path $relDir "mpk.exe") $bundleDir
Copy-Item (Join-Path $relDir "minpack_shell_win.dll") $bundleDir
Copy-Item (Join-Path $Root "crates\minpack-shell-win\sparse\AppxManifest.xml") $bundleDir
Copy-Item (Join-Path $Root "crates\minpack-shell-win\sparse\icons\*") (Join-Path $bundleDir "icons")
Copy-Item (Join-Path $Root "scripts\register-win11-shell.ps1") $bundleDir
Copy-Item (Join-Path $Root "README.md") $bundleDir

$zipName = "MinPack-v$Version-windows-x64-portable.zip"
$zipPath = Join-Path $stageRoot $zipName
Compress-Archive -Path "$bundleDir\*" -DestinationPath $zipPath -CompressionLevel Optimal -Force

# Build 1-file pure-Rust setup embedding the Zstd-compressed bundle
$env:MINPACK_SETUP_PAYLOAD_DIR = $bundleDir
cargo build --release -p minpack-setup
$setupBuildExit = $LASTEXITCODE
Remove-Item Env:MINPACK_SETUP_PAYLOAD_DIR -ErrorAction SilentlyContinue
if ($setupBuildExit -ne 0) { throw "minpack-setup release build failed!" }

$setupName = "MinPack_${Version}_x64-setup.exe"
$setupPath = Join-Path $stageRoot $setupName
Copy-Item (Join-Path $relDir "minpack-setup.exe") $setupPath

$exePath = Join-Path $stageRoot "MinPack.exe"
$cliPath = Join-Path $stageRoot "mpk.exe"
Copy-Item (Join-Path $relDir "MinPack.exe") $exePath
Copy-Item (Join-Path $relDir "mpk.exe") $cliPath

Write-Host "=== [6/7] Generating latest.json (Dual SHA-256 + BLAKE3) & Ed25519 latest.json.sig ===" -ForegroundColor Cyan
$mpkBin = Join-Path $relDir "mpk.exe"
$hSetup = (& $mpkBin release-hash $setupPath) | ConvertFrom-Json
$hZip   = (& $mpkBin release-hash $zipPath)   | ConvertFrom-Json
$hExe   = (& $mpkBin release-hash $exePath)   | ConvertFrom-Json
$hCli   = (& $mpkBin release-hash $cliPath)   | ConvertFrom-Json

$tag = "v$Version"
$baseDl = "https://github.com/$Repo/releases/download/$tag"
$publishedAt = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")

$manifestObj = [ordered]@{
    schemaVersion       = 1
    version             = $Version
    publishedAt         = $publishedAt
    minSupportedVersion = "0.1.0"
    releaseUrl          = "https://github.com/$Repo/releases/tag/$tag"
    notesVi             = $NotesVi
    notesEn             = $NotesEn
    artifacts           = [ordered]@{
        windowsX64Setup       = [ordered]@{
            url       = "$baseDl/$setupName"
            fileName  = $setupName
            sha256    = $hSetup.sha256
            blake3    = $hSetup.blake3
            sizeBytes = [int64]$hSetup.sizeBytes
        }
        windowsX64PortableZip = [ordered]@{
            url       = "$baseDl/$zipName"
            fileName  = $zipName
            sha256    = $hZip.sha256
            blake3    = $hZip.blake3
            sizeBytes = [int64]$hZip.sizeBytes
        }
        windowsX64PortableExe = [ordered]@{
            url       = "$baseDl/MinPack.exe"
            fileName  = "MinPack.exe"
            sha256    = $hExe.sha256
            blake3    = $hExe.blake3
            sizeBytes = [int64]$hExe.sizeBytes
        }
    }
}

$manifestJsonPath = Join-Path $stageRoot "latest.json"
$manifestSigPath  = Join-Path $stageRoot "latest.json.sig"
$manifestJsonText = ($manifestObj | ConvertTo-Json -Depth 6)
[System.IO.File]::WriteAllText($manifestJsonPath, $manifestJsonText, (New-Object System.Text.UTF8Encoding($false)))

& $mpkBin release-sign --manifest $manifestJsonPath --key $KeyPath --out $manifestSigPath
if ($LASTEXITCODE -ne 0) { throw "Failed to Ed25519-sign latest.json!" }

$sumsPath = Join-Path $stageRoot "SHA256SUMS.txt"
$sumsLines = @(
    "$($hSetup.sha256)  $setupName",
    "$($hZip.sha256)  $zipName",
    "$($hExe.sha256)  MinPack.exe",
    "$($hCli.sha256)  mpk.exe"
)
[System.IO.File]::WriteAllText($sumsPath, ($sumsLines -join "`n") + "`n", [System.Text.Encoding]::ASCII)

$notesPath = Join-Path $stageRoot "RELEASE_NOTES.md"
$releaseMd = @"
## 🚀 MinPack $tag — Native Rust Iced 0.14 (DirectX 12 • 0% WebView2)

### ✨ Điểm nổi bật (Tiếng Việt)
$NotesVi

### ✨ Highlights (English)
$NotesEn

---

### 📦 Tệp đính kèm (Windows 10/11 64-bit)
- **`$setupName`** *(Khuyên dùng — 0 UAC, 0 NSIS, 0% WebView2)*: Bộ cài đặt & gỡ cài đặt 1 tệp thuần Rust (**Native Iced 0.14 `tiny-skia` • Frameless COSMIC Aurora + Windows 11 Mica/Acrylic**) hỗ trợ song ngữ VI/EN, đổi Sáng/Tối, tùy chỉnh thư mục/phím tắt/PATH/Menu chuột phải, tiến độ giải nén Zstd trực tiếp và tự nâng cấp giữ nguyên cấu hình.
- **`$zipName`**: Bộ Portable đầy đủ (`MinPack.exe`, `mpk.exe`, `minpack_shell_win.dll`, `AppxManifest.xml`, `register-win11-shell.ps1`).
- **`MinPack.exe`** & **`mpk.exe`**: Tệp chạy độc lập.
- **`latest.json`** + **`latest.json.sig`**: Manifest song ngữ VI/EN đã ký số **Ed25519** + kiểm chứng **SHA-256 & BLAKE3** cho hệ thống Tự động Cập nhật trong ứng dụng.

### 🔐 SHA-256 Checksums
``````text
$($sumsLines -join "`n")
``````
"@
[System.IO.File]::WriteAllText($notesPath, $releaseMd, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "=== [7/7] Committing, pushing & publishing GitHub Release $tag ===" -ForegroundColor Cyan
if (-not $SkipGitPush) {
    git add -A
    $dirty = git status --porcelain
    if ($dirty) {
        git commit -m "release: MinPack $tag (Native Iced Frameless Mica Setup UI + Ed25519 Auto-Update)"
    }
    git push origin main
    if ($LASTEXITCODE -ne 0) { throw "git push failed!" }
}

# Retry briefly if Windows Defender is scanning freshly built .exe files
$published = $false
for ($attempt = 1; $attempt -le 4; $attempt++) {
    gh release create $tag `
        $setupPath `
        $zipPath `
        $exePath `
        $cliPath `
        $manifestJsonPath `
        $manifestSigPath `
        $sumsPath `
        --repo $Repo `
        --title "MinPack $tag — Native Rust Iced 0.14 (Frameless Mica Setup UI + Auto-Update)" `
        --notes-file $notesPath `
        --latest
    if ($LASTEXITCODE -eq 0) {
        $published = $true
        break
    }
    Write-Host "Upload attempt $attempt failed (possible AV scan lock); retrying in 3s..." -ForegroundColor Yellow
    Start-Sleep -Seconds 3
}
if (-not $published) { throw "gh release create failed after retries!" }
Write-Host "`nPublished MinPack $tag successfully: https://github.com/$Repo/releases/tag/$tag" -ForegroundColor Green
