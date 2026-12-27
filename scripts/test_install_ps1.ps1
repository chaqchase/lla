[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [ValidateSet('lla-windows-amd64.exe', 'lla-windows-arm64.exe')][string]$ExpectedAsset
)

$ErrorActionPreference = 'Stop'
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path

$installer = Join-Path $PSScriptRoot '..\install.ps1'
. $installer

if ((Resolve-LlaArchitecture 'AMD64' '') -ne 'amd64') { throw 'AMD64 mapping failed' }
if ((Resolve-LlaArchitecture 'AMD64' 'ARM64') -ne 'arm64') { throw 'ARM64 native mapping failed' }
$asset = 'lla-windows-amd64.exe'
$hash = 'a' * 64
if ((Get-LlaChecksum "$hash  $asset`n" $asset) -ne $hash) { throw 'Checksum parsing failed' }
try { Get-LlaChecksum "$hash  $asset.old`n" $asset | Out-Null; throw 'Inexact checksum entry was accepted' } catch {
    if ($_.Exception.Message -eq 'Inexact checksum entry was accepted') { throw }
}
try { Resolve-LlaArchitecture 'x86' '' | Out-Null; throw 'x86 was accepted' } catch {
    if ($_.Exception.Message -eq 'x86 was accepted') { throw }
}

$detectedAsset = "lla-windows-$(Resolve-LlaArchitecture).exe"
if (-not $ExpectedAsset) { $ExpectedAsset = $detectedAsset }
if ($detectedAsset -cne $ExpectedAsset) {
    throw "Installer selected '$detectedAsset' for a runner expecting '$ExpectedAsset'"
}
$expectedHash = (Get-FileHash -Algorithm SHA256 $binaryPath).Hash.ToLowerInvariant()
$mock = @{
    WebRequests = @()
    ReleaseRequests = @()
    Releases = @()
    ManifestHash = $expectedHash
}
function Invoke-RestMethod {
    param([string]$Uri)
    $mock.ReleaseRequests += $Uri
    return $mock.Releases
}

function Invoke-WebRequest {
    param(
        [Parameter(Mandatory = $true)][string]$Uri,
        [Parameter(Mandatory = $true)][string]$OutFile,
        [switch]$UseBasicParsing
    )

    if (-not $UseBasicParsing) {
        throw "Invoke-WebRequest did not request basic parsing for '$Uri'."
    }
    $mock.WebRequests += $Uri
    if ($Uri.EndsWith('.exe')) {
        Copy-Item $binaryPath $OutFile
    } else {
        # Match Windows PowerShell 5.1 behavior for GitHub's binary checksum response
        # while ensuring the installer decodes the downloaded file explicitly.
        [IO.File]::WriteAllBytes(
            $OutFile,
            [Text.Encoding]::UTF8.GetBytes("$($mock.ManifestHash)  $ExpectedAsset`n")
        )
    }
}

$originalUserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$originalProcessPath = $env:Path
$temporaryRoot = if ([string]::IsNullOrWhiteSpace($env:RUNNER_TEMP)) {
    [IO.Path]::GetTempPath()
} else {
    $env:RUNNER_TEMP
}
$customInstall = Join-Path $temporaryRoot ("lla-custom-install-" + [Guid]::NewGuid())
$destination = Join-Path $customInstall 'lla.exe'
$api = 'https://api.github.com/repos/chaqchase/lla/releases'
$previewApi = "${api}?per_page=100"
$isWindowsHost = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
if ($isWindowsHost) {
    # Each mock URL serves the same candidate, including the pinned and preview tags.
    $candidateVersion = (& $binaryPath --version) -join "`n"
    if ($LASTEXITCODE -ne 0 -or $candidateVersion -notmatch '^lla \d+\.\d+\.\d+') {
        throw "Could not read the candidate version from '$binaryPath'"
    }
}

function Assert-Install {
    param([hashtable]$Options, [string]$Tag, [string]$Endpoint)
    $mock.ReleaseRequests = @()
    $mock.WebRequests = @()
    & $installer @Options -InstallDir $customInstall -NoPathUpdate
    if (($mock.ReleaseRequests -join ',') -ne $Endpoint) { throw "Unexpected lookup for $Tag" }
    $base = "https://github.com/chaqchase/lla/releases/download/$Tag"
    if (($mock.WebRequests -join ',') -cne "$base/$ExpectedAsset,$base/SHA256SUMS") {
        throw "Unexpected downloads for $Tag"
    }
    if ((Get-FileHash -Algorithm SHA256 $destination).Hash -ne $expectedHash) {
        throw "Installed bytes differ for $Tag"
    }
    if ($isWindowsHost) {
        $installedVersion = (& $destination --version) -join "`n"
        if ($LASTEXITCODE -ne 0 -or $installedVersion -cne $candidateVersion) {
            throw "Installed executable for $Tag did not report '$candidateVersion'"
        }
    }
}

function Assert-Rejected {
    param([hashtable]$Options, [string]$Reason, [int]$DownloadCount = 0)
    [IO.File]::WriteAllText($destination, 'existing binary')
    $mock.WebRequests = @()
    $mock.ReleaseRequests = @()
    $failure = $null
    try { & $installer @Options -InstallDir $customInstall -NoPathUpdate }
    catch { $failure = $_ }
    if ($null -eq $failure -or $failure.Exception.Message -notmatch $Reason) {
        throw "Expected rejection matching '$Reason', received '$failure'"
    }
    if ($mock.WebRequests.Count -ne $DownloadCount -or [IO.File]::ReadAllText($destination) -ne 'existing binary') {
        throw "Unexpected download or overwrite for '$Reason'"
    }
}

try {
    $stable = @{ tag_name = 'v0.9.3'; draft = $false; prerelease = $false }
    $preview = @{ tag_name = 'v0.9.4-preview.10'; draft = $false; prerelease = $true }
    $mock.Releases = $stable
    Assert-Install @{} 'v0.9.3' "$api/latest"
    Assert-Install @{ Version = '0.9.2' } 'v0.9.2' ''
    Assert-Install @{ Version = 'v0.9.4-preview.2' } 'v0.9.4-preview.2' ''
    Assert-Rejected @{ Version = ' ' } 'Version must not be empty'
    Assert-Rejected @{ Version = '0.9.3'; Channel = 'stable' } 'either -Version or -Channel'
    Assert-Rejected @{ Version = '0.9.3'; Channel = 'preview' } 'either -Version or -Channel'
    Assert-Rejected @{ Channel = 'nightly' } 'Channel'

    $mock.Releases = @(
        @{ tag_name = 'v0.9.4-preview.2'; draft = $false; prerelease = $true }
        @{ tag_name = 'v0.9.5-preview.1'; draft = $true; prerelease = $true }
        @{ tag_name = 'v0.9.6-preview.1'; draft = $false; prerelease = $false }
        $preview
        $stable
        @{ tag_name = 'v1.0.0'; draft = $true; prerelease = $false }
    )
    Assert-Install @{ Channel = 'preview' } $preview.tag_name $previewApi
    $mock.ManifestHash = '0' * 64
    Assert-Rejected @{ Channel = 'preview' } 'Checksum verification failed' 2
    $mock.ManifestHash = $expectedHash
    $mock.Releases = @($preview, @{ tag_name = 'v0.10.0-preview.1'; draft = $false; prerelease = $true })
    Assert-Install @{ Channel = 'preview' } 'v0.10.0-preview.1' $previewApi
    $mock.Releases = $stable
    Assert-Install @{ Channel = 'stable' } 'v0.9.3' "$api/latest"
    $mock.Releases = $preview
    Assert-Rejected @{} 'No valid published stable'

    foreach ($tag in @('v0.9.4', 'v0.10.0')) {
        $mock.Releases = @($preview, @{ tag_name = $tag; draft = $false; prerelease = $false })
        Assert-Rejected @{ Channel = 'preview' } 'No current preview'
    }
    $mock.Releases = @()
    Assert-Rejected @{ Channel = 'preview' } 'No current preview'
    $mock.Releases = @(
        @{ tag_name = 'v0.9.4-preview.1'; prerelease = $true }
        @{ tag_name = 'v0.9.4-preview.2'; draft = $false; prerelease = 'true' }
        @{ tag_name = 'v0.9.4-preview.3'; draft = $true; prerelease = $true }
    )
    foreach ($tag in @('0.9.4-preview.1', 'v00.9.4-preview.1', 'v0.09.4-preview.1', 'v0.9.04-preview.1',
            'v0.9.4-preview.0', 'v0.9.4-preview.01', 'v0.9.4-preview.1+build', 'v0.9.4-PREVIEW.1', 'v0.9.4-beta.1')) {
        $mock.Releases += @{ tag_name = $tag; draft = $false; prerelease = $true }
    }
    Assert-Rejected @{ Channel = 'preview' } 'No current preview'
    $mock.Releases = @($stable) * 100 + @($preview)
    Assert-Rejected @{ Channel = 'preview' } 'No current preview'
    Write-Host "PASS $ExpectedAsset stable, preview, numeric order, pins, invalid metadata, supersession, checksums and preservation"
    if ([Environment]::GetEnvironmentVariable('Path', 'User') -ne $originalUserPath) { throw '-NoPathUpdate changed the user PATH' }

    if ($isWindowsHost) {
        Add-LlaToUserPath $customInstall
        $userEntries = @([Environment]::GetEnvironmentVariable('Path', 'User') -split ';')
        if (-not ($userEntries -contains $customInstall)) { throw 'User PATH was not updated' }
        Add-LlaToUserPath $customInstall
        $matches = @([Environment]::GetEnvironmentVariable('Path', 'User') -split ';' | Where-Object { $_ -eq $customInstall })
        if ($matches.Count -ne 1) { throw 'User PATH update was not idempotent' }
    }
} finally {
    if ($isWindowsHost) { [Environment]::SetEnvironmentVariable('Path', $originalUserPath, 'User') }
    $env:Path = $originalProcessPath
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $customInstall
}
