# Packages the Windows release build (taskbar widget + CLI) into dist\ as a zip plus its
# SHA-256 file. Used by the release workflow, and by CI on every pull request so packaging
# problems show up before a merge.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -Version 0.2.0 -Target windows-x64
# Run `cargo build --release --locked --workspace` first.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Target
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

$name = "peribatt-$Version-$Target"
$staging = Join-Path 'dist' $name
$zip = Join-Path 'dist' "$name.zip"
foreach ($old in @($staging, $zip, "$zip.sha256")) {
    if (Test-Path $old) { Remove-Item -Recurse -Force $old }
}
New-Item -ItemType Directory -Force $staging | Out-Null
Copy-Item target/release/peribatt.exe, target/release/peribatt-cli.exe, README.md, LICENSE-MIT, LICENSE-APACHE $staging
Compress-Archive -Path $staging -DestinationPath $zip
Remove-Item -Recurse -Force $staging

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText((Join-Path (Get-Location) "$zip.sha256"), "$hash  $name.zip`n")
Write-Output $zip
