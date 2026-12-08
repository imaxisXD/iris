# Assembles what the installer carries, in -Out: iris.exe and the helper beside it, all in one
# folder (no llama\ folder, no llama-server.exe: llama.cpp runs inside iris-brain.exe).
#   pwsh gpui/windows/bundle.ps1 -Iris <iris.exe> -BrainBin <swift build bin dir> -Out <folder> [-LlamaDir <dir>]
#     -LlamaDir  llama.cpp as fetch-llama.ps1 or build-llama.ps1 lays it out, the one the brain was
#                built against. Default $env:IRIS_LLAMA_DIR, else $env:RUNNER_TEMP\llama-sdk (CI),
#                else Vendor\llama.cpp\<tag>-win-vulkan-x64. When it has no bin\llama.dll,
#                fetch-llama.ps1 fills it first.
# The helper is iris-brain.exe with Swift's runtime, the 19 llama.cpp DLLs of scripts/llama/PIN's
# WIN_RUNTIME_ALLOWLIST (4 core + 14 CPU variants + ggml-vulkan.dll; the brain loads them from its
# own folder) with their licences, and
# Microsoft's C++ runtime, which a fresh PC has none of (measured in a Windows 11 VM). Not
# Microsoft's OpenMP (vcomp140): upstream's llama.cpp is built with clang and brings LLVM's
# libomp.dll, which is on the list.
param([string]$Iris, [string]$BrainBin, [string]$Out, [string]$LlamaDir = "")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
foreach ($need in @{ Iris = $Iris; BrainBin = $BrainBin; Out = $Out }.GetEnumerator()) {
  if (-not $need.Value) { throw "bundle.ps1 needs -$($need.Key)" }
}
if (-not (Test-Path -LiteralPath $Iris -PathType Leaf)) { throw "no iris.exe at $Iris" }
if (-not (Test-Path -LiteralPath "$BrainBin\iris-brain.exe" -PathType Leaf)) { throw "no iris-brain.exe in $BrainBin" }

# scripts/llama/PIN, read as data (as fetch-llama.ps1 reads it).
$pin = @{}
foreach ($line in Get-Content -LiteralPath (Join-Path $root "scripts/llama/PIN")) {
  if ($line -match '^([A-Za-z0-9_]+)=(.*)$') { $pin[$Matches[1]] = $Matches[2].Trim() }
}
foreach ($key in 'LLAMA_TAG', 'WIN_RUNTIME_ALLOWLIST') { if (-not $pin[$key]) { throw "scripts/llama/PIN has no $key" } }
$allow = @($pin['WIN_RUNTIME_ALLOWLIST'] -split '\s+' | Where-Object { $_ } | Sort-Object -Unique)
if ($allow.Count -ne 19) { throw "PIN: WIN_RUNTIME_ALLOWLIST names $($allow.Count) DLLs, expected 19" }

# Where llama.cpp is.
if (-not $LlamaDir) { $LlamaDir = $env:IRIS_LLAMA_DIR }
if (-not $LlamaDir -and $env:RUNNER_TEMP) { $LlamaDir = Join-Path $env:RUNNER_TEMP "llama-sdk" }
if (-not $LlamaDir) { $LlamaDir = Join-Path $root "Vendor\llama.cpp\$($pin['LLAMA_TAG'])-win-vulkan-x64" }
$LlamaDir = [System.IO.Path]::GetFullPath($LlamaDir, (Get-Location).Path)
$llamaBin = Join-Path $LlamaDir "bin"
if (-not (Test-Path -LiteralPath (Join-Path $llamaBin "llama.dll") -PathType Leaf)) {
  "llama.cpp: none in $LlamaDir, fetching it"
  & pwsh -NoProfile -File (Join-Path $PSScriptRoot "fetch-llama.ps1") -Out $LlamaDir
  if ($LASTEXITCODE -ne 0) { throw "fetch-llama.ps1 failed ($LASTEXITCODE)" }
}
# Every one of the 19, before anything is copied: a bundle missing one CPU variant would start
# and then fail on the PCs that need it.
$missing = @($allow | Where-Object { -not (Test-Path -LiteralPath (Join-Path $llamaBin $_) -PathType Leaf) })
if ($missing.Count -gt 0) { throw "$llamaBin lacks $($missing.Count) of the 19 llama.cpp DLLs: $($missing -join ', ')" }
if (-not (Test-Path -LiteralPath (Join-Path $llamaBin "LICENSE") -PathType Leaf)) { throw "$llamaBin has no LICENSE (llama.cpp's licence goes with its DLLs)" }

New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item -LiteralPath $Iris -Destination "$Out\iris.exe"
Copy-Item -LiteralPath "$BrainBin\iris-brain.exe" -Destination $Out
Get-ChildItem "$BrainBin\*.dll" -ErrorAction SilentlyContinue | Copy-Item -Destination $Out
$rt = Split-Path (Get-Command swiftCore.dll).Source
Get-ChildItem "$rt\*.dll" | Copy-Item -Destination $Out
# Microsoft's C++ runtime, once (from Visual Studio's redistributable folder).
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Sort-Object FullName | Select-Object -Last 1
if (-not $crt) { throw "no Microsoft.VC*.CRT under $vs\VC\Redist\MSVC" }
Copy-Item "$($crt.FullName)\*.dll" $Out
# llama.cpp last, so the pinned DLLs are the ones left if anything above shares a name; then
# checked byte for byte against where they came from.
foreach ($name in $allow) {
  Copy-Item -LiteralPath (Join-Path $llamaBin $name) -Destination (Join-Path $Out $name) -Force
  $from = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $llamaBin $name)).Hash
  $to = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $Out $name)).Hash
  if ($from -ne $to) { throw "$name in $Out isn't the one from $llamaBin" }
}
Copy-Item -LiteralPath (Join-Path $llamaBin "LICENSE") -Destination (Join-Path $Out "LICENSE-llama.cpp.txt") -Force
$omp = Join-Path $llamaBin "LICENSE-LLVM-OpenMP"
if (Test-Path -LiteralPath $omp -PathType Leaf) { Copy-Item -LiteralPath $omp -Destination (Join-Path $Out "LICENSE-LLVM-OpenMP.txt") -Force }

# One flat folder, and nothing of the server Iris used to start.
if (Test-Path -LiteralPath (Join-Path $Out "llama")) { throw "$Out\llama exists: the bundle is one flat folder now (clear $Out and run this again)" }
$servers = @(Get-ChildItem -LiteralPath $Out -Recurse -File -Filter "llama-server.exe")
if ($servers.Count -gt 0) { throw "llama-server.exe is in the bundle: $($servers.FullName -join ', ')" }
$files = @(Get-ChildItem -LiteralPath $Out -Recurse -File)
$bytes = ($files | Measure-Object Length -Sum).Sum
"llama.cpp: {0} DLLs, {1:N2} MB" -f $allow.Count, ((($allow | ForEach-Object { (Get-Item -LiteralPath (Join-Path $Out $_)).Length }) | Measure-Object -Sum).Sum / 1MB)
"llama-server.exe: 0 in $Out"
"{0:N2} MB ({1:N0} bytes) in {2} files in {3}" -f ($bytes / 1MB), $bytes, $files.Count, $Out
