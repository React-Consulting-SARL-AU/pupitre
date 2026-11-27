# Azure Trusted Signing names come from the same variables release.yml already passes to electron-builder.
$ErrorActionPreference = "Stop"

$version = $env:PUPITRE_RELEASE_VERSION
if (-not $version) { throw "PUPITRE_RELEASE_VERSION is required" }

$workspace = Resolve-Path "$PSScriptRoot\..\.."
$out = if ($env:PUPITRE_PACKAGE_DIR) { $env:PUPITRE_PACKAGE_DIR } else { "$workspace\target\package" }
New-Item -ItemType Directory -Force -Path $out | Out-Null

cargo build --manifest-path "$workspace\Cargo.toml" --release --locked --bin pupitre
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$workspace\target" }
$binary = "$target\release\pupitre.exe"
$signed = [bool]$env:AZURE_SIGNING_ENDPOINT

function Invoke-Signing([string] $file) {
  Invoke-TrustedSigning `
    -Endpoint $env:AZURE_SIGNING_ENDPOINT `
    -CodeSigningAccountName $env:AZURE_SIGNING_ACCOUNT `
    -CertificateProfileName $env:AZURE_SIGNING_PROFILE `
    -Files $file `
    -FileDigest SHA256 -TimestampRfc3161 "http://timestamp.acs.microsoft.com" -TimestampDigest SHA256
}

if ($signed) {
  Invoke-Signing $binary
} elseif (-not $env:PUPITRE_ALLOW_UNSIGNED_WINDOWS) {
  throw "No Azure signing names and PUPITRE_ALLOW_UNSIGNED_WINDOWS is not set"
}

$env:PUPITRE_BINARY = $binary
$env:PUPITRE_PACKAGE_DIR = $out
if (-not $env:PUPITRE_URL_SCHEME) { $env:PUPITRE_URL_SCHEME = "pupitre" }

iscc "$PSScriptRoot\pupitre.iss"
if ($LASTEXITCODE -ne 0) { throw "iscc failed" }

if ($signed) {
  Invoke-Signing "$out\Pupitre-$version-x64.exe"
}
