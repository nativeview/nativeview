param(
    [switch]$DebugBuild,
    [switch]$Run,
    [ValidateSet("windows", "skia")]
    [string]$Shell = "windows"
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ExampleDir = Split-Path -Parent $ScriptDir
$RepoRoot = (Resolve-Path (Join-Path $ExampleDir "..\..\..\..")).Path

$ProfileDir = if ($DebugBuild) { "debug" } else { "release" }
$CargoProfileArgs = if ($DebugBuild) { @() } else { @("--release") }
$CmakeConfig = if ($DebugBuild) { "Debug" } else { "Release" }

$BuildDir = Join-Path $ScriptDir "build"
$StageDir = Join-Path $BuildDir "app"
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$ExampleTargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $ExampleDir "target" }

Write-Host "==> [1/3] Building nve_camera_demo.dll ($ProfileDir)..."
$env:RUSTC_WRAPPER = ""
$env:CARGO_INCREMENTAL = "0"
& cargo build --manifest-path (Join-Path $ExampleDir "Cargo.toml") --lib @CargoProfileArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build nve_camera_demo failed" }

$DemoDll = Join-Path $ExampleTargetRoot "$ProfileDir\nve_camera_demo.dll"
if (-not (Test-Path $DemoDll)) { throw "Expected DLL not found at $DemoDll" }

$A11yDll = $null
if ($Shell -eq "windows") {
    Write-Host "==> [2/3] Generating ABI headers & building nve_windows_shell.exe (-DNVE_ENABLE_CAMERA=ON, $CmakeConfig)..."
    Push-Location $RepoRoot
    try {
        & cargo run --locked -q -p nve-cli -- codegen abi
        if ($LASTEXITCODE -ne 0) { throw "nve codegen abi failed" }
    } finally {
        Pop-Location
    }

    $CmakeBuild = Join-Path $BuildDir "cmake-windows"
    & cmake -S (Join-Path $RepoRoot "hosts\windows-shell") -B $CmakeBuild -DNVE_ENABLE_CAMERA=ON
    if ($LASTEXITCODE -ne 0) { throw "cmake configure hosts/windows-shell failed" }
    & cmake --build $CmakeBuild --config $CmakeConfig --target nve_windows_shell
    if ($LASTEXITCODE -ne 0) { throw "cmake build nve_windows_shell failed" }

    $ShellExe = Join-Path $CmakeBuild "$CmakeConfig\nve_windows_shell.exe"
    if (-not (Test-Path $ShellExe)) {
        $ShellExe = Join-Path $CmakeBuild "nve_windows_shell.exe"
    }
    if (-not (Test-Path $ShellExe)) { throw "Expected nve_windows_shell.exe not found" }
    $ShellDir = Split-Path -Parent $ShellExe
    $A11yDll = Join-Path $ShellDir "nve_accessibility_windows.dll"
    if (-not (Test-Path $A11yDll)) {
        throw "Expected nve_accessibility_windows.dll not found next to $ShellExe"
    }
    $StagedExe = Join-Path $StageDir "nve_windows_shell.exe"
} else {
    Write-Host "==> [2/3] Building nve-skia-shell.exe ($ProfileDir)..."
    Push-Location $RepoRoot
    try {
        & cargo build --locked -p nve-skia-shell @CargoProfileArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build nve-skia-shell failed" }
    } finally {
        Pop-Location
    }
    $TargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
    $ShellExe = Join-Path $TargetRoot "$ProfileDir\nve-skia-shell.exe"
    if (-not (Test-Path $ShellExe)) { throw "Expected nve-skia-shell.exe not found at $ShellExe" }
    $StagedExe = Join-Path $StageDir "nve-skia-shell.exe"
}

Write-Host "==> [3/3] Staging runnable folder $StageDir..."
Copy-Item -Force $DemoDll (Join-Path $StageDir "nve_camera_demo.dll")
Copy-Item -Force $ShellExe $StagedExe
if ($A11yDll) {
    Copy-Item -Force $A11yDll (Join-Path $StageDir "nve_accessibility_windows.dll")
}

Write-Host "==> Ready: $StageDir"
if ($Run) {
    & $StagedExe --dylib (Join-Path $StageDir "nve_camera_demo.dll")
}
