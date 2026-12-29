$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
    $root = (Get-Location).Path
    $exe = Join-Path $root 'Volt.exe'
    if (Get-Process -Name Volt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'Exit this copy of Volt from its tray menu before packaging.'
    }
    Copy-Item -LiteralPath 'target\release\Volt.exe' -Destination $exe -Force
    Compress-Archive -LiteralPath $exe -DestinationPath 'Volt Windows x64.zip' -Force
    Get-Item -LiteralPath $exe, 'Volt Windows x64.zip' | Select-Object Name, Length
}
finally {
    Pop-Location
}
