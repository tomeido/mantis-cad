# Run on a clean Windows runner or in a disposable Windows user account.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$PackageDirectory)

$ErrorActionPreference = "Stop"
$files = @(Get-ChildItem -LiteralPath $PackageDirectory -Filter "mantis-cad-*-windows-x86_64-setup.exe" -File)
if ($files.Count -ne 1) { throw "Expected one Windows x64 installer" }
$setup = $files[0]
if ($setup.Length -gt 8MB) { throw "Installer exceeds 8 MiB" }
$zip = Join-Path $setup.DirectoryName ($setup.Name -replace '-setup.exe$', '.zip')
$productKey = 'HKCU:\Software\MantisCAD'
$removeKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MantisCAD'
$shortcuts = Join-Path ([Environment]::GetFolderPath('Programs')) 'MantisCAD'
if ((Test-Path $productKey) -or (Test-Path $removeKey) -or (Test-Path -LiteralPath $shortcuts)) {
    throw "Run the installer smoke test in a disposable account without an existing installation"
}

function Run-Installer([string]$Executable, [string]$Arguments) {
    $process = Start-Process -FilePath $Executable -ArgumentList $Arguments -PassThru
    if (!$process.WaitForExit(120000)) {
        $process.Kill()
        throw "Timed out running $Executable"
    }
    if ($process.ExitCode -ne 0) { throw "$Executable exited with code $($process.ExitCode)" }
}

$root = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("Mantis QA " + [Guid]::NewGuid()))
$install = Join-Path $root.FullName 'Installed files'
$archive = Join-Path $root.FullName 'Portable archive'
$installed = Join-Path $install 'MantisCAD.exe'
$uninstall = Join-Path $install 'Uninstall.exe'
$removeCopy = Join-Path $root.FullName 'Uninstall.exe'
$marker = Join-Path $install 'user-file.txt'
$installerHash = (Get-FileHash -LiteralPath $setup.FullName).Hash.ToLowerInvariant()

function Test-Installation {
    $actual = (Get-FileHash -LiteralPath $installed).Hash
    if ($actual -ne $expected) { throw "Installed executable differs from the portable build" }
    $registry = Get-ItemProperty -LiteralPath $removeKey
    if ($registry.InstallLocation -ne $install) { throw "Unexpected uninstall registry entry" }
    if (!(Test-Path -LiteralPath (Join-Path $shortcuts 'MantisCAD.lnk'))) { throw "Missing application shortcut" }
    if (!(Test-Path -LiteralPath $uninstall)) { throw "Missing uninstaller" }
}

try {
    Expand-Archive -LiteralPath $zip -DestinationPath $archive
    $portable = @(Get-ChildItem -LiteralPath $archive -Recurse -File -Filter MantisCAD.exe)
    if ($portable.Count -ne 1) { throw "Expected one MantisCAD.exe in the portable archive" }
    $expected = (Get-FileHash -LiteralPath $portable[0].FullName).Hash

    # NSIS takes the remainder of the command line as the directory after /D=.
    Run-Installer $setup.FullName "/S /D=$install"
    Test-Installation
    Set-Content -LiteralPath $marker -Value 'preserve this file'
    Run-Installer $setup.FullName "/S /D=$install"
    Test-Installation
    if ((Get-Content -LiteralPath $marker -Raw).Trim() -ne 'preserve this file') { throw "Upgrade changed user files" }

    # The staging copy permits synchronous execution without holding open the installed uninstaller.
    Copy-Item -LiteralPath $uninstall -Destination $removeCopy
    Run-Installer $removeCopy "/S _?=$install"
    if ((Test-Path -LiteralPath $installed) -or (Test-Path -LiteralPath $uninstall) -or
        (Test-Path $productKey) -or (Test-Path $removeKey) -or (Test-Path -LiteralPath $shortcuts)) {
        throw "Uninstall left installed files or registration"
    }
    if ((Get-Content -LiteralPath $marker -Raw).Trim() -ne 'preserve this file') { throw "Uninstall changed user files" }

    [ordered]@{
        installer_bytes = $setup.Length
        installer_sha256 = $installerHash
        executable_sha256 = $expected.ToLowerInvariant()
        install = $true
        upgrade = $true
        uninstall = $true
    } | ConvertTo-Json
} finally {
    Remove-Item -LiteralPath $root.FullName -Recurse -Force
}
