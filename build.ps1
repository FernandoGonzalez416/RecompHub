# RecompHub - Windows build and dev helper script
param(
    [switch]$Dev,
    [switch]$Release,
    [switch]$NoBundle
)

$ErrorActionPreference = "Stop"
$ProjectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
$VcVars = "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat"

if (-not (Test-Path $VcVars)) {
    $vswhere = "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $vsPath = & $vswhere -latest -products * -property installationPath
        if ($vsPath) {
            $candidate = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
            if (Test-Path $candidate) { $VcVars = $candidate }
        }
    }
}

$env:PATH = "$CargoBin;$env:PATH"

if ($Dev) {
    cmd /c "call `"$VcVars`" >nul && cd /d `"$ProjectRoot`" && npm run tauri dev"
} elseif ($NoBundle) {
    cmd /c "call `"$VcVars`" >nul && cd /d `"$ProjectRoot`" && npm run tauri build -- --no-bundle"
} else {
    cmd /c "call `"$VcVars`" >nul && cd /d `"$ProjectRoot`" && npm run tauri build"
}
