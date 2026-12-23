<#
.SYNOPSIS
    Local Release Preparation, Staging & Tag Trigger Helper for MinPack.
    GitHub Actions (`.github/workflows/release.yml`) is the sole official publisher for
    GitHub Releases and Ed25519 v2 OTA artifacts (`latest.json` + `latest.json.sig`).

    Use this script locally to:
    1. Bump `[workspace.package] version` in `Cargo.toml` and `AppxManifest.xml` (XML DOM)
    2. Verify `CHANGELOG.md` contains a bilingual `## [vX.Y.Z]` section
    3. Run full `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace`
    4. Build & locally stage release binaries, Portable ZIP, and 1-file `minpack-setup.exe`
    5. Optionally (`-TriggerTag`) commit, create tag `vX.Y.Z`, and push to trigger CI release.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [switch]$SkipTests,
    [switch]$AllowDirty,
    [switch]$TriggerTag
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [string[]]$Arguments = @(),
        [string]$FailureMessage = "Command failed"
    )
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $Exe @Arguments
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($code -ne 0) {
        throw "$FailureMessage (exit code $code)"
    }
}

Push-Location $Root
try {
    if ($Version -notmatch '^\d+\.\d+\.\d+$') {
        throw "Version must be strict SemVer X.Y.Z (got '$Version')"
    }
    $tag = "v$Version"

    Write-Host "=== [1/6] Checking Git state & CHANGELOG.md section [$tag] ===" -ForegroundColor Cyan
    if (-not $AllowDirty) {
        $branch = (git rev-parse --abbrev-ref HEAD).Trim()
        if ($LASTEXITCODE -ne 0) { throw "Failed to determine current git branch." }
        if ($TriggerTag -and $branch -ne "main") {
            throw "Tagging a release must run from 'main' branch (current: '$branch'). Pass -AllowDirty to override."
        }
        $dirty = git status --porcelain
        if ($LASTEXITCODE -ne 0) { throw "Failed to check git status." }
        if ($dirty) {
            throw "Working tree has uncommitted changes. Commit/stash first or pass -AllowDirty."
        }
    }

    $changelogPath = Join-Path $Root "CHANGELOG.md"
    if (-not (Test-Path $changelogPath)) {
        throw "CHANGELOG.md not found at '$changelogPath'."
    }
    $changelogRaw = Get-Content -LiteralPath $changelogPath -Raw -Encoding UTF8
    $secPattern = "(?ms)^##\s+\[" + [regex]::Escape($tag) + "\]\s*\r?\n"
    if (-not [regex]::IsMatch($changelogRaw, $secPattern)) {
        throw "CHANGELOG.md is missing required section '## [$tag]' (with '### Tiếng Việt' and '### English')."
    }

    Write-Host "=== [2/6] Syncing workspace version to $Version ===" -ForegroundColor Cyan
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
        [xml]$verifyXml = Get-Content -LiteralPath $manifestXmlPath -Raw -Encoding UTF8
        if ($verifyXml.Package.Identity.Version -ne "$Version.0") {
            throw "AppxManifest.xml Identity Version verification failed."
        }
    }

    Invoke-Checked -Exe "cargo" -Arguments @("update", "--workspace") -FailureMessage "cargo update --workspace failed"

    if (-not $SkipTests) {
        Write-Host "=== [3/6] Running fmt, clippy (-D warnings), and workspace test suite ===" -ForegroundColor Cyan
        Invoke-Checked -Exe "cargo" -Arguments @("fmt", "--all", "--", "--check") -FailureMessage "cargo fmt check failed"
        Invoke-Checked -Exe "cargo" -Arguments @("clippy", "--workspace", "--all-targets", "--", "-D", "warnings") -FailureMessage "Workspace clippy failed"
        Invoke-Checked -Exe "cargo" -Arguments @("test", "--workspace") -FailureMessage "Workspace tests failed"
    }

    Write-Host "=== [4/6] Building Release binaries (MinPack.exe, mpk.exe, minpack_shell_win.dll) ===" -ForegroundColor Cyan
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "--locked", "-p", "minpack-ui", "-p", "minpack-cli", "-p", "minpack-shell-win") -FailureMessage "Release build failed"

    Write-Host "=== [5/6] Local Dry-Run Staging (Portable ZIP & 1-File Pure-Rust Setup) ===" -ForegroundColor Cyan
    $stageRoot = Join-Path $Root "target\release-stage-v$Version"
    $bundleDir = Join-Path $stageRoot "bundle"
    if (Test-Path $stageRoot) { Remove-Item -Recurse -Force $stageRoot }
    New-Item -ItemType Directory -Force -Path (Join-Path $bundleDir "icons") | Out-Null

    $relDir = Join-Path $Root "target\release"
    Copy-Item (Join-Path $relDir "MinPack.exe") $bundleDir
    Copy-Item (Join-Path $relDir "mpk.exe") $bundleDir
    Copy-Item (Join-Path $relDir "minpack_shell_win.dll") $bundleDir
    Copy-Item $manifestXmlPath $bundleDir
    Copy-Item (Join-Path $Root "crates\minpack-ui\assets\icons\32x32.png") (Join-Path $bundleDir "icons")
    Copy-Item (Join-Path $Root "crates\minpack-ui\assets\icons\128x128.png") (Join-Path $bundleDir "icons")
    Copy-Item (Join-Path $Root "scripts\register-win11-shell.ps1") $bundleDir
    Copy-Item (Join-Path $Root "README.md") $bundleDir

    $zipName = "MinPack-v$Version-windows-x64-portable.zip"
    $zipPath = Join-Path $stageRoot $zipName
    Compress-Archive -Path "$bundleDir\*" -DestinationPath $zipPath -CompressionLevel Optimal -Force

    $env:MINPACK_SETUP_PAYLOAD_DIR = $bundleDir
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "--locked", "-p", "minpack-setup") -FailureMessage "minpack-setup release build failed"
    Remove-Item Env:MINPACK_SETUP_PAYLOAD_DIR -ErrorAction SilentlyContinue

    $setupName = "MinPack_${Version}_x64-setup.exe"
    $setupPath = Join-Path $stageRoot $setupName
    Copy-Item (Join-Path $relDir "minpack-setup.exe") $setupPath

    Write-Host "Staged local release artifacts in: $stageRoot" -ForegroundColor Green

    if ($TriggerTag) {
        Write-Host "=== [6/6] Committing version bump & pushing tag $tag (triggers CI release workflow) ===" -ForegroundColor Cyan
        Invoke-Checked -Exe "git" -Arguments @("add", "Cargo.toml", "Cargo.lock", "CHANGELOG.md", "crates/minpack-shell-win/sparse/AppxManifest.xml") -FailureMessage "git add failed"
        $staged = git diff --cached --name-only
        if ($staged) {
            Invoke-Checked -Exe "git" -Arguments @("commit", "-m", "release: MinPack $tag") -FailureMessage "git commit failed"
        }
        Invoke-Checked -Exe "git" -Arguments @("tag", "-a", $tag, "-m", "MinPack $tag") -FailureMessage "git tag failed"
        Invoke-Checked -Exe "git" -Arguments @("push", "origin", "main") -FailureMessage "git push main failed"
        Invoke-Checked -Exe "git" -Arguments @("push", "origin", $tag) -FailureMessage "git push tag failed"
        Write-Host "Pushed tag $tag — GitHub Actions (.github/workflows/release.yml) will build, Ed25519-sign, and publish the release." -ForegroundColor Green
    } else {
        Write-Host "=== [6/6] Dry-run complete (no git push / no GitHub publish). Pass -TriggerTag to publish via CI. ===" -ForegroundColor Yellow
    }
} finally {
    Remove-Item Env:MINPACK_SETUP_PAYLOAD_DIR -ErrorAction SilentlyContinue
    Pop-Location
}
