# Leave Tracker: build the installer for THIS computer and publish it to the GitHub updates repo.
# Works in Windows PowerShell 5.1 / PowerShell 7 on Windows 11, and PowerShell 7 (pwsh) on macOS.
#   pwsh -File scripts/release.ps1 -Notes "What changed"        (macOS)
#   powershell -File scripts\release.ps1 -Notes "What changed"  (Windows)
# Raise the version first: npm run version:raise. Run it on Windows (MSI) and on the Mac (DMG) for the same
# version: the second run adds its installer to the same release and keeps the first one's entry in latest.json.
param([string]$Notes = "")
$ErrorActionPreference = "Stop"

$root    = Split-Path -Parent $PSScriptRoot
$repo    = "aywd-m/leave-tracker-updates"
$onWin   = ($PSVersionTable.PSEdition -eq "Desktop") -or ($IsWindows -eq $true)
$stage   = Join-Path $root "release-upload"
$version = (Get-Content -LiteralPath (Join-Path $root "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json).version
if (-not $Notes) { $Notes = "Leave Tracker $version." }

# GitHub CLI
$gh = (Get-Command gh -ErrorAction SilentlyContinue).Source
if (-not $gh -and $onWin) { $gh = "C:\Program Files\GitHub CLI\gh.exe" }
if (-not $gh -or -not (Test-Path -LiteralPath $gh)) { throw "GitHub CLI (gh) not found. Install it, then run: gh auth login" }

# Signing key (Windows installer only). The password is asked here, never stored in a file.
if ($onWin) {
    $keyFile = Join-Path $HOME ".tauri/leavetracker-update.key"
    if (-not (Test-Path -LiteralPath $keyFile)) { throw "Update key not found: $keyFile" }
    $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -LiteralPath $keyFile -Raw
    $secure = Read-Host "Update key password (empty if none)" -AsSecureString
    $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
    try { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
}

# Start from the release's current latest.json, so the other computer's entry is kept
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Remove-Item -LiteralPath (Join-Path $stage "latest.json") -ErrorAction SilentlyContinue
$exists = $false
& $gh release view "v$version" --repo $repo *> $null
if ($LASTEXITCODE -eq 0) {
    $exists = $true
    & $gh release download "v$version" --repo $repo --pattern latest.json --dir $stage --clobber *> $null
}

# BUILD
Push-Location $root
try {
    if ($onWin) { npm run build -- --bundles msi --config src-tauri/tauri.updater.conf.json }
    else        { npm run build -- --bundles dmg }
    if ($LASTEXITCODE -ne 0) { throw "Build failed." }
    node (Join-Path $root "scripts/publish-update.mjs") --github --notes $Notes
    if ($LASTEXITCODE -ne 0) { throw "latest.json could not be written." }
} finally { Pop-Location }

# CHECK
$files = @(Get-ChildItem -LiteralPath $stage | Where-Object { $_.Name -like "*$version*" -or $_.Name -eq "latest.json" } | ForEach-Object { $_.FullName })
$want = if ($onWin) { "*.msi" } else { "*.dmg" }
if (-not ($files | Where-Object { $_ -like $want })) { throw "No $want installer of $version was staged." }
if ((Get-Content -LiteralPath (Join-Path $stage "latest.json") -Raw) -notmatch "`"version`":\s*`"$([regex]::Escape($version))`"") { throw "latest.json is not for $version." }

# PUBLISH
if ($exists) { & $gh release upload "v$version" @files --repo $repo --clobber }
else         { & $gh release create "v$version" @files --repo $repo --title "Leave Tracker $version" --notes $Notes --latest }
if ($LASTEXITCODE -ne 0) { throw "GitHub release publishing failed." }
Write-Host "Published Leave Tracker v$version to $repo" -ForegroundColor Green
