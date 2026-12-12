@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "MANTIS_KIT_DIR=%~dp0"
echo MantisCAD Review for Rhino 8 - 0.1.0-beta.1
echo Checking the local package. See README.txt for instructions.
echo.
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command ^
  "$ErrorActionPreference = 'Stop';" ^
  "try {" ^
    "$package = Join-Path $env:MANTIS_KIT_DIR 'MantisCAD-Review-0.1.0-beta.1-rh8_21-win.yak';" ^
    "$expected = 'be40295a2485c026026a9267ca71ac3770334521c5f1277ca61f4bef273c2891';" ^
    "$version = 'MantisCAD-Review (0.1.0-beta.1)';" ^
    "$yak = Join-Path $env:ProgramFiles 'Rhino 8\System\Yak.exe';" ^
    "if (!(Test-Path -LiteralPath $package -PathType Leaf)) { throw 'Missing package. Extract the entire ZIP to one folder.' }" ^
    "$sha = [Security.Cryptography.SHA256]::Create();" ^
    "$stream = [IO.File]::OpenRead($package);" ^
    "try { $digest = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }" ^
    "finally { $stream.Dispose(); $sha.Dispose() }" ^
    "if ($digest -ne $expected) { throw 'SHA-256 mismatch. Download a fresh ZIP from the official release.' }" ^
    "if (!(Test-Path -LiteralPath $yak -PathType Leaf)) { throw 'Rhino 8 Yak.exe not found. See README.txt for a custom installation.' }" ^
    "if (Get-Process -Name Rhino -ErrorAction SilentlyContinue) { throw 'Close Rhino and Grasshopper, then run Install.cmd again.' }" ^
    "function Get-ReviewVersion {" ^
      "$lines = & $yak list;" ^
      "if ($LASTEXITCODE -ne 0) { throw 'Yak could not list installed packages.' }" ^
      "$lines | Where-Object { $_ -match '^MantisCAD-Review(\s|$)' }" ^
    "};" ^
    "$current = @(Get-ReviewVersion);" ^
    "if ($current.Count -eq 1 -and $current[0] -eq $version) { Write-Host ('Already installed. ' + $version) }" ^
    "elseif ($current.Count -gt 0) { throw 'Another version of MantisCAD Review is installed. No changes made. See README.txt.' }" ^
    "else {" ^
      "& $yak install $package;" ^
      "if ($LASTEXITCODE -ne 0) { throw 'Yak could not install the package.' }" ^
      "$after = @(Get-ReviewVersion);" ^
      "if ($after.Count -ne 1 -or $after[0] -ne $version) { throw 'Could not verify the installed version. Check Yak.exe list.' }" ^
      "Write-Host ('Verified local install of ' + $version);" ^
    "};" ^
    "Write-Host 'Start Rhino, run MantisCADReview and select Lamp.';" ^
  "} catch { Write-Host ('Install stopped. ' + $_.Exception.Message); exit 1 }"
if not "%ERRORLEVEL%"=="0" (
  echo See README.txt for help.
  if /i not "%~1"=="--non-interactive" pause
  exit /b 1
)
if /i not "%~1"=="--non-interactive" pause
exit /b 0
