$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
    $root = (Get-Location).Path
    $exe = Join-Path $root 'Volt.exe'
    if (Get-Process -Name Volt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        Write-Host 'Volt is running. The new build is available in target\release\Volt.exe.'
        Get-Item -LiteralPath 'target\release\Volt.exe' | Select-Object FullName, Length
        return
    }
    Copy-Item -LiteralPath 'target\release\Volt.exe' -Destination $exe -Force
    Get-Item -LiteralPath $exe | Select-Object Name, Length
}
finally {
    Pop-Location
}
