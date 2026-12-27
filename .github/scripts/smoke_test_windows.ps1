[CmdletBinding()]
param(
    [Parameter(Mandatory, ParameterSetName = 'Cli')][string]$Binary,
    [Parameter(Mandatory, ParameterSetName = 'Plugins')][string]$Plugins,
    [Parameter(Mandatory)]
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$arch = $Target.Split('-')[0]
$machine = if ($arch -eq 'aarch64') { 'ARM64' } else { 'AMD64' }

function Assert-WindowsImage {
    param([string]$Path, [switch]$Dll)
    $report = (& llvm-readobj --file-headers --coff-imports --coff-exports $Path) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "Could not inspect '$Path'" }
    if ($report -notmatch "(?m)^\s*Machine: IMAGE_FILE_MACHINE_$machine\b") {
        throw "Expected an $machine image at '$Path'"
    }
    if ($report -notmatch '\bIMAGE_FILE_EXECUTABLE_IMAGE\b' -or
        ($report -match '\bIMAGE_FILE_DLL\b') -ne $Dll.IsPresent) {
        throw "Unexpected PE image type at '$Path'"
    }
    if ($report -match '(?m)^\s*Name:\s*(?:VCRUNTIME|MSVCP)\d\w*\.dll\b') {
        throw "'$Path' imports the redistributable MSVC runtime ($($Matches[0].Trim()))"
    }
    if ($Dll -and $report -cnotmatch '(?m)^\s*Name: _plugin_create_v3\s*$') {
        throw "Missing Plugin Platform v3 entrypoint in '$Path'"
    }
}

if ($PSCmdlet.ParameterSetName -eq 'Plugins') {
    $directory = (Resolve-Path -LiteralPath $Plugins).Path
    # Match the native crate layout produced by scripts/build_plugins.sh.
    $expected = @(foreach ($crate in Get-ChildItem -Path "$root/plugins/*/Cargo.toml") {
        $name = $crate.Directory.Name
        $manifest = Get-Content -LiteralPath "$root/plugins/$name/plugin.toml" -Raw
        if ($manifest -notmatch '(?m)^runtime\s*=\s*"wasm-component"') {
            Join-Path $directory "$name/$($name.Replace('-', '_')).dll"
        }
    })
    $actual = @(Get-ChildItem -LiteralPath $directory -File -Recurse -Force -Filter '*.dll')
    if ($expected.Count -eq 0 -or $actual.Count -ne $expected.Count) {
        throw "Expected $($expected.Count) native plugin DLLs, found $($actual.Count)"
    }
    foreach ($path in $expected) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing plugin '$path'" }
        Assert-WindowsImage $path -Dll
    }
    Write-Host "PASS $Target checked $($actual.Count) plugin DLLs for inventory, architecture, v3 exports and CRT imports"
    return
}

$exe = (Resolve-Path -LiteralPath $Binary).Path
Assert-WindowsImage $exe
$manifest = Get-Content -LiteralPath "$root/Cargo.toml" -Raw
$package = ($manifest -split '(?m)^(?=\[)') | Where-Object { $_.StartsWith('[workspace.package]') }
if ($package -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Missing workspace package version' }
$version = $Matches[1]

function Invoke-Lla {
    param([string[]]$Arguments)
    $text = (& $exe @Arguments) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "lla $Arguments exited with $LASTEXITCODE" }
    return $text
}

$scratch = Join-Path ([IO.Path]::GetTempPath()) ("lla Windows smoke " + [Guid]::NewGuid())
$fixture = Join-Path $scratch 'files'
$saved = @{}
try {
    New-Item -ItemType Directory -Path $fixture -Force | Out-Null
    foreach ($key in @('HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA')) {
        $saved[$key] = [Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key, $scratch)
    }
    if ((Invoke-Lla '--version') -cne "lla $version") { throw "Expected lla $version" }
    if ((Invoke-Lla '--help') -notmatch '\bupgrade\b') { throw 'Missing upgrade command in help' }
    $upgrade = Invoke-Lla @('upgrade', '--help')
    if ($upgrade -notmatch '--channel' -or $upgrade -notmatch 'stable' -or $upgrade -notmatch 'preview') {
        throw 'Missing release channels in upgrade help'
    }
    if ((Invoke-Lla '--license') -cne ((Get-Content -LiteralPath "$root/LICENSE") -join "`n")) {
        throw 'Embedded license does not match LICENSE'
    }
    foreach ($shell in @('bash', 'fish', 'zsh', 'powershell', 'elvish')) {
        $completion = Invoke-Lla @('completion', $shell)
        $flag = if ($shell -eq 'fish') { '-l channel' } else { '--channel' }
        if (-not $completion.Contains('lla') -or -not $completion.Contains($flag)) {
            throw "Incomplete $shell completions"
        }
    }

    [IO.File]::WriteAllBytes((Join-Path $fixture 'fixture.txt'), [byte[]](97, 98, 99))
    $entries = Invoke-Lla @('--json', $fixture) | ConvertFrom-Json -NoEnumerate
    if ($entries -isnot [array] -or $entries.Count -ne 1 -or
        $entries[0].name -cne 'fixture.txt' -or $entries[0].size_bytes -ne 3) {
        throw 'Expected a single 3-byte fixture.txt in the JSON listing'
    }
    foreach ($field in @('owner_user', 'owner_group', 'inode', 'hard_links', 'allocated_size_bytes',
                         'security_context', 'mount_point', 'mount_source', 'filesystem')) {
        if ($null -eq $entries[0].PSObject.Properties[$field] -or $null -ne $entries[0].$field) {
            throw "Windows JSON field '$field' must be present and null"
        }
    }
    $doctor = Invoke-Lla @('doctor', '--json') | ConvertFrom-Json
    $platform = @($doctor.checks | Where-Object { $_.id -eq 'platform.plugins' })
    if ($platform.Count -ne 1 -or $platform[0].state -ne 'pass' -or
        $platform[0].detail -cnotmatch "^windows $arch .*native true .*WASM true$") {
        throw "Unexpected $Target plugin diagnostics: $($platform.detail)"
    }
    Write-Host "PASS lla $version $Target architecture, CRT imports, help, license, completions, JSON and plugin capabilities"
} finally {
    foreach ($key in $saved.Keys) {
        if ($null -eq $saved[$key]) {
            Remove-Item -LiteralPath "Env:$key"
        } else {
            [Environment]::SetEnvironmentVariable($key, $saved[$key])
        }
    }
    if (Test-Path -LiteralPath $scratch) { Remove-Item -LiteralPath $scratch -Force -Recurse }
}
