#Requires -Version 7.0
# Fetches upstream's prebuilt llama.cpp for Windows x64 (Vulkan GPU + all 14 CPU ISA variants;
# clang, /MD, LLVM OpenMP) or, with -Arch arm64, for Windows on ARM (one NEON CPU backend) at the
# pin in scripts/llama/PIN, checks it, and lays out only what the brain loads:
#   <Out>\bin  the 19 DLLs of WIN_RUNTIME_ALLOWLIST (4 core + 14 CPU variants + ggml-vulkan.dll;
#              arm64: the 5 of WIN_RUNTIME_ALLOWLIST_ARM64),
#              LICENSE (llama.cpp's MIT licence: the zip has none, so it comes from
#              Sources/CIrisLlama/llama-include, hash-checked against PIN) and
#              LICENSE-LLVM-OpenMP (from the zip)
#   <Out>\lib  llama.lib ggml.lib ggml-base.lib: import libraries generated from the DLLs' exports
#              (dumpbin /exports + lib /def; or llvm-readobj + llvm-lib / llvm-dlltool)
#   <Out>\FETCH-INFO  tag, commit, zip and file hashes
# gpui/windows/build-llama.ps1 builds the same layout from source.
#
#   pwsh gpui/windows/fetch-llama.ps1 [-Arch x64|arm64] [-Out <dir>] [-Zip <a local copy of the zip>] [-Cache <dir>] [-LlvmBin <dir>]
#     -Arch   which Windows the brain is built for. Default: this PC's own (arm64 on Windows on ARM,
#             x64 everywhere else), so a build on either kind of PC needs no flag.
#     -Out    default $env:RUNNER_TEMP\llama on CI, else Vendor/llama.cpp/<tag>-win-vulkan-<arch>
#     -Zip    use this file instead of downloading (still hash-checked)
#     -Cache  where a downloaded zip is kept and reused (default $env:RUNNER_TEMP, else Vendor/llama.cpp)
#     -LlvmBin  folder with llvm-readobj / llvm-lib / llvm-dlltool, when not on PATH
param(
  [ValidateSet("", "x64", "arm64")][string]$Arch = "",
  [string]$Out = "",
  [string]$Zip = "",
  [string]$Cache = "",
  [string]$LlvmBin = ""
)
$ErrorActionPreference = "Stop"
Set-StrictMode -Version 3.0
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
if (-not $Arch) {
  $Arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [System.Runtime.InteropServices.Architecture]::Arm64) { "arm64" } else { "x64" }
}
# PIN's keys for this architecture, and what the tools call it.
$zipKey = if ($Arch -eq "arm64") { "WIN_VULKAN_ARM64_ZIP" } else { "WIN_VULKAN_X64_ZIP" }
$shaKey = if ($Arch -eq "arm64") { "WIN_VULKAN_ARM64_SHA256" } else { "WIN_VULKAN_X64_SHA256" }
$allowKey = if ($Arch -eq "arm64") { "WIN_RUNTIME_ALLOWLIST_ARM64" } else { "WIN_RUNTIME_ALLOWLIST" }

# ---- PIN (key=value, read as data) -------------------------------------------------------------
function Read-Pin([string]$path) {
  $pin = @{}
  foreach ($line in Get-Content -LiteralPath $path) {
    if ($line -match '^\s*(#|$)') { continue }
    if ($line -notmatch '^([A-Za-z0-9_]+)=(.*)$') { throw "PIN: unreadable line: $line" }
    $pin[$Matches[1]] = $Matches[2].Trim()
  }
  foreach ($k in 'LLAMA_TAG', 'LLAMA_COMMIT', $zipKey, $shaKey, $allowKey) {
    if (-not $pin.ContainsKey($k) -or -not $pin[$k]) { throw "PIN has no $k" }
  }
  $pin
}
function Get-Sha256([string]$path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() }
function Get-HeaderKey([string]$name) { 'HEADER_SHA256_' + ($name -replace '[^A-Za-z0-9]', '_') }

$pin = Read-Pin (Join-Path $root "scripts/llama/PIN")
$tag = $pin.LLAMA_TAG
$zipName = $pin[$zipKey]
$zipSha = $pin[$shaKey].ToLowerInvariant()
$allow = @($pin[$allowKey] -split '\s+' | Where-Object { $_ })
if ($Arch -eq "arm64") {
  if ($allow.Count -ne 5) { throw "PIN: $allowKey has $($allow.Count) DLLs, expected 5" }
  if ($allow -notcontains 'ggml-cpu.dll') { throw "PIN: $allowKey must include ggml-cpu.dll" }
  if (@($allow | Where-Object { $_ -like 'ggml-cpu-*.dll' }).Count -ne 0) { throw "PIN: $allowKey must not name x64 CPU variants" }
} else {
  if ($allow.Count -ne 19) { throw "PIN: WIN_RUNTIME_ALLOWLIST has $($allow.Count) DLLs, expected 19" }
  if (@($allow | Where-Object { $_ -like 'ggml-cpu-*.dll' }).Count -ne 14) { throw "PIN: WIN_RUNTIME_ALLOWLIST must name 14 ggml-cpu-*.dll variants" }
  if ($allow -notcontains 'ggml-vulkan.dll') { throw "PIN: WIN_RUNTIME_ALLOWLIST must include ggml-vulkan.dll" }
}

if (-not $Out) {
  $Out = if ($env:RUNNER_TEMP) { Join-Path $env:RUNNER_TEMP "llama" } else { Join-Path $root "Vendor/llama.cpp/$tag-win-vulkan-$Arch" }
}
if (-not $Cache) {
  $Cache = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { Join-Path $root "Vendor/llama.cpp" }
}
$Out = [System.IO.Path]::GetFullPath($Out)

# The output folder is replaced whole: only ever one this or build-llama.ps1 made, or an empty one.
function Assert-Replaceable([string]$dir, [string]$marker) {
  if (-not (Test-Path -LiteralPath $dir)) { return }
  if ($marker -and (Test-Path -LiteralPath (Join-Path $dir $marker))) { return }
  foreach ($m in 'BUILD-INFO', 'FETCH-INFO') { if (Test-Path -LiteralPath (Join-Path $dir $m)) { return } }
  if (-not (Get-ChildItem -LiteralPath $dir -Force | Select-Object -First 1)) { return }
  throw "$dir exists and wasn't made by fetch-llama.ps1 or build-llama.ps1 (no FETCH-INFO or BUILD-INFO); move it away first"
}
Assert-Replaceable $Out ""
$stage = "$Out.new"
$stageMarker = ".iris-llama-stage"
Assert-Replaceable $stage $stageMarker

# ---- the zip, hash-checked ---------------------------------------------------------------------
if ($Zip) {
  $zipPath = (Resolve-Path -LiteralPath $Zip).Path
  $got = Get-Sha256 $zipPath
  if ($got -ne $zipSha) { throw "llama.cpp zip hash $got, PIN expects $zipSha ($zipPath)" }
  "zip: $zipPath (given, hash ok)"
} else {
  New-Item -ItemType Directory -Force -Path $Cache | Out-Null
  $zipPath = Join-Path $Cache $zipName
  if ((Test-Path -LiteralPath $zipPath) -and ((Get-Sha256 $zipPath) -eq $zipSha)) {
    "zip: $zipPath (cached, hash ok)"
  } else {
    $url = "https://github.com/ggml-org/llama.cpp/releases/download/$tag/$zipName"
    $part = "$zipPath.part"
    Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
    "zip: downloading $url"
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $url -OutFile $part -MaximumRetryCount 3 -RetryIntervalSec 5
    $got = Get-Sha256 $part
    if ($got -ne $zipSha) {
      Remove-Item -LiteralPath $part -Force
      throw "llama.cpp zip hash $got, PIN expects $zipSha (download discarded)"
    }
    Move-Item -LiteralPath $part -Destination $zipPath -Force
    "zip: $zipPath (downloaded, hash ok)"
  }
}

# ---- llama.cpp's own licence: the pinned copy, hash-checked -------------------------------------
$license = Join-Path $root "Sources/CIrisLlama/llama-include/LICENSE"
$licenseKey = Get-HeaderKey "LICENSE"
if (-not $pin.ContainsKey($licenseKey)) { throw "PIN has no $licenseKey" }
if ((Get-Sha256 $license) -ne $pin[$licenseKey].ToLowerInvariant()) { throw "Sources/CIrisLlama/llama-include/LICENSE differs from PIN" }

# ---- extract the allowlist only, into a staging folder ------------------------------------------
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
# Marked first, so a run that dies half way leaves a folder the next run may clear.
Set-Content -LiteralPath (Join-Path $stage $stageMarker) -Value "staging for $Out" -Encoding ascii
$bin = Join-Path $stage "bin"
$lib = Join-Path $stage "lib"
New-Item -ItemType Directory -Force -Path $bin, $lib | Out-Null

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
try {
  # Entries by their path inside the zip (upstream's zip is flat; take root entries only).
  $entries = @{}
  foreach ($e in $archive.Entries) { $entries[$e.FullName.Replace('\', '/')] = $e }
  $missing = @()
  foreach ($name in @($allow) + @('LICENSE-LLVM-OpenMP')) {
    if (-not $entries.ContainsKey($name)) { $missing += $name; continue }
    # A fixed destination name per entry: nothing in the zip chooses where a file lands.
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entries[$name], (Join-Path $bin $name), $true)
  }
  if ($missing.Count -gt 0) { throw "the llama.cpp zip lacks: $($missing -join ', ')" }
} finally {
  $archive.Dispose()
}
Copy-Item -LiteralPath $license -Destination (Join-Path $bin "LICENSE")

# ---- import libraries for what the brain links: llama, ggml, ggml-base ---------------------------
function Find-Tool([string[]]$names) {
  $dirs = @()
  if ($LlvmBin) { $dirs += $LlvmBin }
  if ($env:OS -eq 'Windows_NT') {
    $dirs += "$env:ProgramFiles\LLVM\bin"
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
      # Any Visual Studio with C++ tools: lib.exe and dumpbin read and write every architecture,
      # so the tools that run on this PC will do (its own first; an ARM PC also runs the x64 ones).
      $vs = & $vswhere -latest -products * -property installationPath
      if ($vs) {
        $msvc = Get-ChildItem -LiteralPath "$vs\VC\Tools\MSVC" -Directory -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
        if ($msvc) {
          $onArm = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [System.Runtime.InteropServices.Architecture]::Arm64
          $hostDirs = if ($onArm) { 'bin\Hostarm64\arm64', 'bin\Hostx64\x64', 'bin\Hostx64\arm64' } else { 'bin\Hostx64\x64', 'bin\Hostx64\arm64' }
          foreach ($hostDir in $hostDirs) {
            $cand = Join-Path $msvc.FullName $hostDir
            if (Test-Path -LiteralPath $cand -PathType Container) { $dirs += $cand }
          }
        }
      }
    }
  }
  foreach ($n in $names) {
    foreach ($d in $dirs) {
      foreach ($cand in @((Join-Path $d $n), (Join-Path $d "$n.exe"))) {
        if (Test-Path -LiteralPath $cand -PathType Leaf) { return $cand }
      }
    }
    $c = Get-Command $n -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($c) { return $c.Source }
  }
  return $null
}

$dumpbin = Find-Tool @('dumpbin')
$readobj = Find-Tool @('llvm-readobj')
$libexe = Find-Tool @('lib')
$llvmlib = Find-Tool @('llvm-lib')
$dlltool = Find-Tool @('llvm-dlltool')

function Get-Exports([string]$dll) {
  $names = @()
  if ($dumpbin) {
    $text = & $dumpbin /nologo /exports $dll
    if ($LASTEXITCODE -ne 0) { throw "dumpbin /exports $dll failed" }
    $inTable = $false
    foreach ($line in $text) {
      if ($line -match '^\s+ordinal\s+hint\s+RVA\s+name') { $inTable = $true; continue }
      if (-not $inTable) { continue }
      if ($line -match '^\s*Summary') { break }
      # "    12    B 0001A2C0 llama_decode" (or "... name (forwarded to X)")
      if ($line -match '^\s+\d+\s+[0-9A-Fa-f]+\s+(?:[0-9A-Fa-f]{8}\s+)?([A-Za-z_?@$][^\s]*)') { $names += $Matches[1] }
    }
  } elseif ($readobj) {
    $text = & $readobj --coff-exports $dll
    if ($LASTEXITCODE -ne 0) { throw "llvm-readobj --coff-exports $dll failed" }
    foreach ($line in $text) { if ($line -match '^\s*Name:\s*(\S+)\s*$') { $names += $Matches[1] } }
  } else {
    throw "need dumpbin (Visual Studio's developer shell) or llvm-readobj (LLVM) to read the DLLs' exports"
  }
  $names = @($names | Sort-Object -Unique)
  if ($names.Count -eq 0) { throw "no exports read from $dll" }
  $names
}

foreach ($dllName in 'llama.dll', 'ggml.dll', 'ggml-base.dll') {
  $base = [System.IO.Path]::GetFileNameWithoutExtension($dllName)
  $exports = Get-Exports (Join-Path $bin $dllName)
  $def = Join-Path $lib "$base.def"
  $libOut = Join-Path $lib "$base.lib"
  # The LIBRARY name is what the import descriptor (and /DELAYLOAD) refers to.
  (@("LIBRARY `"$dllName`"", "EXPORTS") + ($exports | ForEach-Object { "    $_" })) -join "`r`n" |
    Set-Content -LiteralPath $def -Encoding ascii
  if ($libexe) {
    & $libexe /nologo /def:$def /machine:$Arch /out:$libOut | Out-Null
  } elseif ($llvmlib) {
    & $llvmlib /def:$def /machine:$Arch /out:$libOut | Out-Null
  } elseif ($dlltool) {
    & $dlltool -m $(if ($Arch -eq "arm64") { "arm64" } else { "i386:x86-64" }) -d $def -l $libOut -D $dllName
  } else {
    throw "need lib.exe (Visual Studio's developer shell), llvm-lib or llvm-dlltool to make import libraries"
  }
  if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $libOut) -or (Get-Item -LiteralPath $libOut).Length -eq 0) {
    throw "couldn't make $base.lib"
  }
  # lib.exe leaves an .exp beside the .lib; neither it nor the .def is needed to link.
  Remove-Item -LiteralPath (Join-Path $lib "$base.exp") -ErrorAction SilentlyContinue
  "lib: $base.lib ($($exports.Count) exports)"
}

# ---- record, then swap into place ----------------------------------------------------------------
$info = @("llama.cpp $tag $($pin.LLAMA_COMMIT)", "zip $zipName $zipSha", "bin:")
foreach ($f in Get-ChildItem -LiteralPath $bin -File | Sort-Object Name) {
  $info += "  $($f.Name) $($f.Length) $(Get-Sha256 $f.FullName)"
}
$info -join "`n" | Set-Content -LiteralPath (Join-Path $stage "FETCH-INFO") -Encoding utf8
Remove-Item -LiteralPath (Join-Path $stage $stageMarker) -Force

if (Test-Path -LiteralPath $Out) { Remove-Item -LiteralPath $Out -Recurse -Force }
Move-Item -LiteralPath $stage -Destination $Out

$dllBytes = (Get-ChildItem -LiteralPath (Join-Path $Out "bin") -Filter *.dll | Measure-Object Length -Sum).Sum
"llama.cpp $tag for Windows ${Arch}: $($allow.Count) DLLs, {0:N1} MB, in $Out" -f ($dllBytes / 1MB)
