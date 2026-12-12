# Builds the brain for Windows (iris-brain.exe): the rules (IrisCore), Windows' engine (IrisLlama
# over CIrisLlama, which runs llama.cpp inside the brain) and the brain itself
# (gpui/brain/Sources/IrisBrain), without MLX or anything else only the Mac has. Run from a
# throwaway checkout: the repository's Package.swift (the Mac app's, with MLX) is replaced by one
# with only these.
#   pwsh gpui/windows/build-brain.ps1 [-Configuration release] [-LlamaDir <dir>]
#     -LlamaDir  llama.cpp as fetch-llama.ps1 or build-llama.ps1 lays it out (lib\llama.lib,
#                lib\ggml.lib, lib\ggml-base.lib; bin\ the DLLs). Default $env:IRIS_LLAMA_DIR, else
#                Vendor\llama.cpp\<tag>-win-vulkan-<arch> (the tag from scripts/llama/PIN: b12110). When
#                it has no lib\llama.lib, fetch-llama.ps1 fills it first.
# Swift builds for the PC it runs on: on Windows on ARM this makes the native ARM64 brain, with
# no flag, and llama.cpp must be the ARM64 one (fetch-llama.ps1's default there).
# The brain links llama.dll, ggml.dll and ggml-base.dll delay-loaded (/DELAYLOAD): it starts and
# answers hello with none of them beside it, and loads them from its own folder when a model is
# first needed (bundle.ps1 puts them there).
param([string]$Configuration = "release", [string]$LlamaDir = "")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path

# The manifest the brain is built with. $libDir is written with forward slashes: a backslash in a
# Swift string starts an escape ("C:\Users" doesn't compile), and lld-link takes either slash.
function Get-BrainManifest([string]$libDir) {
  $lib = $libDir.Replace('\', '/').Replace('"', '\"')
  @(
    '// swift-tools-version: 6.2',
    'import PackageDescription',
    'let package = Package(',
    '    name: "IrisBrainWindows",',
    '    products: [.executable(name: "iris-brain", targets: ["IrisBrain"])],',
    '    targets: [',
    '        .target(name: "IrisCore"),',
    '        .target(',
    '            name: "CIrisLlama",',
    '            exclude: ["llama-include/LICENSE"],',
    '            cxxSettings: [',
    '                .headerSearchPath("llama-include"),',
    '                .define("IRIS_HAVE_LLAMA", to: "1"),',
    '                .define("IRIS_GGML_DL", to: "1"),',
    '                .define("IRIS_GGML_DELAYLOAD", to: "1"),',
    '                .define("_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH"),',
    '                .unsafeFlags(["-std=c++17", "-O3"]),',
    '            ],',
    '            linkerSettings: [',
    ('                .unsafeFlags(["-L' + $lib + '", "-Xlinker", "/DELAYLOAD:llama.dll", "-Xlinker", "/DELAYLOAD:ggml.dll", "-Xlinker", "/DELAYLOAD:ggml-base.dll"]),'),
    '                .linkedLibrary("llama"),',
    '                .linkedLibrary("ggml"),',
    '                .linkedLibrary("ggml-base"),',
    '                .linkedLibrary("delayimp"),',
    '            ]',
    '        ),',
    '        .target(name: "IrisLlama", dependencies: ["IrisCore", "CIrisLlama"]),',
    '        .executableTarget(name: "IrisBrain", dependencies: ["IrisCore", "IrisLlama", "CIrisLlama"], path: "gpui/brain/Sources/IrisBrain"),',
    '        .testTarget(name: "IrisLlamaTests", dependencies: ["IrisLlama", "IrisCore", "CIrisLlama"]),',
    '    ],',
    '    swiftLanguageModes: [.v5]',
    ')'
  ) -join "`n"
}

# Where llama.cpp is: -LlamaDir, IRIS_LLAMA_DIR, or the folder fetch-llama.ps1 fills by default.
# Made absolute against the folder this was called from, before moving to the checkout's root.
if (-not $LlamaDir) { $LlamaDir = $env:IRIS_LLAMA_DIR }
if (-not $LlamaDir) {
  $tag = (Get-Content -LiteralPath (Join-Path $root "scripts/llama/PIN") | Where-Object { $_ -match '^LLAMA_TAG=(.+)$' } |
    Select-Object -First 1) -replace '^LLAMA_TAG=', ''
  if (-not $tag) { throw "scripts/llama/PIN has no LLAMA_TAG" }
  $arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [System.Runtime.InteropServices.Architecture]::Arm64) { "arm64" } else { "x64" }
  $LlamaDir = Join-Path $root "Vendor\llama.cpp\$($tag.Trim())-win-vulkan-$arch"
}
$LlamaDir = [System.IO.Path]::GetFullPath($LlamaDir, (Get-Location).Path)
$libDir = Join-Path $LlamaDir "lib"
if (-not (Test-Path -LiteralPath (Join-Path $libDir "llama.lib") -PathType Leaf)) {
  "llama.cpp: none in $LlamaDir, fetching it"
  & pwsh -NoProfile -File (Join-Path $PSScriptRoot "fetch-llama.ps1") -Out $LlamaDir
  if ($LASTEXITCODE -ne 0) { throw "fetch-llama.ps1 failed ($LASTEXITCODE)" }
}
foreach ($name in 'llama.lib', 'ggml.lib', 'ggml-base.lib') {
  if (-not (Test-Path -LiteralPath (Join-Path $libDir $name) -PathType Leaf)) { throw "$libDir has no $name (fetch-llama.ps1 or build-llama.ps1 makes it)" }
}
"llama.cpp: $LlamaDir"

Set-Location $root
Get-BrainManifest $libDir | Set-Content -NoNewline -Encoding utf8NoBOM Package.swift
Remove-Item Package.resolved -ErrorAction SilentlyContinue
# The checkout's folder (on CI, the private repository's name) is written as C:\iris in the
# brain's file names and debug info, as build-app.sh writes /iris on the Mac.
swift build -c $Configuration --product iris-brain `
  -Xswiftc -file-prefix-map -Xswiftc "$root=C:\iris" -Xcc "-ffile-prefix-map=$root=C:\iris"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$bin = swift build -c $Configuration --show-bin-path
if (-not (Test-Path -LiteralPath "$bin\iris-brain.exe" -PathType Leaf)) { throw "the build made no $bin\iris-brain.exe" }
"brain: $bin\iris-brain.exe"
