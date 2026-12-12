# Run only on a disposable Windows CI machine with Yak downloaded by the workflow.
param([Parameter(Mandatory)][string]$ZipPath, [Parameter(Mandatory)][string]$YakPath)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:RUNNER_TEMP 'Review test 한글'
$kit = Join-Path $root 'Extracted files'
$rhino = Join-Path $env:ProgramFiles 'Rhino 8\System'
$yak = Join-Path $rhino 'Yak.exe'
$installer = Join-Path $kit 'Install.cmd'
function Test-Installer([int]$Code, [string]$Message) {
    $log = (& $installer --non-interactive | Out-String)
    Write-Host $log
    if ($LASTEXITCODE -ne $Code -or !$log.Contains($Message)) {
        throw "Installer did not return $Code and report '$Message'"
    }
}
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This test installs and removes a package on a clean CI runner' }
$existing = & $YakPath list
if ($LASTEXITCODE -or ($existing -match '^MantisCAD-Review ')) { throw 'Expected a clean Yak profile' }
Expand-Archive -LiteralPath $ZipPath -DestinationPath $kit
$package = (Get-Item "$kit\*.yak").FullName
$bytes = [IO.File]::ReadAllBytes($package)
if (Test-Path -LiteralPath $rhino) { throw 'Expected a runner without Rhino' }
try {
    Test-Installer 1 'Rhino 8 Yak.exe not found'
    New-Item -ItemType Directory -Path $rhino -Force | Out-Null
    Copy-Item -LiteralPath $YakPath -Destination $yak
    Remove-Item -LiteralPath $package
    Test-Installer 1 'Missing package'
    [IO.File]::WriteAllText($package, 'changed bytes')
    Test-Installer 1 'SHA-256 mismatch'
    [IO.File]::WriteAllBytes($package, $bytes)
    Test-Installer 0 'Verified local install of MantisCAD-Review (0.1.0-beta.1)'
    Test-Installer 0 'Already installed'
} finally {
    if (Test-Path -LiteralPath $yak) { Remove-Item -LiteralPath $yak }
}
function Test-InstalledPackageAndRemove {
    $installed = & $YakPath list
    if ($LASTEXITCODE -or $installed -notcontains 'MantisCAD-Review (0.1.0-beta.1)') { throw 'Wrong package' }
    & $YakPath uninstall MantisCAD-Review
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $remaining = & $YakPath list
    if ($LASTEXITCODE -or ($remaining -match '^MantisCAD-Review ')) { throw 'Uninstall failed' }
}

Test-InstalledPackageAndRemove

# A shared folder can act as the only package source, including paths with spaces and Unicode.
$found = & $YakPath search --all --prerelease "--source=$kit" MantisCAD-Review
if ($LASTEXITCODE -or $found -notcontains 'MantisCAD-Review (0.1.0-beta.1)') { throw 'Package missing from local source' }
& $YakPath install "--source=$kit" MantisCAD-Review 0.1.0-beta.1
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Test-InstalledPackageAndRemove
