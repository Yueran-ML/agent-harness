#!/usr/bin/env bash
# Builds the static OpenColorIO that the crate columbina-ocio links, into the directory that
# OCIO_DIR names, on macOS and on Linux: the recipe of build-ocio.ps1 beside it, which is that of
# Windows, with the same source, the same checks and the same options of OCIO.
#
# The source tarball of the release, checked against its SHA-256; OCIO's own CMake, which fetches
# its dependencies (expat, yaml-cpp, Imath, pystring, minizip-ng and zlib) by their tags; Release,
# static, with code that is independent of its position, since Rust links it into the engine; no
# apps, tests, Python, docs, OpenFX or Java. The libraries of the dependencies are copied into the
# lib/ of the prefix beside OCIO's, so that the prefix alone is OCIO_DIR. Ninja builds where it is
# on PATH, and make where it is not.
#
# On macOS the libraries are built for the oldest macOS that the desktop runs on, 12, unless
# MACOSX_DEPLOYMENT_TARGET names another.
#
# build-ocio.sh --prefix DIR [--work-dir DIR] [--version 2.6.0] [--tarball FILE] [--jobs N]
#
#   --prefix    The directory to install into (CMAKE_INSTALL_PREFIX), which OCIO_DIR names afterwards.
#   --work-dir  Where the source is unpacked (src/), built (build/) and, without --tarball,
#               downloaded. A folder of the system's temporary files by default.
#   --version   The version of OpenColorIO. Only versions whose SHA-256 is written below are built.
#   --tarball   A tarball of the source already on disk, used in place of downloading one. It is
#               checked against the same SHA-256.
#   --jobs      The number of jobs that CMake builds with: the processors of the machine by default.
set -euo pipefail

prefix=
work=
version=2.6.0
tarball=
jobs=

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix=$2; shift 2 ;;
    --work-dir) work=$2; shift 2 ;;
    --version) version=$2; shift 2 ;;
    --tarball) tarball=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    *)
      echo "build-ocio.sh: $1 is no option (--prefix, --work-dir, --version, --tarball, --jobs)" >&2
      exit 2
      ;;
  esac
done
if [ -z "$prefix" ]; then
  echo "build-ocio.sh: --prefix names the directory to install into" >&2
  exit 2
fi

# The "Source code (tar.gz)" of each release on GitHub: a git archive of its tag. The same table
# as in build-ocio.ps1.
case "$version" in
  2.6.0) sha256=784ac37bde5b9c6e5dc15f23d1235bd1452d376cdc03627d6d6dd310f375a735 ;;
  *)
    echo "build-ocio.sh: no SHA-256 is known for OpenColorIO $version; add it to this script and to build-ocio.ps1" >&2
    exit 1
    ;;
esac

# A path made whole, for a folder that may not be there yet.
whole() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "$PWD" "$1" ;;
  esac
}

# The SHA-256 of a file, in lowercase hexadecimal: sha256sum where there is one (Linux), else
# shasum of Perl (macOS).
digest() {
  if command -v sha256sum > /dev/null; then
    sha256sum "$1" | awk '{ print $1 }'
  else
    shasum -a 256 "$1" | awk '{ print $1 }'
  fi
}

prefix="$(whole "$prefix")"
work="$(whole "${work:-${TMPDIR:-/tmp}/ocio-build}")"
if [ -z "$jobs" ]; then
  jobs="$(getconf _NPROCESSORS_ONLN 2> /dev/null || echo 4)"
fi
source_dir="$work/src"
build_dir="$work/build"
mkdir -p "$work"

# The source.
if [ -n "$tarball" ]; then
  tarball="$(whole "$tarball")"
else
  tarball="$work/OpenColorIO-$version.tar.gz"
  url="https://github.com/AcademySoftwareFoundation/OpenColorIO/archive/refs/tags/v$version.tar.gz"
  echo "Downloading $url"
  curl --fail --silent --show-error --location --retry 3 --output "$tarball" "$url"
fi
actual="$(digest "$tarball")"
if [ "$actual" != "$sha256" ]; then
  echo "build-ocio.sh: $tarball has the SHA-256 $actual, not $sha256 of OpenColorIO $version" >&2
  exit 1
fi
echo "SHA-256 of $tarball is $actual, as expected"
rm -rf "$source_dir"
mkdir -p "$source_dir"
tar -xzf "$tarball" -C "$source_dir"
tree="$source_dir/OpenColorIO-$version"

generator=()
if command -v ninja > /dev/null; then
  generator=(-G Ninja)
fi
system=()
if [ "$(uname -s)" = Darwin ]; then
  system=(-DCMAKE_OSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}")
fi
cmake --version

# OCIO and its dependencies.
cmake -S "$tree" -B "$build_dir" ${generator[@]+"${generator[@]}"} ${system[@]+"${system[@]}"} \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$prefix" \
  -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
  -DBUILD_SHARED_LIBS=OFF \
  -DOCIO_BUILD_APPS=OFF \
  -DOCIO_BUILD_TESTS=OFF \
  -DOCIO_BUILD_GPU_TESTS=OFF \
  -DOCIO_BUILD_PYTHON=OFF \
  -DOCIO_BUILD_DOCS=OFF \
  -DOCIO_BUILD_OPENFX=OFF \
  -DOCIO_BUILD_JAVA=OFF \
  -DOCIO_INSTALL_EXT_PACKAGES=ALL
cmake --build "$build_dir" --parallel "$jobs"
cmake --install "$build_dir"

# The dependencies beside OCIO, so that the prefix has every library to link.
lib="$prefix/lib"
cp -f "$build_dir"/ext/dist/lib/*.a "$lib"/
if [ ! -f "$prefix/include/OpenColorIO/OpenColorIO.h" ]; then
  echo "build-ocio.sh: $prefix has no include/OpenColorIO/OpenColorIO.h after the install" >&2
  exit 1
fi
for library in "$lib"/*.a; do
  echo "  $(basename "$library")  $(wc -c < "$library" | tr -d ' ') bytes"
done
echo "OpenColorIO $version is in $prefix (OCIO_DIR)"
