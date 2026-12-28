# Builds the app, signs it for the in-app updater and publishes it on GitHub.
# Change the version in Cargo.toml first, commit, then run .\release.ps1 -Publish
param([switch]$Publish)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargo = Get-Content Cargo.toml -Raw
$version = [regex]::Match($cargo, '(?m)^version = "([^"]+)"').Groups[1].Value
$repo = [regex]::Match($cargo, '(?m)^repository = "([^"]+)"').Groups[1].Value

$env:CARGO_TARGET_DIR = 'target\rel'
& powershell -NoProfile -ExecutionPolicy Bypass -File build.ps1 build --release
if ($LASTEXITCODE) { throw 'The build failed' }

$out = New-Item -ItemType Directory -Force "releases\$version"
$exe = "$out\XenonTweaks.exe"
Copy-Item target\rel\release\XenonTweaks.exe $exe -Force
$hash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()

# The key stays in this Windows account. Apps out there accept updates signed with it and nothing else.
$key = New-Object System.Security.Cryptography.ECDsaCng ([System.Security.Cryptography.CngKey]::Open('XenonTweaks update key'))
$text = [Text.Encoding]::ASCII.GetBytes("XenonTweaks $version $hash")
$signature = -join ($key.SignData($text, [System.Security.Cryptography.HashAlgorithmName]::SHA256) | ForEach-Object { $_.ToString('x2') })
$latest = [ordered]@{ version = $version; url = "$repo/releases/download/v$version/XenonTweaks.exe"; sha256 = $hash; signature = $signature }
# No byte order mark, which JSON readers reject.
[IO.File]::WriteAllText("$out\latest.json", ($latest | ConvertTo-Json))
Write-Output "Ready: $exe and latest.json"

if ($Publish) {
    if (git status --porcelain) { throw 'Commit your changes first' }
    git push
    if ($LASTEXITCODE) { throw 'The push failed' }
    gh release create "v$version" $exe "$out\latest.json" --repo $repo --title "Xenon Tweaks $version" --generate-notes
    if ($LASTEXITCODE) { throw 'Publishing failed' }
}
