# Build the native x64 portable executable and per-user installer.
param([string]$Iscc = "")
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$publish = Join-Path $root 'bin\publish'
Push-Location $root
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
    $version = $metadata.packages[0].version
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    New-Item -ItemType Directory -Force -Path $publish | Out-Null
    Copy-Item -LiteralPath (Join-Path $metadata.target_directory 'release\SnapTool.exe') -Destination $publish
} finally {
    Pop-Location
}

if (-not $Iscc) {
    $Iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno\ISCC.exe",
              "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
            Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc) { throw "Inno Setup 6 not found; install it from https://jrsoftware.org/isdl.php or pass -Iscc <path>" }

& $Iscc "/DAppVersion=$version" "/DPublishDir=$publish" "$PSScriptRoot\SnapTool.iss"
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }

Get-ChildItem "$publish\SnapTool.exe", "$root\bin\installer\SnapTool-Setup-$version.exe" |
    ForEach-Object { "{0}  {1:N0} KB  sha256 {2}" -f $_.Name, ($_.Length / 1KB), (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower() }
