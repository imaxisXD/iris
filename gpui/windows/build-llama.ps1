#Requires -Version 7.0
# Builds llama.cpp for Windows x64 from source at the pin in scripts/llama/PIN (Vulkan GPU +
# all 14 CPU ISA variants as loadable DLLs, clang, /MD, LLVM OpenMP) and lays out exactly what
# gpui/windows/fetch-llama.ps1 lays out from upstream's prebuilt zip:
#   <Out>\bin  the 19 DLLs of WIN_RUNTIME_ALLOWLIST (or 18 CPU-only with -CpuOnly), LICENSE
#              (llama.cpp's MIT licence, the pinned copy in Sources/CIrisLlama/llama-include,
#              hash-checked against PIN) and LICENSE-LLVM-OpenMP
#   <Out>\lib  llama.lib ggml.lib ggml-base.lib: the import libraries the build itself made
#   <Out>\pdb  with -Pdb: the DLLs' PDBs (-Config RelWithDebInfo makes them)
#   <Out>\BUILD-INFO  tag, commit, toolchain, cmake flags, file hashes
# Same flags as upstream's own release job (windows-cpu / x64 in .github/workflows/release.yml) minus
# everything the brain doesn't load: no server, common, tools, tests, examples, mtmd, SSL, RPC, connect.
#
#   pwsh gpui/windows/build-llama.ps1 [-Out <dir>] [-Src <llama.cpp checkout>] [-Work <dir>]
#                                     [-Config Release|RelWithDebInfo] [-Pdb] [-Jobs <n>] [-LlvmBin <dir>] [-KeepWork]
#     -Out      default $env:RUNNER_TEMP\llama on CI, else Vendor/llama.cpp/<tag>-win-cpu-x64
#     -Src      build this checkout (must be exactly LLAMA_COMMIT, clean, not sparse); else a shallow clone
#     -Work     where the clone and the build tree go (kept; reusing it skips the OpenMP download)
#     -LlvmBin  folder with clang 20.x (GGML_OPENMP_FETCH pins LLVM OpenMP 20.1.8 and refuses another major)
# Needs: Visual Studio's C++ tools and Windows SDK (found with vswhere when not already in a developer
# shell), clang 20.x targeting x86_64-pc-windows-msvc, cmake, ninja, git (no -Src), 7-Zip and network
# (the OpenMP runtime is downloaded and hash-checked by llama.cpp's own CMake).
param(
  [string]$Out = "",
  [string]$Src = "",
  [string]$Work = "",
  [ValidateSet("Release", "RelWithDebInfo")]
  [string]$Config = "Release",
  [switch]$Pdb,
  [int]$Jobs = 0,
  [string]$LlvmBin = "",
  [switch]$CpuOnly,
  [switch]$NoOpenMP,
  [switch]$Lto,
  [switch]$KeepWork
)
$ErrorActionPreference = "Stop"
Set-StrictMode -Version 3.0
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path

if ($env:OS -ne 'Windows_NT') { throw "build-llama.ps1 builds the Windows DLLs and runs on Windows only (on a Mac: scripts/llama/build-stripped.sh)" }
if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne [System.Runtime.InteropServices.Architecture]::X64) {
  throw "build-llama.ps1 builds on Windows x64 only"
}

# ---- PIN (key=value, read as data) -------------------------------------------------------------
function Read-Pin([string]$path) {
  $pin = @{}
  foreach ($line in Get-Content -LiteralPath $path) {
    if ($line -match '^\s*(#|$)') { continue }
    if ($line -notmatch '^([A-Za-z0-9_]+)=(.*)$') { throw "PIN: unreadable line: $line" }
    $pin[$Matches[1]] = $Matches[2].Trim()
  }
  foreach ($k in 'LLAMA_TAG', 'LLAMA_COMMIT', 'WIN_RUNTIME_ALLOWLIST') {
    if (-not $pin.ContainsKey($k) -or -not $pin[$k]) { throw "PIN has no $k" }
  }
  $pin
}
function Get-Sha256([string]$path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() }
function Get-HeaderKey([string]$name) { 'HEADER_SHA256_' + ($name -replace '[^A-Za-z0-9]', '_') }
function Invoke-Native([string]$what, [scriptblock]$run) {
  & $run
  if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)" }
}

$pin = Read-Pin (Join-Path $root "scripts/llama/PIN")
$tag = $pin.LLAMA_TAG
$commit = $pin.LLAMA_COMMIT.ToLowerInvariant()
if ($commit -notmatch '^[0-9a-f]{40}$') { throw "PIN: LLAMA_COMMIT isn't a full commit hash" }
$allow = @($pin.WIN_RUNTIME_ALLOWLIST -split '\s+' | Where-Object { $_ })
if ($allow.Count -ne 19) { throw "PIN: WIN_RUNTIME_ALLOWLIST has $($allow.Count) DLLs, expected 19" }
if (@($allow | Where-Object { $_ -like 'ggml-cpu-*.dll' }).Count -ne 14) { throw "PIN: WIN_RUNTIME_ALLOWLIST must name 14 ggml-cpu-*.dll variants" }
if ($allow -notcontains 'ggml-vulkan.dll') { throw "PIN: WIN_RUNTIME_ALLOWLIST must include ggml-vulkan.dll" }
if ($CpuOnly) { $allow = @($allow | Where-Object { $_ -ne 'ggml-vulkan.dll' }) }
if ($NoOpenMP) { $allow = @($allow | Where-Object { $_ -ne 'libomp.dll' }) }

if (-not $Out) {
  $suffix = if ($CpuOnly) { "win-cpu-x64" } else { "win-vulkan-x64" }
  $Out = if ($env:RUNNER_TEMP) { Join-Path $env:RUNNER_TEMP "llama" } else { Join-Path $root "Vendor/llama.cpp/$tag-$suffix" }
}
$Out = [System.IO.Path]::GetFullPath($Out)
if ($Jobs -le 0) { $Jobs = [Environment]::ProcessorCount }
if ($Pdb -and $Config -ne 'RelWithDebInfo') { throw "-Pdb needs -Config RelWithDebInfo (a Release build makes no PDBs)" }

# The output folder is replaced whole: only ever one this or fetch-llama.ps1 made, or an empty one.
function Assert-Replaceable([string]$dir, [string]$marker) {
  if (-not (Test-Path -LiteralPath $dir)) { return }
  if ($marker -and (Test-Path -LiteralPath (Join-Path $dir $marker))) { return }
  foreach ($m in 'BUILD-INFO', 'FETCH-INFO') { if (Test-Path -LiteralPath (Join-Path $dir $m)) { return } }
  if (-not (Get-ChildItem -LiteralPath $dir -Force | Select-Object -First 1)) { return }
  throw "$dir exists and wasn't made by build-llama.ps1 or fetch-llama.ps1 (no BUILD-INFO or FETCH-INFO); move it away first"
}
Assert-Replaceable $Out ""
$stage = "$Out.new"
$stageMarker = ".iris-llama-stage"
Assert-Replaceable $stage $stageMarker

# ---- toolchain -----------------------------------------------------------------------------------
function Find-Exe([string]$name, [string[]]$dirs) {
  foreach ($d in $dirs) {
    if (-not $d) { continue }
    $cand = Join-Path $d "$name.exe"
    if (Test-Path -LiteralPath $cand -PathType Leaf) { return $cand }
  }
  $c = Get-Command $name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($c) { return $c.Source }
  return $null
}
function Add-ToPath([string]$exe) {
  $dir = Split-Path -Parent $exe
  $env:PATH = "$dir;$env:PATH"
}

# Visual Studio's developer environment (Windows SDK headers and libs, link, rc), unless already in one.
if (-not ($env:VCToolsInstallDir -and $env:WindowsSdkDir)) {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
  if (-not (Test-Path -LiteralPath $vswhere)) { throw "no Visual Studio developer shell and no vswhere.exe: install Visual Studio's C++ tools" }
  $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if ($LASTEXITCODE -ne 0 -or -not $vs) { throw "vswhere found no Visual Studio with the x64 C++ tools" }
  $vcvars = Join-Path ($vs | Select-Object -First 1) 'VC\Auxiliary\Build\vcvarsall.bat'
  if (-not (Test-Path -LiteralPath $vcvars)) { throw "no vcvarsall.bat in $vs" }
  # Through a script file, so no quoting has to survive PowerShell -> cmd.
  $envScript = Join-Path ([System.IO.Path]::GetTempPath()) ("iris-vcvars-" + [guid]::NewGuid().ToString("N") + ".cmd")
  try {
    Set-Content -LiteralPath $envScript -Encoding ascii -Value @("@call `"$vcvars`" x64 >nul 2>&1 || exit /b 1", "@set")
    $lines = & cmd.exe /d /c $envScript
    if ($LASTEXITCODE -ne 0) { throw "vcvarsall.bat x64 failed" }
  } finally {
    Remove-Item -LiteralPath $envScript -Force -ErrorAction SilentlyContinue
  }
  foreach ($l in $lines) { if ($l -match '^([^=]+)=(.*)$') { [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2]) } }
  "vs: $vs"
}

# clang 20.x for the MSVC target. The first candidate that is both wins: -LlvmBin, then PATH, then
# Visual Studio's own clang, then a standalone LLVM install.
$clangCandidates = @()
if ($LlvmBin) { $clangCandidates += Join-Path $LlvmBin "clang.exe" }
$onPath = Get-Command clang -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if ($onPath) { $clangCandidates += $onPath.Source }
if ($env:VCINSTALLDIR) { $clangCandidates += Join-Path $env:VCINSTALLDIR "Tools\Llvm\x64\bin\clang.exe" }
$clangCandidates += Join-Path $env:ProgramFiles "LLVM\bin\clang.exe"
$clang = $null
$clangVersion = ""
$seen = @()
foreach ($cand in $clangCandidates) {
  if (-not (Test-Path -LiteralPath $cand -PathType Leaf)) { continue }
  $text = @(& $cand --version 2>$null)
  $first = if ($text.Count -gt 0) { [string]$text[0] } else { "" }
  $target = @($text | Where-Object { $_ -match '^Target:' } | Select-Object -First 1)
  $seen += "$cand ($first; $(if ($target.Count) { $target[0] } else { 'no target' }))"
  if ($first -match 'clang version (\d+)\.' -and (([int]$Matches[1] -eq 20) -or ($NoOpenMP -and [int]$Matches[1] -ge 18)) -and $target.Count -and $target[0] -match 'x86_64-pc-windows-msvc') {
    $clang = $cand
    $clangVersion = $first.Trim()
    break
  }
}
if (-not $clang) {
  $found = if ($seen.Count) { "found: " + ($seen -join '; ') } else { "found none" }
  throw "need clang 20.x targeting x86_64-pc-windows-msvc (llama.cpp's GGML_OPENMP_FETCH pins LLVM OpenMP 20.1.8); $found. Pass -LlvmBin <LLVM 20 bin folder>"
}
Add-ToPath $clang   # cmake/x64-windows-llvm.cmake names bare clang / clang++
"clang: $clang ($clangVersion)"

$cmake = Find-Exe "cmake" @()
$ninja = Find-Exe "ninja" @()
if (-not $cmake) { throw "need cmake on PATH" }
if (-not $ninja) { throw "need ninja on PATH" }
$cmakeVersion = ([string](@(& $cmake --version)[0])).Trim()

# ---- work folders --------------------------------------------------------------------------------
$ownWork = -not $Work
if ($ownWork) {
  # RUNNER_TEMP / LOCALAPPDATA are long paths; GetTempPath() can be an 8.3 short one, which CMake
  # would expand and the prefix map would then miss.
  $base = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } elseif ($env:LOCALAPPDATA) { Join-Path $env:LOCALAPPDATA "Temp" } else { [System.IO.Path]::GetTempPath() }
  $Work = Join-Path $base ("iris-llama-build-" + [guid]::NewGuid().ToString("N").Substring(0, 12))
}
$Work = [System.IO.Path]::GetFullPath($Work)
# The prefix map below goes through CMAKE_C_FLAGS, which splits at spaces.
foreach ($p in @($Work) + @($(if ($Src) { [System.IO.Path]::GetFullPath($Src) }))) {
  if ($p -match '\s') { throw "the build can't run under a path with spaces ($p): pass -Work (and -Src) without spaces" }
}
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$build = Join-Path $Work "build"

try {
  # ---- source at exactly LLAMA_COMMIT ------------------------------------------------------------
  $git = Find-Exe "git" @()
  if ($Src) {
    $srcDir = (Resolve-Path -LiteralPath $Src).Path
    if (-not $git) { throw "need git to check -Src" }
    $head = [string](& $git -C $srcDir rev-parse HEAD)
    if ($LASTEXITCODE -ne 0) { throw "-Src $srcDir isn't a git checkout" }
    $head = $head.Trim().ToLowerInvariant()
    if ($head -ne $commit) { throw "-Src $srcDir is at $head, PIN wants $commit" }
    $dirty = & $git -C $srcDir status --porcelain
    if ($LASTEXITCODE -ne 0 -or $dirty) { throw "-Src $srcDir has local changes; build from a clean checkout" }
    $sparse = (& $git -C $srcDir config --bool core.sparseCheckout) -eq 'true'
    if ($sparse) { throw "-Src $srcDir is a sparse checkout" }
    "src: $srcDir (at $commit, clean)"
  } else {
    if (-not $git) { throw "need git to fetch llama.cpp (or pass -Src)" }
    $srcDir = Join-Path $Work "src"
    if (Test-Path -LiteralPath $srcDir) { Remove-Item -LiteralPath $srcDir -Recurse -Force }
    # core.autocrlf off: the pinned headers are hash-checked byte for byte.
    Invoke-Native "git init" { & $git -c core.autocrlf=false init -q $srcDir }
    Invoke-Native "git config" { & $git -C $srcDir config core.autocrlf false }
    Invoke-Native "git remote" { & $git -C $srcDir remote add origin "https://github.com/ggml-org/llama.cpp.git" }
    "src: fetching llama.cpp $tag ($commit)"
    Invoke-Native "git fetch" { & $git -C $srcDir fetch -q --depth 1 origin $commit }
    Invoke-Native "git checkout" { & $git -C $srcDir -c advice.detachedHead=false checkout -q --detach FETCH_HEAD }
    $head = ([string](& $git -C $srcDir rev-parse HEAD)).Trim().ToLowerInvariant()
    if ($head -ne $commit) { throw "fetched $head, PIN wants $commit" }
  }
  # ---- the pinned headers and licence, in the checkout and in Sources/CIrisLlama ------------------
  $pinned = @('include/llama.h', 'ggml/include/ggml.h', 'ggml/include/ggml-alloc.h', 'ggml/include/ggml-backend.h',
    'ggml/include/ggml-cpu.h', 'ggml/include/ggml-opt.h', 'ggml/include/gguf.h', 'LICENSE')
  $vendored = Join-Path $root "Sources/CIrisLlama/llama-include"
  foreach ($rel in $pinned) {
    $name = Split-Path -Leaf $rel
    $key = Get-HeaderKey $name
    if (-not $pin.ContainsKey($key)) { throw "PIN has no $key" }
    $want = $pin[$key].ToLowerInvariant()
    $inSrc = Get-Sha256 (Join-Path $srcDir $rel)
    if ($inSrc -ne $want) { throw "llama.cpp's $rel hashes $inSrc, PIN expects $want (core.autocrlf rewriting line ends?)" }
    $inRepo = Get-Sha256 (Join-Path $vendored $name)
    if ($inRepo -ne $want) { throw "Sources/CIrisLlama/llama-include/$name hashes $inRepo, PIN expects $want" }
  }
  "headers: $($pinned.Count) pinned files match PIN"

  # ---- 7-Zip, for llama.cpp's OpenMP fetch (skipped with -NoOpenMP or when -Work already has it) ----
  $ompCached = $NoOpenMP -or (Test-Path -LiteralPath (Join-Path $build "_deps\llvm-openmp-20.1.8-x64\bin\libomp.dll"))
  if (-not $ompCached) {
    $sevenZip = $null
    foreach ($n in '7z', '7zz', '7za') {
      $sevenZip = Find-Exe $n @((Join-Path $env:ProgramFiles "7-Zip"))
      if ($sevenZip) { break }
    }
    if (-not $sevenZip) { throw "need 7-Zip (7z, 7zz or 7za) for llama.cpp's OpenMP download" }
    Add-ToPath $sevenZip
  }

  # ---- configure and build ---------------------------------------------------------------------------
  $srcFwd = $srcDir -replace '\\', '/'
  $workFwd = $Work -replace '\\', '/'
  # __FILE__ (in ggml's asserts) names llama.cpp/... rather than this machine's folders.
  $prefixMap = "-ffile-prefix-map=$srcFwd=llama.cpp -ffile-prefix-map=$srcDir=llama.cpp -ffile-prefix-map=$workFwd=work -ffile-prefix-map=$Work=work"
  $cmakeFlags = @(
    '-G', 'Ninja Multi-Config',
    "-DCMAKE_TOOLCHAIN_FILE=$srcFwd/cmake/x64-windows-llvm.cmake",
    "-DCMAKE_CONFIGURATION_TYPES=$Config",
    '-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreadedDLL',
    '-DBUILD_SHARED_LIBS=ON',
    '-DGGML_BACKEND_DL=ON',
    '-DGGML_CPU_ALL_VARIANTS=ON',
    '-DGGML_NATIVE=OFF',
    ("-DGGML_OPENMP=" + $(if ($NoOpenMP) { "OFF" } else { "ON" })),
    ("-DGGML_OPENMP_FETCH=" + $(if ($NoOpenMP) { "OFF" } else { "ON" })),
    ("-DGGML_VULKAN=" + $(if ($CpuOnly) { "OFF" } else { "ON" })),
    '-DGGML_RPC=OFF',
    '-DGGML_BLAS=OFF',
    '-DLLAMA_BUILD_COMMON=OFF',
    '-DLLAMA_BUILD_TESTS=OFF',
    '-DLLAMA_BUILD_TOOLS=OFF',
    '-DLLAMA_BUILD_EXAMPLES=OFF',
    '-DLLAMA_BUILD_SERVER=OFF',
    '-DLLAMA_BUILD_APP=OFF',
    '-DLLAMA_BUILD_UI=OFF',
    '-DLLAMA_USE_PREBUILT_UI=OFF',
    '-DLLAMA_BUILD_MTMD=OFF',
    '-DLLAMA_OPENSSL=OFF',
    '-DLLAMA_BUILD_BORINGSSL=OFF',
    '-DLLAMA_SUBPROCESS=OFF',
    '-DLLAMA_CONNECT=OFF',
    '-DLLAMA_LLGUIDANCE=OFF',
    '-DLLAMA_TOOLS_INSTALL=OFF',
    '-DLLAMA_TESTS_INSTALL=OFF',
    "-DCMAKE_C_FLAGS=$prefixMap",
    "-DCMAKE_CXX_FLAGS=$prefixMap"
  )
  if ($Lto) {
    $cmakeFlags += '-DGGML_LTO=ON'
    $cmakeFlags += '-DCMAKE_INTERPROCEDURAL_OPTIMIZATION=ON'
  }
  if ($Config -eq 'RelWithDebInfo') {
    # The DLLs' debug directory names only the PDB's file name, not the build folder.
    $cmakeFlags += '-DCMAKE_SHARED_LINKER_FLAGS=-Xlinker /pdbaltpath:%_PDB%'
    $cmakeFlags += '-DCMAKE_MODULE_LINKER_FLAGS=-Xlinker /pdbaltpath:%_PDB%'
  }
  "cmake: configuring ($Config)"
  Invoke-Native "cmake configure" { & $cmake -S $srcDir -B $build @cmakeFlags }
  "cmake: building with $Jobs jobs"
  Invoke-Native "cmake build" { & $cmake --build $build --config $Config --parallel $Jobs }

  # ---- collect the allowlist into a staging folder --------------------------------------------------
  $built = Join-Path $build "bin\$Config"
  if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
  New-Item -ItemType Directory -Force -Path $stage | Out-Null
  # Marked first, so a run that dies half way leaves a folder the next run may clear.
  Set-Content -LiteralPath (Join-Path $stage $stageMarker) -Value "staging for $Out" -Encoding ascii
  $bin = Join-Path $stage "bin"
  $lib = Join-Path $stage "lib"
  New-Item -ItemType Directory -Force -Path $bin, $lib | Out-Null

  $missing = @()
  $expectedFiles = if ($NoOpenMP) { @($allow) } else { @($allow) + @('LICENSE-LLVM-OpenMP') }
  foreach ($name in $expectedFiles) {
    $from = Join-Path $built $name
    if (-not (Test-Path -LiteralPath $from -PathType Leaf)) { $missing += $name; continue }
    Copy-Item -LiteralPath $from -Destination (Join-Path $bin $name)
  }
  if ($missing.Count -gt 0) { throw "the build didn't make: $($missing -join ', ') (in $built)" }
  $extra = @(Get-ChildItem -LiteralPath $built -Filter *.dll -File | Where-Object { $allow -notcontains $_.Name } | ForEach-Object Name)
  if ($extra.Count -gt 0) { "not shipped (not in WIN_RUNTIME_ALLOWLIST): $($extra -join ', ')" }

  $license = Join-Path $vendored "LICENSE"   # hash-checked against PIN above
  Copy-Item -LiteralPath $license -Destination (Join-Path $bin "LICENSE")

  # Import libraries: Ninja Multi-Config puts each beside its target, in a <Config> folder.
  foreach ($base in 'llama', 'ggml', 'ggml-base') {
    $hits = @(Get-ChildItem -LiteralPath $build -Recurse -File -Filter "$base.lib" |
      Where-Object { $_.Directory.Name -eq $Config -and $_.FullName -notmatch '\\_deps\\' })
    if ($hits.Count -ne 1) { throw "expected one $base.lib in the build, found $($hits.Count): $(($hits | ForEach-Object FullName) -join ', ')" }
    Copy-Item -LiteralPath $hits[0].FullName -Destination (Join-Path $lib "$base.lib")
    "lib: $base.lib"
  }

  if ($Pdb) {
    $pdbDir = Join-Path $stage "pdb"
    New-Item -ItemType Directory -Force -Path $pdbDir | Out-Null
    foreach ($name in $allow) {
      if ($name -eq 'libomp.dll') { continue }   # prebuilt by LLVM, no PDB
      $p = Join-Path $built ([System.IO.Path]::ChangeExtension($name, ".pdb"))
      if (-not (Test-Path -LiteralPath $p)) { throw "no PDB for $name ($p)" }
      Copy-Item -LiteralPath $p -Destination $pdbDir
    }
  }

  # Nothing this build made may name this machine's folders.
  $needles = @($srcDir, $srcFwd, $Work, $workFwd) | Sort-Object -Unique
  foreach ($f in Get-ChildItem -LiteralPath $bin -Filter *.dll -File) {
    if ($f.Name -eq 'libomp.dll') { continue }
    $text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($f.FullName))
    foreach ($n in $needles) {
      if ($text.IndexOf($n, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$($f.Name) still names the build folder ($n)" }
    }
  }

  # ---- record, then swap into place ----------------------------------------------------------------
  $info = @(
    "llama.cpp $tag $commit",
    "built $Config on $([System.Environment]::OSVersion.VersionString) with $clangVersion, $cmakeVersion",
    "cmake $($cmakeFlags -join ' ')",
    "bin:"
  )
  foreach ($f in Get-ChildItem -LiteralPath $bin -File | Sort-Object Name) { $info += "  $($f.Name) $($f.Length) $(Get-Sha256 $f.FullName)" }
  $info += "lib:"
  foreach ($f in Get-ChildItem -LiteralPath $lib -File | Sort-Object Name) { $info += "  $($f.Name) $($f.Length) $(Get-Sha256 $f.FullName)" }
  $dllBytes = (Get-ChildItem -LiteralPath $bin -Filter *.dll -File | Measure-Object Length -Sum).Sum
  $info += "total $dllBytes"
  $info -join "`n" | Set-Content -LiteralPath (Join-Path $stage "BUILD-INFO") -Encoding utf8
  Remove-Item -LiteralPath (Join-Path $stage $stageMarker) -Force

  if (Test-Path -LiteralPath $Out) { Remove-Item -LiteralPath $Out -Recurse -Force }
  Move-Item -LiteralPath $stage -Destination $Out
  "llama.cpp $tag for Windows x64, built from source: $($allow.Count) DLLs, {0:N1} MB, in $Out" -f ($dllBytes / 1MB)
} finally {
  if ($ownWork -and -not $KeepWork) {
    Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
  } elseif ($ownWork) {
    "work kept: $Work"
  }
}
