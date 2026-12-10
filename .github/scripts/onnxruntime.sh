#!/usr/bin/env bash
# ONNX Runtime 1.32.0 for the processor, for the packaging of the desktop
# (.github/workflows/desktop.yml), set up for the steps that follow through GITHUB_ENV: CLAVILUX_ORT
# names a folder that holds its library (onnxruntime.dll for Windows on x64, libonnxruntime.dylib for
# macOS on Apple silicon), its LICENSE and its ThirdPartyNotices.txt laid flat, which the package
# brings beside the engine (desktop/electron/engine-bundle.mjs, desktop/scripts/engine-notices.mjs).
#
# They are taken from Microsoft's NuGet package Microsoft.ML.OnnxRuntime 1.32.0 (runtimes/win-x64/native/,
# runtimes/osx-arm64/native/ and its root), checked against its SHA-256 below, and each file taken from
# it against its own. Nothing of it is kept in the repository.
#
# On every system of the runners: Windows (Git Bash) and macOS.
set -euo pipefail

version=1.32.0
sha256=a9150bc2992cbbb6722070da9910e1ffa989a8bfc67bdd5bb8e745ca755641db
url="${CLAVILUX_ORT_URL:-https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/$version/microsoft.ml.onnxruntime.$version.nupkg}"
root="$RUNNER_TEMP/onnxruntime-$version"
file="$RUNNER_TEMP/microsoft.ml.onnxruntime.$version.nupkg"

# The files taken from the package, each with its SHA-256.
case "$RUNNER_OS" in
  Windows)
    library=runtimes/win-x64/native/onnxruntime.dll
    library_sha256=348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042
    ;;
  macOS)
    library=runtimes/osx-arm64/native/libonnxruntime.dylib
    library_sha256=21ff304871400e846a30c8a1165d15173add56598afb45f98227e2dfc716a497
    ;;
  *)
    echo "::error::ONNX Runtime is packaged for Windows and macOS only, not for $RUNNER_OS"
    exit 1
    ;;
esac
licence_sha256=c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674
notices_sha256=bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d

# A path as the system has it: on Windows D:\a\_temp\onnxruntime-1.32.0, not /d/a/_temp/onnxruntime-1.32.0.
native() {
  if [ "$RUNNER_OS" = Windows ]; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

# The SHA-256 of a file, in lowercase hexadecimal: sha256sum where there is one (Git Bash), else
# shasum of Perl (macOS).
# The file is read from standard input: given a path with a backslash, as D:\a\_temp is, sha256sum
# puts a backslash before the digest.
digest() {
  if command -v sha256sum > /dev/null; then
    sha256sum < "$1" | awk '{ print $1 }'
  else
    shasum -a 256 < "$1" | awk '{ print $1 }'
  fi
}

# A file of the package (a zip), written into the folder under its own name.
take() {
  if command -v unzip > /dev/null; then
    unzip -o -j -q "$file" "$1" -d "$root"
  else
    7z e -y -bd -o"$(native "$root")" "$(native "$file")" "$1" > /dev/null
  fi
}

for attempt in 1 2 3; do
  if curl -fsSL --retry 5 --retry-all-errors -o "$file" "$url" && [ "$(digest "$file")" = "$sha256" ]; then
    break
  fi
  if [ "$attempt" = 3 ]; then
    echo "::error::the NuGet package of ONNX Runtime $version could not be downloaded from $url, or its sha256 is not $sha256"
    exit 1
  fi
  sleep 30
done

rm -rf "$root"
mkdir -p "$root"
for entry in "$library:$library_sha256" "LICENSE:$licence_sha256" "ThirdPartyNotices.txt:$notices_sha256"; do
  name="${entry%%:*}"
  wanted="${entry##*:}"
  take "$name"
  taken="$root/$(basename "$name")"
  if [ ! -f "$taken" ] || [ "$(digest "$taken")" != "$wanted" ]; then
    echo "::error::$name of the NuGet package of ONNX Runtime $version is not there, or its sha256 is not $wanted"
    exit 1
  fi
done
rm -f "$file"

echo "CLAVILUX_ORT=$(native "$root")" >> "$GITHUB_ENV"
echo "ONNX Runtime $version: $(ls "$root" | tr '\n' ' ')"
