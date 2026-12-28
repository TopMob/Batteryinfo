[CmdletBinding()]
param(
    [ValidateSet('win-x64','win-arm64','win-x86')][string]$Runtime = 'win-x64',
    [switch]$Standalone,
    [switch]$Test
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    if ($Test) {
        dotnet run --project .\tests -c Release -- --visual
        if ($LASTEXITCODE) { throw 'Tests failed.' }
    }
    $flavor = if ($Standalone) {'standalone'} else {'light'}
    $output = Join-Path $root "dist\$Runtime\$flavor"
    $contained = $Standalone.IsPresent.ToString().ToLowerInvariant()
    dotnet publish .\src\Volt\Volt.csproj -c Release -r $Runtime --self-contained $contained -o $output `
        -p:PublishSingleFile=true -p:DebugType=None "-p:IncludeNativeLibrariesForSelfExtract=$contained" `
        -p:SatelliteResourceLanguages=ru
    if ($LASTEXITCODE) { throw 'Publish failed.' }
    Get-Item -LiteralPath (Join-Path $output 'Volt.exe') | Select-Object FullName,Length
} finally {
    Pop-Location
}
