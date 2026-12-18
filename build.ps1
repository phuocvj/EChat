# Build script for EChat on Windows (works out-of-the-box with rustup x86_64-pc-windows-gnu + llvm-tools)
$ErrorActionPreference = "Stop"

$cargoBin = "$env:USERPROFILE\.cargo\bin"
$rustBin = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin"
$shimDir = Join-Path $PSScriptRoot "target\lld-shims"

if (-not (Test-Path "$rustBin\llvm-ar.exe")) {
    Write-Host "Installing rustup llvm-tools component..."
    $env:PATH = "$cargoBin;$env:PATH"
    rustup component add llvm-tools
}

New-Item -ItemType Directory -Force -Path $shimDir | Out-Null
Copy-Item "$rustBin\llvm-ar.exe" "$shimDir\dlltool.exe" -Force

if (-not (Test-Path "$shimDir\ld.exe")) {
    $ldLld = "$rustBin\gcc-ld\ld.lld.exe".Replace('\', '\\')
    $shimSrc = @"
use std::process::{Command, exit};
fn main() {
    let status = Command::new("$ldLld").args(std::env::args_os().skip(1)).status().expect("spawn ld.lld");
    exit(status.code().unwrap_or(1));
}
"@
    $shimRs = Join-Path $shimDir "ld_shim.rs"
    Set-Content -Path $shimRs -Value $shimSrc
    $env:PATH = "$cargoBin;$rustBin;$env:PATH"
    rustc $shimRs -o "$shimDir\ld.exe"
}

$env:PATH = "$cargoBin;$rustBin;$shimDir;$env:PATH"
$env:RUSTFLAGS = "-C link-arg=-B$shimDir"

Write-Host "Running unit tests..."
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Building release echat.exe..."
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$distDir = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
Copy-Item (Join-Path $PSScriptRoot "target\release\echat.exe") (Join-Path $distDir "echat.exe") -Force
Copy-Item (Join-Path $PSScriptRoot "echat.toml.example") (Join-Path $distDir "echat.toml.example") -Force
Copy-Item (Join-Path $PSScriptRoot "supabase\schema.sql") (Join-Path $distDir "schema.sql") -Force

Write-Host "Build complete! Output: $distDir\echat.exe"
