# Run from Windows with -OldInstaller and -NewInstaller pointing to two
# successive Electron setup builds. Only the disposable sandbox runs them.
[CmdletBinding(DefaultParameterSetName='Host')]
param(
    [Parameter(Mandatory, ParameterSetName='Host')][string]$OldInstaller,
    [Parameter(Mandatory, ParameterSetName='Host')][string]$NewInstaller,
    [Parameter(Mandatory, ParameterSetName='Guest')][guid]$SandboxId
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($PSCmdlet.ParameterSetName -eq 'Host') {
    $id = [guid]::NewGuid().ToString()
    $qa = Join-Path (Split-Path -Parent $PSScriptRoot) ".artifacts\$id"
    $stage = Join-Path $qa 'stage'
    $result = Join-Path $qa 'result'
    New-Item -ItemType Directory -Path $stage,$result | Out-Null
    Copy-Item -LiteralPath $OldInstaller -Destination "$stage\prior.exe"
    Copy-Item -LiteralPath $NewInstaller -Destination "$stage\upgrade.exe"
    Copy-Item -LiteralPath $PSCommandPath -Destination "$stage\test.ps1"
    Set-Content -LiteralPath "$stage\id.txt","$result\id.txt" -Value $id
    $config = '<Configuration><Networking>Disable</Networking><ClipboardRedirection>Disable</ClipboardRedirection><VGpu>Disable</VGpu></Configuration>'
    wsb start --id $id --config $config --raw
    if ($LASTEXITCODE) { throw 'Windows Sandbox could not start.' }
    try {
        wsb share --id $id --host-path $stage --sandbox-path 'C:\mcTest' --raw
        if ($LASTEXITCODE) { throw 'Could not share test files.' }
        wsb share --id $id --host-path $result --sandbox-path 'C:\mcResult' --allow-write --raw
        if ($LASTEXITCODE) { throw 'Could not share results folder.' }
        wsb exec --id $id -r System -c "powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\mcTest\test.ps1 -SandboxId $id" --raw
        $lines = Get-Content -LiteralPath "$result\test.log"
        $lines
        if ($LASTEXITCODE -or $lines -notcontains 'PASS') { throw 'Installer overlap test failed.' }
    } finally {
        wsb stop --id $id --raw
        foreach ($name in 'prior.exe','upgrade.exe') {
            Remove-Item -LiteralPath (Join-Path $stage $name)
        }
    }
    return
}

$destination = 'C:\MC Sandbox Install'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\5a97384b-a65f-520d-b1b6-0fe6fca644df'
if ($PSScriptRoot -ne 'C:\mcTest' -or ![Security.Principal.WindowsIdentity]::GetCurrent().IsSystem -or
    (Get-Content 'C:\mcTest\id.txt') -ne $SandboxId.ToString() -or
    (Get-Content 'C:\mcResult\id.txt') -ne $SandboxId.ToString() -or
    (Test-Path $destination) -or (Test-Path $uninstallKey)) { throw 'Expected an empty, isolated sandbox.' }

function Write-TestResult([string]$Line) {
    Add-Content -LiteralPath 'C:\mcResult\test.log' -Value $Line
}
try {
    $prior = (Get-Item 'C:\mcTest\prior.exe').VersionInfo.ProductVersion
    $target = (Get-Item 'C:\mcTest\upgrade.exe').VersionInfo.ProductVersion
    if ([version]$target -le [version]$prior -or ([version]$target).Major -ne 1) { throw 'Expected two successive Electron releases.' }
    $old = Start-Process -FilePath 'C:\mcTest\prior.exe' -ArgumentList '/S /fresh /D="C:\MC Sandbox Install"' -WindowStyle Hidden -PassThru
    if (!$old.WaitForExit(90000) -or $old.ExitCode -ne 0 -or (Get-ItemProperty $uninstallKey).DisplayVersion -ne $prior) { throw 'Initial installation failed.' }
    Write-TestResult "Installed $prior"
    $a = Start-Process -FilePath 'C:\mcTest\upgrade.exe' -ArgumentList '/S --updated' -WindowStyle Hidden -PassThru
    $b = Start-Process -FilePath 'C:\mcTest\upgrade.exe' -ArgumentList '/S --updated' -WindowStyle Hidden -PassThru
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $cores = @{}
    while (!$a.HasExited -or !$b.HasExited) {
        if ($timer.Elapsed.TotalSeconds -gt 150) { throw 'Concurrent setup timed out.' }
        Get-Process -Name "Minova-Cinema-Desktop-$target-Update" -ErrorAction SilentlyContinue | ForEach-Object { $cores[$_.Id] = 1 }
        Start-Sleep -Milliseconds 60
    }
    Write-TestResult "Exit codes $($a.ExitCode), $($b.ExitCode). Installer processes $($cores.Count)."
    if ($cores.Count -ne 1 -or $a.ExitCode -or $b.ExitCode -or (Get-ItemProperty $uninstallKey).DisplayVersion -ne $target) {
        throw 'Overlapping updates did not complete as a single successful install.'
    }
    $assembly = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes('C:\mcTest\upgrade.exe'))
    $engine = $assembly.GetType('Minova.Cinema.Bootstrapper.BootstrapperEngine')
    $validate = $engine.GetMethod('IsInstalled', [Reflection.BindingFlags]'Static,NonPublic')
    if (!$validate.Invoke($null,@($destination)) -or $validate.Invoke($null,@('C:\Other'))) { throw 'Bad installation location check.' }
    $archive = Join-Path $destination 'resources\app.asar'
    $bytes = [IO.File]::ReadAllBytes($archive)
    $bytes[45] = $bytes[45] -bxor 8
    [IO.File]::WriteAllBytes($archive,$bytes)
    if ($validate.Invoke($null,@($destination))) { throw 'Corrupt payload passed validation.' }
    Write-TestResult "Verified $target and rejected wrong location and corrupted file."
    Write-TestResult 'PASS'
} catch {
    Write-TestResult $_.Exception.ToString()
    Write-TestResult $_.ScriptStackTrace
    exit 1
}
