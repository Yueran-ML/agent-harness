#!/usr/bin/env bash
# LibRaw 0.22.3 for the jobs that build the engine (.github/workflows/ci.yml, desktop.yml), set up
# for the steps that follow through GITHUB_ENV. The crate clavilux-libraw (engine/crates/libraw)
# compiles LibRaw from its source into the engine, statically, from the folder that LIBRAW_DIR
# names; the packaging of the desktop copies LibRaw's licence (LICENSE.CDDL, under which the engine
# uses it) and COPYRIGHT from the same folder (desktop/scripts/engine-notices.mjs).
#
# The source is the tarball of the release on libraw.org, the same files as the tag 0.22.3 of
# github.com/LibRaw/LibRaw, checked against its SHA-256 below; it is unpacked unchanged. Nothing of
# it is kept in the repository.
#
# On every system of the runners: Linux, Windows (Git Bash) and macOS.
set -euo pipefail

version=0.22.3
sha256=789f3c33466210a1a0907f747a97c715d21bbf4af712f257fcbbd90111b227e4
url="${CLAVILUX_LIBRAW_URL:-https://www.libraw.org/data/LibRaw-$version.tar.gz}"
root="$RUNNER_TEMP/libraw"
name="LibRaw-$version"
file="$name.tar.gz"

# A path as the system has it: on Windows D:\a\_temp\libraw, not /d/a/_temp/libraw.
native() {
  if [ "$RUNNER_OS" = Windows ]; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

# The SHA-256 of a file, in lowercase hexadecimal: sha256sum where there is one (Linux, Git Bash),
# else shasum of Perl (macOS).
# The file is read from standard input: given a path with a backslash, as D:\a\_temp is, sha256sum
# puts a backslash before the digest.
digest() {
  if command -v sha256sum > /dev/null; then
    sha256sum < "$1" | awk '{ print $1 }'
  else
    shasum -a 256 < "$1" | awk '{ print $1 }'
  fi
}

mkdir -p "$root"
# Names are given to tar relative to the folder: GNU tar reads a path of Windows that starts with
# a drive (D:\...) as a file on another host.
cd "$root"
# A server that is slow to answer, or a download cut short, is tried again a little later; what
# is downloaded is used only if its SHA-256 is the one above.
for attempt in 1 2 3; do
  if curl -fsSL --retry 5 --retry-all-errors -o "$file" "$url" && [ "$(digest "$file")" = "$sha256" ]; then
    break
  fi
  if [ "$attempt" = 3 ]; then
    echo "::error::$file could not be downloaded from $url, or its sha256 is not $sha256"
    exit 1
  fi
  sleep 30
done

rm -rf "$name"
tar -xzf "$file"
rm -f "$file"

for needed in libraw/libraw.h libraw/libraw_version.h src/libraw_c_api.cpp LICENSE.CDDL COPYRIGHT; do
  if [ ! -f "$name/$needed" ]; then
    echo "::error::$file unpacked has no $needed"
    exit 1
  fi
done
said="$(awk '$2 ~ /^LIBRAW_(MAJOR|MINOR|PATCH)_VERSION$/ { printf "%s%s", sep, $3; sep = "." }' "$name/libraw/libraw_version.h")"
if [ "$said" != "$version" ]; then
  echo "::error::libraw/libraw_version.h of $file says $said, not $version"
  exit 1
fi

echo "LIBRAW_DIR=$(native "$root/$name")" >> "$GITHUB_ENV"
echo "LibRaw $said, sha256 $sha256, in $(native "$root/$name")"
