# Put the icon that scripts/draw-icon.mjs drew into public/icons, in its sizes up to 256, into a
# Windows icon file. Each size is drawn at its own size, and goes in as the PNG that it is.
# This script only writes electron/icon.ico inside this checkout.
$icons = Join-Path $PSScriptRoot '../public/icons'
$iconPath = Join-Path $PSScriptRoot 'icon.ico'
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$images = foreach ($size in $sizes) {
    $file = Join-Path $icons "clavilux-$size.png"
    if (-not (Test-Path -LiteralPath $file)) { throw "There is no $file; npm run assets:prepare draws it." }
    , [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $file))
}
$file = [System.IO.File]::Create($iconPath)
$writer = [System.IO.BinaryWriter]::new($file)
try {
    $writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($index = 0; $index -lt $sizes.Count; $index++) {
        $dimension = if ($sizes[$index] -eq 256) { 0 } else { $sizes[$index] }
        $writer.Write([byte]$dimension); $writer.Write([byte]$dimension)
        $writer.Write([byte]0); $writer.Write([byte]0)
        $writer.Write([uint16]1); $writer.Write([uint16]32)
        $writer.Write([uint32]$images[$index].Length); $writer.Write([uint32]$offset)
        $offset += $images[$index].Length
    }
    foreach ($bytes in $images) { $writer.Write($bytes) }
} finally { $writer.Dispose(); $file.Dispose() }
Write-Output $iconPath
