# Makes the Edge Add-ons upload zip of the browser add-on (docs/edge-addons/listing.md).
# Leaves out what must never ship: keys/ (the private key), extension_id.txt, pubkey_b64.txt, and the manifest's
# "key" field (the store refuses uploads with it and gives the add-on its own ID; WinDM's helper must then allow
# that ID too: windm-nmhost install --extension-id, src-tauri/windows/hooks.nsh).
# Run from the repo root:  powershell -File windm\tools\edge-addon-pack.ps1
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."
$src = Join-Path $root "extension-chrome"
$manifest = Get-Content (Join-Path $src "manifest.json") -Raw | ConvertFrom-Json
$version = $manifest.version
$stage = Join-Path ([System.IO.Path]::GetTempPath()) "windm-addon-$version"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory $stage | Out-Null
Get-ChildItem $src | Where-Object { $_.Name -notin @("keys", "extension_id.txt", "pubkey_b64.txt", "manifest.json") } | Copy-Item -Destination $stage -Recurse
# The manifest without "key", written as UTF-8 without a BOM (PowerShell 5.1's -Encoding utf8 adds one).
$text = Get-Content (Join-Path $src "manifest.json") -Raw
$text = [regex]::Replace($text, '\r?\n\s*"key":\s*"[^"]*",', "")
if ($text -match '"key"') { throw "manifest still has a key field" }
[System.IO.File]::WriteAllText((Join-Path $stage "manifest.json"), $text, (New-Object System.Text.UTF8Encoding $false))
$out = Join-Path $root "docs\edge-addons\windm-addon-$version.zip"
if (Test-Path $out) { Remove-Item $out }
# Entries named with "/" (PowerShell 5.1's Compress-Archive writes "\", which stores can reject).
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($out, "Create")
foreach ($f in Get-ChildItem $stage -Recurse -File) {
  $name = $f.FullName.Substring($stage.Length + 1).Replace("\", "/")
  [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $name) | Out-Null
}
$zip.Dispose()
Remove-Item $stage -Recurse -Force
$out
