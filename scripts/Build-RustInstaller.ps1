[CmdletBinding()]
param([string]$RustRoot = (Join-Path $PSScriptRoot '..\rust'))

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$RustRoot = (Resolve-Path -LiteralPath $RustRoot).Path
$product = Join-Path $RustRoot 'out\Minova Cinema.exe'
$exe = Get-Item -LiteralPath $product
$version = $exe.VersionInfo.ProductVersion
if ($version -notmatch '^[2-9][0-9]*\.\d+\.\d+$' -or $exe.VersionInfo.ProductName -ne 'Minova Cinema') {
    throw 'Build a release of Minova Cinema 2.0.0 or later first.'
}
if ((Get-FileHash -LiteralPath (Join-Path $RustRoot 'out\libmpv-2.dll')).Hash -ne 'B9BE86FE134546D5897D83AC21ABDD12FF38F7C373D517CB24A769FB5415839D') {
    throw 'Unexpected playback runtime'
}

# Keep electron-builder's NSIS identity, shortcuts, and uninstall protocol.
# Only allow listed native binaries, shaders and notices into the payload.
$out = Join-Path $root "dist\native-$version"
$stage = Join-Path $out ("payload-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path "$stage\resources","$stage\shaders" -Force | Out-Null
foreach ($file in @('out\Minova Cinema.exe','out\libmpv-2.dll','THIRD-PARTY-NOTICES.md','LICENSE')) {
    Copy-Item -LiteralPath (Join-Path $RustRoot $file) -Destination $stage
}
Copy-Item -Path "$RustRoot\assets\shaders\*.glsl" -Destination "$stage\shaders"
Copy-Item -LiteralPath "$RustRoot\licenses" -Destination $stage -Recurse
Push-Location $root
try {
    & node '.\node_modules\electron-builder\cli.js' --win nsis --x64 --prepackaged $stage --publish never "-c.extraMetadata.version=$version" "-c.directories.output=$out" '-c.nsis.packElevateHelper=false'
    if ($LASTEXITCODE) {throw 'Failed to build Rust installer payload.'}
    $core = Join-Path $out "Minova-Cinema-Desktop-$version-Update.exe"
    if (!(Test-Path -LiteralPath $core)) {throw 'NSIS output version mismatch.'}
    & "$PSScriptRoot\Build-CustomInstaller.ps1" -Version $version -CoreSetup $core -OutputDirectory $out -PayloadDirectory $stage
    # Never use the Rust core installer in the legacy Electron feed.
    $metadata = Join-Path $out 'latest.yml'
    if (Test-Path -LiteralPath $metadata) { Remove-Item -LiteralPath $metadata }
    Write-Host "Native setup ready in $out"
} finally {
    Pop-Location
}
