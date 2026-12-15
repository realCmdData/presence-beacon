# Builds dist\PresenceBeaconSetup.exe and dist\version.txt (read by the auto-updater).
# Needs Rust (MSVC) and Inno Setup 6. The version comes from Cargo.toml.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'No x.y.z version in Cargo.toml' }
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found: winget install JRSoftware.InnoSetup' }

# Static CRT: runs without the VC++ redistributable. Remap: keeps the builder's user name out of the exe.
$env:CARGO_ENCODED_RUSTFLAGS = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$env:USERPROFILE=~" -join [char]0x1f
cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
& $iscc /Qp "/DAppVersion=$version" "/DSrcExe=$target\release\presence-beacon.exe" installer.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$hash = (Get-FileHash dist\PresenceBeaconSetup.exe -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$PSScriptRoot\dist\version.txt", "$version $hash")
Write-Host "Built v$version"
