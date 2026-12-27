$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if (Test-Path '.toolchain\cargo\bin\cargo.exe') {
        $env:RUSTUP_HOME = "$PSScriptRoot\.toolchain\rustup"
        $env:CARGO_HOME = "$PSScriptRoot\.toolchain\cargo"
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    $mpv = 'runtime\libmpv-2.dll'
    if ((Get-FileHash -LiteralPath $mpv -Algorithm SHA256).Hash -ne 'B9BE86FE134546D5897D83AC21ABDD12FF38F7C373D517CB24A769FB5415839D') {
        throw 'Check the libmpv runtime against README.md.'
    }
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) {throw 'Build failed.'}
    New-Item -ItemType Directory -Force -Path 'out' | Out-Null
    New-Item -ItemType Directory -Force -Path 'out\shaders' | Out-Null
    Copy-Item -Path 'assets\shaders\*.glsl' -Destination 'out\shaders'
    Copy-Item -LiteralPath $mpv -Destination 'out\libmpv-2.dll'
    Copy-Item -LiteralPath 'target\release\minova-cinema-preview.exe' -Destination 'out\Minova Cinema.exe'
    Get-Item -LiteralPath 'out\Minova Cinema.exe'
} finally {
    Pop-Location
}
