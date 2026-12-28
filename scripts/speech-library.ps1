# Fetches the speech library that the Windows build links, and checks that it is the
# exact file that was tested. Run it before cargo, in the same PowerShell window.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$name = "sherpa-onnx-v2.0.4-win-x64-static-MT-Release-lib.tar.bz2"
$sha256 = "e20324f24f74efd6977b7b17bd21f0304e019c49f57f03fc81b40302c29a2be3"
$folder = Join-Path (Split-Path $PSScriptRoot) "target\speech-library"
$file = Join-Path $folder $name

New-Item -ItemType Directory -Force $folder | Out-Null
if (-not (Test-Path $file) -or (Get-FileHash $file).Hash -ne $sha256) {
    Invoke-WebRequest "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/$name" -OutFile $file
}
if ((Get-FileHash $file).Hash -ne $sha256) {
    Remove-Item $file
    throw "The speech library is incomplete or was changed."
}
# Unpacked here, and not by the build, because a build cache forgets the unpacked files.
tar -xf $file -C $folder
if ($LASTEXITCODE -ne 0) { throw "The speech library couldn't be unpacked." }
$lib = (Get-ChildItem $folder -Recurse -Filter "sherpa-onnx-c-api.lib" | Select-Object -First 1).DirectoryName
if (-not $lib) { throw "The speech library is missing from its archive." }
$env:SHERPA_ONNX_LIB_DIR = $lib
if ($env:GITHUB_ENV) { "SHERPA_ONNX_LIB_DIR=$lib" | Add-Content $env:GITHUB_ENV }
