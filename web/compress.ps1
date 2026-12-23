# Windows' web/compress.sh (run by web\build.bat): compressed copies of the browser build (pkg\: brotli and gzip) for
# the web server to send. Brotli needs PowerShell 7 (.NET's BrotliStream); Windows PowerShell 5.1 makes the gzip copies
# only, which the server sends as well. Only what changed since its copy is redone.
$ErrorActionPreference = 'Stop'
$web = $PSScriptRoot
Set-Location $web
Add-Type -AssemblyName System.IO.Compression

$brotli = [type]::GetType('System.IO.Compression.BrotliStream, System.IO.Compression.Brotli', $false)
if (-not $brotli) { $brotli = 'System.IO.Compression.BrotliStream' -as [type] }
function Write-Copy($file, $copy, $make) {
    $src = Get-Item $file
    if ((Test-Path $copy) -and (Get-Item $copy).LastWriteTimeUtc -ge $src.LastWriteTimeUtc) { return }
    $in = [IO.File]::OpenRead($src.FullName)
    $out = [IO.File]::Create($copy)
    try { $z = & $make $out; try { $in.CopyTo($z) } finally { $z.Dispose() } } finally { $out.Dispose(); $in.Dispose() }
}
function Pack($file) {   # FILE: FILE.gz (and FILE.br) when missing or older
    Write-Copy $file "$file.gz" { param($o) [IO.Compression.GZipStream]::new($o, [IO.Compression.CompressionLevel]::Optimal) }
    if ($brotli) {
        Write-Copy $file "$file.br" { param($o) $brotli::new($o, [IO.Compression.CompressionLevel]::SmallestSize) }
    }
}
Get-ChildItem pkg -File -Include *.wasm, *.js -Recurse | ForEach-Object { Pack $_.FullName }
