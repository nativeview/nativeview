param(
    [switch]$DebugBuild,
    [switch]$SkipPreview
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$DemoDir = Split-Path -Parent $ScriptDir
$RepoRoot = Resolve-Path (Join-Path $DemoDir "..\..\..\..")
$Profile = if ($DebugBuild) { "debug" } else { "release" }
$CmakeCfg = if ($DebugBuild) { "Debug" } else { "Release" }
$BuildDir = Join-Path $ScriptDir "build"

Write-Host "==> [1/4] Generating NV ABI / C++ headers..."
Push-Location $RepoRoot
try {
    cargo run --locked -q -p nativeview-xtask -- codegen abi
} finally {
    Pop-Location
}

Write-Host "==> [2/4] Building nativeview-example-widgets-demo staticlib ($Profile)..."
$CargoArgs = @("build", "--manifest-path", (Join-Path $DemoDir "Cargo.toml"), "--lib")
if (-not $DebugBuild) { $CargoArgs += "--release" }
& cargo @CargoArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $DemoDir "target" }
$StaticLib = Join-Path $TargetDir "$Profile\nativeview_widgets_demo.lib"
if (-not (Test-Path $StaticLib)) {
    throw "Missing Rust staticlib at $StaticLib"
}

Write-Host "==> [3/4] Configuring & building nv_widgets_demo_windows (MSVC /W4 /WX)..."
cmake -S $ScriptDir -B $BuildDir `
    "-DNV_WIDGETS_DEMO_STATICLIB=$StaticLib"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cmake --build $BuildDir --config $CmakeCfg --parallel
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$Exe = Join-Path $BuildDir "$CmakeCfg\nv_widgets_demo_windows.exe"
if (-not (Test-Path $Exe)) {
    $Exe = Join-Path $BuildDir "nv_widgets_demo_windows.exe"
}

if (-not $SkipPreview) {
    Write-Host "==> [4/4] Running Adaptive Cards 1.5 live preview..."
    & $Exe --preview | Out-Host
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host "Built Windows Widgets Demo executable: $Exe"
