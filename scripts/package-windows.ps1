# Builds the Windows tools zip from already built release binaries.
#
#   pwsh scripts/package-windows.ps1 -Version 0.1.0 [-OutDir dist] [-BinDir target/release]
#
# The zip holds the tools (.exe), README, CHANGELOG, the Windows verification
# guide, the project LICENSE files, THIRD-PARTY-NOTICES.txt and licenses/.
# It never holds game assets: after staging, every file must match the
# allowlist below, else the script fails. The SHA-256 of the zip and of every
# exe is printed into the log (so a downloaded copy can be compared with the
# CI run) and written to SHA256SUMS.txt.
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [string]$OutDir = 'dist',
  [string]$BinDir = 'target/release'
)
$ErrorActionPreference = 'Stop'
$name = "dd-advisor-$Version-windows-x64"
$stage = Join-Path $OutDir $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Path $stage -Force | Out-Null

# Tools. dd-memscan (research tool) and dd-bgprobe (background-input
# diagnostic, CI artifact only) are deliberately not shipped.
foreach ($b in 'dd-data-check', 'dd-save-dump', 'dd-hud-demo', 'dd-advisor') {
  $f = Join-Path $BinDir "$b.exe"
  if (Test-Path $f) { Copy-Item $f $stage } else { Write-Warning "$b.exe not present, skipped" }
}
if (-not (Get-ChildItem $stage -Filter *.exe)) { throw 'no binaries to package' }

# Documentation.
foreach ($d in 'README.md', 'CHANGELOG.md') {
  if (Test-Path $d) { Copy-Item $d $stage } else { throw "$d missing" }
}
if (Test-Path 'docs/windows-verification.md') {
  New-Item -ItemType Directory -Path (Join-Path $stage 'docs') -Force | Out-Null
  Copy-Item 'docs/windows-verification.md' (Join-Path $stage 'docs')
}

# Project license files (any LICENSE* at the repo root).
$lic = @(Get-ChildItem -Path . -File -Filter 'LICENSE*')
if ($lic.Count -eq 0) {
  Write-Host '::warning::no LICENSE file at the repository root; the zip ships without a project license text'
} else {
  $lic | ForEach-Object { Copy-Item $_.FullName $stage }
}

# Third-party license texts that travel with the binaries.
$ld = Join-Path $stage 'licenses'
New-Item -ItemType Directory -Path $ld -Force | Out-Null
$texts = @(
  @('crates/dd-ui/assets/fonts/OFL.txt', 'Inter-OFL-1.1.txt'),
  @('crates/ddsavelib/LICENSE-MIT', 'ddsavelib-LICENSE-MIT.txt'),
  @('crates/ddsavelib/LICENSE-APACHE', 'ddsavelib-LICENSE-APACHE.txt')
)
foreach ($t in $texts) {
  if (-not (Test-Path $t[0])) { throw "$($t[0]) missing" }
  Copy-Item $t[0] (Join-Path $ld $t[1])
}

# THIRD-PARTY-NOTICES.txt: what is embedded, plus the Rust dependency list
# with SPDX license expressions (from Cargo.lock via cargo tree).
$tree = & cargo tree --locked -p dd-app -p dd-data -p dd-save -e normal --prefix none `
  --format '{p}|{l}' --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
$deps = $tree | ForEach-Object { ($_ -replace ' \(\*\)$', '' -replace ' \(proc-macro\)', '' -replace ' \([^)]*\)\|', '|') } |
  Where-Object { $_ -and $_ -notmatch '^(dd-|ddsavelib )' } | Sort-Object -Unique
$notes = @"
DD-Advisor $Version - third-party notices

This package contains no Darkest Dungeon files or game assets.

1. Inter font (Regular, SemiBold), version 4.0, embedded unmodified in
   dd-advisor.exe and dd-hud-demo.exe.
   Copyright (c) 2016-2023 The Inter Project Authors (https://github.com/rsms/inter)
   SIL Open Font License 1.1: licenses/Inter-OFL-1.1.txt

2. ddsavelib 0.1.1 (Darkest Dungeon save decoder), vendored from
   robojumper/DarkestDungeonSaveEditor, MIT OR Apache-2.0:
   licenses/ddsavelib-LICENSE-MIT.txt, licenses/ddsavelib-LICENSE-APACHE.txt

3. Rust crates linked into the tools (name version|SPDX license expression,
   from Cargo.lock; the full texts are in each crate's source package):

$($deps -join "`r`n")
"@
Set-Content -Path (Join-Path $stage 'THIRD-PARTY-NOTICES.txt') -Value $notes -Encoding utf8

# Allowlist: only these kinds of files may be in the zip.
$allowed = '\.(exe|md|txt)$|^LICENSE'
$bad = Get-ChildItem $stage -Recurse -File | Where-Object { $_.Name -notmatch $allowed }
if ($bad) { throw "unexpected files in the package: $($bad.FullName -join ', ')" }

# Zip, checksums, log output.
$zip = Join-Path $OutDir "$name.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Push-Location $OutDir
try {
  $hash = (Get-FileHash "$name.zip" -Algorithm SHA256).Hash.ToLower()
  "$hash  $name.zip" | Out-File -Encoding ascii SHA256SUMS.txt
  Get-ChildItem "$name/*.exe" | ForEach-Object {
    "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)" | Out-File -Encoding ascii -Append SHA256SUMS.txt
  }
  Write-Host '--- SHA256SUMS.txt ---'
  Get-Content SHA256SUMS.txt | Write-Host
  Write-Host '--- package contents ---'
  Get-ChildItem $name -Recurse -File | ForEach-Object { Write-Host ($_.FullName.Substring((Resolve-Path $name).Path.Length + 1)) }
} finally { Pop-Location }
