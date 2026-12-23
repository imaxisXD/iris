# Assembles what the installer carries, in -Out: iris.exe and the helper beside it, all in one
# folder (no llama\ folder, no llama-server.exe: llama.cpp runs inside iris-brain.exe).
#   pwsh gpui/windows/bundle.ps1 -Iris <iris.exe> -BrainBin <swift build bin dir> -Out <folder> [-LlamaDir <dir>] [-Arch x64|arm64]
#     -LlamaDir  llama.cpp as fetch-llama.ps1 or build-llama.ps1 lays it out, the one the brain was
#                built against. Default $env:IRIS_LLAMA_DIR, else $env:RUNNER_TEMP\llama-sdk (CI),
#                else Vendor\llama.cpp\<tag>-win-vulkan-<arch>. When it has no bin\llama.dll,
#                fetch-llama.ps1 fills it first.
#     -Arch      which Windows the bundle is for. Default: this PC's own (arm64 on Windows on ARM).
#                Everything in one bundle is one architecture: a DLL of the other kind beside
#                iris.exe stops it from starting (0xc000007b), so every file is checked.
# The helper is iris-brain.exe with Swift's runtime, the 19 llama.cpp DLLs of scripts/llama/PIN's
# WIN_RUNTIME_ALLOWLIST (4 core + 14 CPU variants + ggml-vulkan.dll; arm64: the 5 of
# WIN_RUNTIME_ALLOWLIST_ARM64; the brain loads them from its own folder) with their licences, and
# Microsoft's C++ runtime, which a fresh PC has none of (measured in a Windows 11 VM). Not
# Microsoft's OpenMP (vcomp140): upstream's llama.cpp is built with clang and brings LLVM's
# libomp.dll, which is on the list.
param([string]$Iris, [string]$BrainBin, [string]$Out, [string]$LlamaDir = "", [ValidateSet("", "x64", "arm64")][string]$Arch = "")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
if (-not $Arch) {
  $Arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [System.Runtime.InteropServices.Architecture]::Arm64) { "arm64" } else { "x64" }
}
$allowKey = if ($Arch -eq "arm64") { "WIN_RUNTIME_ALLOWLIST_ARM64" } else { "WIN_RUNTIME_ALLOWLIST" }
$allowCount = if ($Arch -eq "arm64") { 5 } else { 19 }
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
foreach ($key in 'LLAMA_TAG', $allowKey) { if (-not $pin[$key]) { throw "scripts/llama/PIN has no $key" } }
$allow = @($pin[$allowKey] -split '\s+' | Where-Object { $_ } | Sort-Object -Unique)
if ($allow.Count -ne $allowCount) { throw "PIN: $allowKey names $($allow.Count) DLLs, expected $allowCount" }

# Where llama.cpp is.
if (-not $LlamaDir) { $LlamaDir = $env:IRIS_LLAMA_DIR }
if (-not $LlamaDir -and $env:RUNNER_TEMP) { $LlamaDir = Join-Path $env:RUNNER_TEMP "llama-sdk" }
if (-not $LlamaDir) { $LlamaDir = Join-Path $root "Vendor\llama.cpp\$($pin['LLAMA_TAG'])-win-vulkan-$Arch" }
$LlamaDir = [System.IO.Path]::GetFullPath($LlamaDir, (Get-Location).Path)
$llamaBin = Join-Path $LlamaDir "bin"
if (-not (Test-Path -LiteralPath (Join-Path $llamaBin "llama.dll") -PathType Leaf)) {
  "llama.cpp: none in $LlamaDir, fetching it"
  & pwsh -NoProfile -File (Join-Path $PSScriptRoot "fetch-llama.ps1") -Arch $Arch -Out $LlamaDir
  if ($LASTEXITCODE -ne 0) { throw "fetch-llama.ps1 failed ($LASTEXITCODE)" }
}
# Every one of them, before anything is copied: a bundle missing one CPU variant would start
# and then fail on the PCs that need it.
$missing = @($allow | Where-Object { -not (Test-Path -LiteralPath (Join-Path $llamaBin $_) -PathType Leaf) })
if ($missing.Count -gt 0) { throw "$llamaBin lacks $($missing.Count) of the $allowCount llama.cpp DLLs: $($missing -join ', ')" }
if (-not (Test-Path -LiteralPath (Join-Path $llamaBin "LICENSE") -PathType Leaf)) { throw "$llamaBin has no LICENSE (llama.cpp's licence goes with its DLLs)" }

New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item -LiteralPath $Iris -Destination "$Out\iris.exe"
Copy-Item -LiteralPath "$BrainBin\iris-brain.exe" -Destination $Out
Get-ChildItem "$BrainBin\*.dll" -ErrorAction SilentlyContinue | Copy-Item -Destination $Out
$rt = Split-Path (Get-Command swiftCore.dll).Source
Get-ChildItem "$rt\*.dll" | Copy-Item -Destination $Out
# Microsoft's C++ runtime, once (from Visual Studio's redistributable folder).
# Any product: the Build Tools alone have it too.
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
if (-not $vs) { throw "vswhere found no Visual Studio: install its C++ tools (the Build Tools are enough)" }
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\$Arch\Microsoft.VC*.CRT" -Directory | Sort-Object FullName | Select-Object -Last 1
if (-not $crt) { throw "no $Arch Microsoft.VC*.CRT under $vs\VC\Redist\MSVC" }
Copy-Item "$($crt.FullName)\*.dll" $Out
# Microsoft's ARM64 folder (and Swift's runtime beside it) also carries vcruntime140_1.dll, which
# is x64 code for programs that mix the two. Nothing native asks for it, and Iris ships none of
# the other architecture, so it stays out.
if ($Arch -eq "arm64") { Remove-Item -LiteralPath (Join-Path $Out "vcruntime140_1.dll") -Force -ErrorAction SilentlyContinue }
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

# One architecture throughout: every .exe and .dll's header says the machine it is for.
$wantMachine = if ($Arch -eq "arm64") { 0xAA64 } else { 0x8664 }
$wrong = @()
foreach ($f in Get-ChildItem -LiteralPath $Out -File | Where-Object { $_.Extension -in '.exe', '.dll' }) {
  $b = [System.IO.File]::ReadAllBytes($f.FullName)
  if ($b.Length -lt 0x40 -or $b[0] -ne 0x4D -or $b[1] -ne 0x5A) { $wrong += "$($f.Name) (not a program)"; continue }
  $pe = [System.BitConverter]::ToInt32($b, 0x3C)
  if ($pe -lt 0 -or $pe + 6 -gt $b.Length) { $wrong += "$($f.Name) (no PE header)"; continue }
  $machine = [System.BitConverter]::ToUInt16($b, $pe + 4)
  if ($machine -ne $wantMachine) { $wrong += ("{0} (machine 0x{1:X4})" -f $f.Name, $machine) }
}
if ($wrong.Count -gt 0) { throw "the $Arch bundle has files of another architecture: $($wrong -join ', ')" }
"architecture: every .exe and .dll in $Out is $Arch"

# One flat folder, and nothing of the server Iris used to start.
if (Test-Path -LiteralPath (Join-Path $Out "llama")) { throw "$Out\llama exists: the bundle is one flat folder now (clear $Out and run this again)" }
$servers = @(Get-ChildItem -LiteralPath $Out -Recurse -File -Filter "llama-server.exe")
if ($servers.Count -gt 0) { throw "llama-server.exe is in the bundle: $($servers.FullName -join ', ')" }

# Manifest of every file this installer owns, so moving Iris by running the installer again can
# remove only Iris's own files from the previous folder without touching anything else there.
$manifestPath = Join-Path $Out "iris-files.txt"
$outRoot = (Resolve-Path -LiteralPath $Out).Path.TrimEnd('\', '/')
$manifestEntries = @(
  Get-ChildItem -LiteralPath $Out -Recurse -File |
    Where-Object { $_.Name -ne "iris-files.txt" } |
    ForEach-Object { $_.FullName.Substring($outRoot.Length + 1).Replace('/', '\') } |
    Sort-Object -Unique
) + @("iris-files.txt")
[System.IO.File]::WriteAllLines($manifestPath, $manifestEntries, (New-Object System.Text.UTF8Encoding($false)))

$files = @(Get-ChildItem -LiteralPath $Out -Recurse -File)
$bytes = ($files | Measure-Object Length -Sum).Sum
"llama.cpp: {0} DLLs, {1:N2} MB" -f $allow.Count, ((($allow | ForEach-Object { (Get-Item -LiteralPath (Join-Path $Out $_)).Length }) | Measure-Object -Sum).Sum / 1MB)
"llama-server.exe: 0 in $Out"
"manifest: $($manifestEntries.Count) entries in $manifestPath"
"{0:N2} MB ({1:N0} bytes) in {2} files in {3}" -f ($bytes / 1MB), $bytes, $files.Count, $Out
