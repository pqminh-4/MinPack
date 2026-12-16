<#
.SYNOPSIS
    1-Command Automated Release Pipeline for MinPack (Pure Rust Iced 0.14):
    - Verifies clean git state on main branch & GitHub CLI auth
    - Safely updates [workspace.package] version in Cargo.toml & AppxManifest.xml via XML DOM
    - Runs `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings`
    - Builds Release `MinPack.exe`, `mpk.exe`, `minpack_shell_win.dll`, and 1-file `MinPack_X.Y.Z_x64-setup.exe`
    - Packages `MinPack-vX.Y.Z-windows-x64-portable.zip`
    - Generates bilingual Ed25519 v2 `latest.json` (Dual SHA-256 + BLAKE3, keyId, expiresAt, windowsX64CliExe)
      and verifies the signing key matches the embedded public key
    - Publishes atomically via draft GitHub Release -> upload with retry -> publish `--latest`
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$NotesVi = "- Cải tiến hiệu năng lõi nén đa nhân Rust, bảo mật kho .mpk v2 và nâng cấp hệ thống Tự động Cập nhật Ed25519 v2.",
    [string]$NotesEn = "- Multi-core Rust engine improvements, hardened .mpk v2 vaults, and Ed25519 v2 signed auto-updates.",
    [string]$NotesViFile = "",
    [string]$NotesEnFile = "",
    [string]$Repo = "pqminh-4/MinPack",
    [string]$KeyPath = (Join-Path $env:USERPROFILE ".minpack-signing\release.key"),
    [string]$KeyId = "main-2026",
    [string]$MinSupportedVersion = "0.2.2",
    [int]$ManifestTtlDays = 180,
    [switch]$SkipTests,
    [switch]$SkipGitPush,
    [switch]$AllowDirty
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ($NotesViFile) {
    $NotesVi = [System.IO.File]::ReadAllText((Resolve-Path $NotesViFile).Path, [System.Text.Encoding]::UTF8).Trim()
}
if ($NotesEnFile) {
    $NotesEn = [System.IO.File]::ReadAllText((Resolve-Path $NotesEnFile).Path, [System.Text.Encoding]::UTF8).Trim()
}

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [string[]]$Arguments = @(),
        [string]$FailureMessage = "Command failed"
    )
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$FailureMessage (exit code $LASTEXITCODE)"
    }
}

Push-Location $Root
try {
    if ($Version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Version must be strict SemVer X.Y.Z (got '$Version')"
    }
    if (-not (Test-Path $KeyPath)) {
        throw "Ed25519 private signing key not found at '$KeyPath'. Run: cargo run -p minpack-cli -- release-keygen"
    }

    Write-Host "=== [1/7] Checking Git cleanliness, branch & GitHub CLI auth ===" -ForegroundColor Cyan
    if (-not $SkipGitPush -and -not $AllowDirty) {
        $branch = (git rev-parse --abbrev-ref HEAD).Trim()
        if ($LASTEXITCODE -ne 0) { throw "Failed to determine current git branch." }
        if ($branch -ne "main") {
            throw "Release must run from 'main' branch (current: '$branch'). Pass -AllowDirty to override."
        }
        $dirty = git status --porcelain
        if ($LASTEXITCODE -ne 0) { throw "Failed to check git status." }
        if ($dirty) {
            throw "Working tree has uncommitted changes. Commit/stash first or pass -AllowDirty."
        }
    }
    gh auth status | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "GitHub CLI not authenticated. Run 'gh auth login'." }

    Write-Host "=== [2/7] Updating workspace version to $Version ===" -ForegroundColor Cyan
    $cargoTomlPath = Join-Path $Root "Cargo.toml"
    $cargoToml = Get-Content -LiteralPath $cargoTomlPath -Raw -Encoding UTF8
    $wsRegex = [regex]'(?ms)(\[workspace\.package\][^\[]*?^version\s*=\s*")[^"]+(")'
    if (-not $wsRegex.IsMatch($cargoToml)) {
        throw "Could not locate [workspace.package] version in Cargo.toml"
    }
    $newCargoToml = $wsRegex.Replace($cargoToml, "`${1}$Version`${2}", 1)
    if ($newCargoToml -ne $cargoToml) {
        [System.IO.File]::WriteAllText($cargoTomlPath, $newCargoToml, (New-Object System.Text.UTF8Encoding($false)))
    }

    # Safely update Identity/@Version via XML DOM only when changed (never raw regex!)
    $manifestXmlPath = Join-Path $Root "crates\minpack-shell-win\sparse\AppxManifest.xml"
    [xml]$appxXml = Get-Content -LiteralPath $manifestXmlPath -Raw -Encoding UTF8
    if ($appxXml.Package.Identity.Version -ne "$Version.0") {
        $appxXml.Package.Identity.Version = "$Version.0"
        $xmlSettings = New-Object System.Xml.XmlWriterSettings
        $xmlSettings.Encoding = New-Object System.Text.UTF8Encoding($false)
        $xmlSettings.Indent = $true
        $xmlSettings.IndentChars = "  "
        $xmlWriter = [System.Xml.XmlWriter]::Create($manifestXmlPath, $xmlSettings)
        try {
            $appxXml.Save($xmlWriter)
        } finally {
            $xmlWriter.Dispose()
        }
        # Re-parse to confirm XML integrity
        [xml]$verifyXml = Get-Content -LiteralPath $manifestXmlPath -Raw -Encoding UTF8
        if ($verifyXml.Package.Identity.Version -ne "$Version.0") {
            throw "AppxManifest.xml Identity Version verification failed."
        }
    }

    # Sync Cargo.lock workspace crate versions before --locked release build
    Invoke-Checked -Exe "cargo" -Arguments @("update", "--workspace") -FailureMessage "cargo update --workspace failed"

    if (-not $SkipTests) {
        Write-Host "=== [3/7] Running cargo clippy & cargo test --workspace ===" -ForegroundColor Cyan
        Invoke-Checked -Exe "cargo" -Arguments @("clippy", "--workspace", "--all-targets", "--", "-D", "warnings") -FailureMessage "Workspace clippy failed"
        Invoke-Checked -Exe "cargo" -Arguments @("test", "--workspace") -FailureMessage "Workspace tests failed"
    }

    Write-Host "=== [4/7] Building Release binaries (MinPack.exe, mpk.exe, minpack_shell_win.dll) ===" -ForegroundColor Cyan
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "--locked", "-p", "minpack-ui", "-p", "minpack-cli", "-p", "minpack-shell-win") -FailureMessage "Release build failed"

    Write-Host "=== [5/7] Staging Portable ZIP & Building 1-File Pure-Rust Setup ===" -ForegroundColor Cyan
    $stageRoot = Join-Path $Root "target\release-stage-v$Version"
    $bundleDir = Join-Path $stageRoot "bundle"
    if (Test-Path $stageRoot) { Remove-Item -Recurse -Force $stageRoot }
    New-Item -ItemType Directory -Force -Path (Join-Path $bundleDir "icons") | Out-Null

    $relDir = Join-Path $Root "target\release"
    Copy-Item (Join-Path $relDir "MinPack.exe") $bundleDir
    Copy-Item (Join-Path $relDir "mpk.exe") $bundleDir
    Copy-Item (Join-Path $relDir "minpack_shell_win.dll") $bundleDir
    Copy-Item $manifestXmlPath $bundleDir
    Copy-Item (Join-Path $Root "crates\minpack-shell-win\sparse\icons\*") (Join-Path $bundleDir "icons")
    Copy-Item (Join-Path $Root "scripts\register-win11-shell.ps1") $bundleDir
    Copy-Item (Join-Path $Root "README.md") $bundleDir

    $zipName = "MinPack-v$Version-windows-x64-portable.zip"
    $zipPath = Join-Path $stageRoot $zipName
    Compress-Archive -Path "$bundleDir\*" -DestinationPath $zipPath -CompressionLevel Optimal -Force

    # Build 1-file pure-Rust setup embedding the Zstd-compressed bundle
    $env:MINPACK_SETUP_PAYLOAD_DIR = $bundleDir
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "--locked", "-p", "minpack-setup") -FailureMessage "minpack-setup release build failed"
    Remove-Item Env:MINPACK_SETUP_PAYLOAD_DIR -ErrorAction SilentlyContinue

    $setupName = "MinPack_${Version}_x64-setup.exe"
    $setupPath = Join-Path $stageRoot $setupName
    Copy-Item (Join-Path $relDir "minpack-setup.exe") $setupPath

    $exePath = Join-Path $stageRoot "MinPack.exe"
    $cliPath = Join-Path $stageRoot "mpk.exe"
    Copy-Item (Join-Path $relDir "MinPack.exe") $exePath
    Copy-Item (Join-Path $relDir "mpk.exe") $cliPath

    Write-Host "=== [6/7] Generating Ed25519 v2 latest.json (Dual SHA-256 + BLAKE3) & latest.json.sig ===" -ForegroundColor Cyan
    $mpkBin = Join-Path $relDir "mpk.exe"

    function Get-ReleaseHash([string]$FilePath) {
        $raw = & $mpkBin release-hash $FilePath
        if ($LASTEXITCODE -ne 0) {
            throw "mpk release-hash failed for '$FilePath' (exit code $LASTEXITCODE)"
        }
        return ($raw | ConvertFrom-Json)
    }

    $hSetup = Get-ReleaseHash $setupPath
    $hZip   = Get-ReleaseHash $zipPath
    $hExe   = Get-ReleaseHash $exePath
    $hCli   = Get-ReleaseHash $cliPath

    $tag = "v$Version"
    $baseDl = "https://github.com/$Repo/releases/download/$tag"
    $nowUtc = [DateTime]::UtcNow
    $publishedAt = $nowUtc.ToString("yyyy-MM-ddTHH:mm:ssZ")
    $expiresAt = $nowUtc.AddDays($ManifestTtlDays).ToString("yyyy-MM-ddTHH:mm:ssZ")

    $manifestObj = [ordered]@{
        schemaVersion       = 2
        keyId               = $KeyId
        version             = $Version
        publishedAt         = $publishedAt
        expiresAt           = $expiresAt
        minSupportedVersion = $MinSupportedVersion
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
            windowsX64CliExe      = [ordered]@{
                url       = "$baseDl/mpk.exe"
                fileName  = "mpk.exe"
                sha256    = $hCli.sha256
                blake3    = $hCli.blake3
                sizeBytes = [int64]$hCli.sizeBytes
            }
        }
    }

    $manifestJsonPath = Join-Path $stageRoot "latest.json"
    $manifestSigPath  = Join-Path $stageRoot "latest.json.sig"
    $manifestJsonText = ($manifestObj | ConvertTo-Json -Depth 6)
    [System.IO.File]::WriteAllText($manifestJsonPath, $manifestJsonText, (New-Object System.Text.UTF8Encoding($false)))

    # `mpk release-sign` signs with Ed25519 v2 domain separation and verifies the key matches RELEASE_PUBLIC_KEYS
    Invoke-Checked -Exe $mpkBin -Arguments @("release-sign", "--manifest", $manifestJsonPath, "--key", $KeyPath, "--out", $manifestSigPath) -FailureMessage "Failed to Ed25519-sign latest.json"

    $sumsPath = Join-Path $stageRoot "SHA256SUMS.txt"
    $sumsLines = @(
        "$($hSetup.sha256)  $setupName",
        "$($hZip.sha256)  $zipName",
        "$($hExe.sha256)  MinPack.exe",
        "$($hCli.sha256)  mpk.exe"
    )
    [System.IO.File]::WriteAllText($sumsPath, ($sumsLines -join "`n") + "`n", [System.Text.Encoding]::ASCII)

    $bt = [char]96
    $fence = "$bt$bt$bt"
    $notesPath = Join-Path $stageRoot "RELEASE_NOTES.md"
    $releaseMd = @"
## MinPack $tag — Native Rust Iced 0.14 (DirectX 12)

### Điểm nổi bật (Tiếng Việt)
$NotesVi

### Highlights (English)
$NotesEn

---

### Tệp đính kèm (Windows 10/11 64-bit)
- **${bt}${setupName}${bt}** *(Khuyên dùng — 0 UAC, 1 tệp thuần Rust)*: Bộ cài đặt & gỡ cài đặt an toàn có manifest bảo vệ tệp người dùng, Restart Manager, khôi phục khi lỗi, File Associations, Windows 11 Sparse Package, và menu chuột phải phân tầng.
- **${bt}${zipName}${bt}**: Bộ Portable đầy đủ (${bt}MinPack.exe${bt}, ${bt}mpk.exe${bt}, ${bt}minpack_shell_win.dll${bt}, ${bt}AppxManifest.xml${bt}, ${bt}register-win11-shell.ps1${bt}).
- **${bt}MinPack.exe${bt}** & **${bt}mpk.exe${bt}**: Tệp chạy độc lập.
- **${bt}latest.json${bt}** + **${bt}latest.json.sig${bt}**: Manifest Ed25519 v2 (${bt}schemaVersion: 2${bt}, ${bt}expiresAt${bt}, ${bt}SHA-256 + BLAKE3${bt}) cho hệ thống Tự động Cập nhật trong ứng dụng.

### SHA-256 Checksums
${fence}text
$($sumsLines -join "`n")
${fence}
"@
    [System.IO.File]::WriteAllText($notesPath, $releaseMd, (New-Object System.Text.UTF8Encoding($false)))

    Write-Host "=== [7/7] Committing, pushing & publishing GitHub Release $tag atomically ===" -ForegroundColor Cyan
    if (-not $SkipGitPush) {
        Invoke-Checked -Exe "git" -Arguments @("add", "Cargo.toml", "Cargo.lock", "crates/minpack-shell-win/sparse/AppxManifest.xml") -FailureMessage "git add failed"
        $staged = git diff --cached --name-only
        if ($staged) {
            Invoke-Checked -Exe "git" -Arguments @("commit", "-m", "release: MinPack $tag") -FailureMessage "git commit failed"
        }
        Invoke-Checked -Exe "git" -Arguments @("push", "origin", "main") -FailureMessage "git push failed"
    }

    # Create DRAFT release first so half-uploaded releases never go live
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $null = & gh release view $tag --repo $Repo 2>&1
    $releaseViewExit = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    if ($releaseViewExit -ne 0) {
        Invoke-Checked -Exe "gh" -Arguments @(
            "release", "create", $tag,
            "--repo", $Repo,
            "--title", "MinPack $tag",
            "--notes-file", $notesPath,
            "--draft"
        ) -FailureMessage "Failed to create draft GitHub release"
    }

    $assets = @($setupPath, $zipPath, $exePath, $cliPath, $manifestJsonPath, $manifestSigPath, $sumsPath)
    $uploaded = $false
    for ($attempt = 1; $attempt -le 4; $attempt++) {
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & gh release upload $tag @assets --repo $Repo --clobber
        $uploadExit = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        if ($uploadExit -eq 0) {
            $uploaded = $true
            break
        }
        Write-Host "Asset upload attempt $attempt failed (possible AV scan lock); retrying in 3s..." -ForegroundColor Yellow
        Start-Sleep -Seconds 3
    }
    if (-not $uploaded) {
        throw "gh release upload failed after retries! Draft release '$tag' remains unpublished."
    }

    Invoke-Checked -Exe "gh" -Arguments @("release", "edit", $tag, "--repo", $Repo, "--draft=false", "--latest") -FailureMessage "Failed to publish GitHub release"
    Write-Host "`nPublished MinPack $tag successfully: https://github.com/$Repo/releases/tag/$tag" -ForegroundColor Green
} finally {
    Remove-Item Env:MINPACK_SETUP_PAYLOAD_DIR -ErrorAction SilentlyContinue
    Pop-Location
}
