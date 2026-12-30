#!/usr/bin/env bash
# Builds FFmpeg on macOS from the tarball of its release, checked against its SHA-256 below, into
# the directory that --prefix names. The job "Engine / macOS" of .github/workflows/ci.yml builds
# both licences and keeps them in its cache, and .github/scripts/engine-macos.sh does the same on a
# Mac. BtbN has no build for macOS, and the ffmpeg of Homebrew is a GPL build of another version.
#
#   --license lgpl  The LGPL shared build that the engine is built with and linked against:
#                   pkg-config finds it in <prefix>/lib/pkgconfig, and the engine and its tests
#                   load its libraries by their install names, which are <prefix>/lib. Its ffmpeg
#                   makes the proxies (CLAVILUX_PROXY_FFMPEG).
#   --license gpl   The same source with x264, x265, libaom, libvpx and libwebp, and libav linked
#                   statically into ffmpeg and ffprobe, which alone are installed: the ffmpeg
#                   that makes the media of the tests and decodes the frames that the decoders of
#                   libav are compared with (CLAVILUX_FFMPEG), so it has to be of the version of
#                   the libav linked. Nothing links it, and it has no libraries of libav that could
#                   be loaded in place of those of the LGPL build.
#
# Both take VideoToolbox and AudioToolbox, and dav1d, SVT-AV1, Opus, LAME and liblzma of Homebrew.
# Those libraries are linked dynamically, so a build serves only while they are the versions it
# was built with: --recipe says them, with everything else that a build depends on, and a build
# writes the same lines into recipe.txt in its prefix. The key of the cache in ci.yml is made of
# them, and engine-macos.sh builds again when recipe.txt says other lines. MACOSX_DEPLOYMENT_TARGET,
# where it is set, is the oldest macOS that clang builds for.
#
# build-ffmpeg.sh --license lgpl|gpl --prefix DIR [--work-dir DIR] [--version 9.0.3] [--tarball FILE] [--jobs N]
# build-ffmpeg.sh --license lgpl|gpl --recipe [--version 9.0.3]
#
#   --prefix    The directory to install into. One that a build of this script wrote is replaced
#               whole; any other that is not empty is refused.
#   --work-dir  Where the source is unpacked (src-<license>/), built (build-<license>/) and,
#               without --tarball, downloaded. A folder of the system's temporary files by default.
#   --version   The version of FFmpeg. Only the version that ffmpeg-pins.sh pins is built.
#   --tarball   A tarball of the source already on disk, used in place of downloading one. It is
#               checked against the same SHA-256.
#   --jobs      The number of jobs that make runs: the processors of the machine by default.
#   --recipe    Says what a build depends on, a line each, and builds nothing.
set -euo pipefail

prefix=
work=
version=9.0.3
tarball=
jobs=
license=
recipe_only=

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix=$2; shift 2 ;;
    --license) license=$2; shift 2 ;;
    --work-dir) work=$2; shift 2 ;;
    --version) version=$2; shift 2 ;;
    --tarball) tarball=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    --recipe) recipe_only=1; shift ;;
    *)
      echo "build-ffmpeg.sh: $1 is no option (--license, --prefix, --work-dir, --version, --tarball, --jobs, --recipe)" >&2
      exit 2
      ;;
  esac
done

if [ "$(uname -s)" != Darwin ]; then
  echo "build-ffmpeg.sh: for macOS; Linux and Windows take the builds that .github/scripts/ffmpeg.sh fetches" >&2
  exit 2
fi

# The formulae of Homebrew whose libraries each build links. liblzma (xz) is found by configure
# without being asked for; it is named so that it is there wherever the build runs.
case "$license" in
  lgpl) formulae=(dav1d lame opus svt-av1 xz) ;;
  gpl) formulae=(aom dav1d lame libvpx opus svt-av1 webp x264 x265 xz) ;;
  *)
    echo "build-ffmpeg.sh: --license is lgpl or gpl" >&2
    exit 2
    ;;
esac

# The ffmpeg-<version>.tar.xz of https://ffmpeg.org/releases/, of the version that
# .github/scripts/ffmpeg-pins.sh pins for the builds of the packages too.
# shellcheck source=ffmpeg-pins.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/ffmpeg-pins.sh"
if [ "$version" = "$ffmpeg_version" ]; then
  sha256=$ffmpeg_sha256
else
  echo "build-ffmpeg.sh: no SHA-256 is known for FFmpeg $version; ffmpeg-pins.sh pins $ffmpeg_version" >&2
  exit 1
fi

# A path made whole, for a folder that may not be there yet.
whole() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "$PWD" "$1" ;;
  esac
}

# The SHA-256 of a file, in lowercase hexadecimal.
digest() {
  shasum -a 256 "$1" | awk '{ print $1 }'
}

# What a build depends on, a line each: the source, this script, the compiler, the oldest macOS
# built for, and the versions of the formulae that it links.
recipe() {
  local listed formula
  listed="$(brew list --versions "${formulae[@]}" || true)"
  for formula in "${formulae[@]}"; do
    if ! grep -q "^$formula " <<< "$listed"; then
      echo "build-ffmpeg.sh: the $license build links $formula of Homebrew, which is not installed: brew install ${formulae[*]}" >&2
      return 1
    fi
  done
  echo "FFmpeg $version, $license, sha256 $sha256"
  echo "build-ffmpeg.sh $(digest "${BASH_SOURCE[0]}")"
  clang --version | sed -n 1p
  echo "MACOSX_DEPLOYMENT_TARGET ${MACOSX_DEPLOYMENT_TARGET:-}"
  printf '%s\n' "$listed"
}

if [ -n "$recipe_only" ]; then
  recipe
  exit 0
fi
if [ -z "$prefix" ]; then
  echo "build-ffmpeg.sh: --prefix names the directory to install into" >&2
  exit 2
fi
lines="$(recipe)"

prefix="$(whole "$prefix")"
work="$(whole "${work:-${TMPDIR:-/tmp}/ffmpeg-build}")"
if [ -z "$jobs" ]; then
  jobs="$(sysctl -n hw.ncpu)"
fi
homebrew="$(brew --prefix)"
source_dir="$work/src-$license"
build_dir="$work/build-$license"
mkdir -p "$work"

if [ -e "$prefix" ]; then
  if [ -f "$prefix/recipe.txt" ]; then
    rm -rf "$prefix"
  elif [ -n "$(ls -A "$prefix")" ]; then
    echo "build-ffmpeg.sh: $prefix is not empty and was not written by this script; name another --prefix" >&2
    exit 1
  fi
fi
# Written first, so that a build that stops halfway is replaced by the next one.
mkdir -p "$prefix"
echo "unfinished" > "$prefix/recipe.txt"

# The source.
if [ -n "$tarball" ]; then
  tarball="$(whole "$tarball")"
else
  tarball="$work/ffmpeg-$version.tar.xz"
  url="https://ffmpeg.org/releases/ffmpeg-$version.tar.xz"
  echo "Downloading $url"
  curl --fail --silent --show-error --location --retry 5 --retry-all-errors --output "$tarball" "$url"
fi
actual="$(digest "$tarball")"
if [ "$actual" != "$sha256" ]; then
  echo "build-ffmpeg.sh: $tarball has the SHA-256 $actual, not $sha256 of FFmpeg $version" >&2
  exit 1
fi
echo "SHA-256 of $tarball is $actual, as expected"
rm -rf "$source_dir" "$build_dir"
mkdir -p "$source_dir" "$build_dir"
tar -xJf "$tarball" -C "$source_dir"
tree="$source_dir/ffmpeg-$version"

options=(
  --prefix="$prefix"
  --disable-debug
  --disable-doc
  --disable-ffplay
  --disable-sdl2
  --disable-xlib
  --disable-libxcb
  --enable-videotoolbox
  --enable-audiotoolbox
  --enable-libopus
  --enable-libmp3lame
  --enable-libsvtav1
  --enable-libdav1d
  --extra-cflags="-I$homebrew/include"
  --extra-ldflags="-L$homebrew/lib"
)
case "$license" in
  lgpl) options+=(--enable-shared --disable-static --install-name-dir="$prefix/lib") ;;
  gpl) options+=(--disable-shared --enable-static --enable-gpl --enable-libx264 --enable-libx265 --enable-libaom --enable-libvpx --enable-libwebp) ;;
esac
(cd "$build_dir" && "$tree/configure" "${options[@]}")
make -C "$build_dir" -j "$jobs"
case "$license" in
  lgpl) make -C "$build_dir" install ;;
  gpl) make -C "$build_dir" install-progs ;;
esac

# What the build is, as the steps that take it need it.
fail() {
  echo "build-ffmpeg.sh: $*" >&2
  exit 1
}
ffmpeg="$prefix/bin/ffmpeg"
said="$("$ffmpeg" -hide_banner -version | sed -n 1p)"
case "$said" in
  "ffmpeg version $version "*) ;;
  *) fail "$ffmpeg says \"$said\", not FFmpeg $version" ;;
esac
terms="$("$ffmpeg" -hide_banner -L)"
encoders="$("$ffmpeg" -hide_banner -encoders)"
case "$license" in
  lgpl)
    grep -q "GNU Lesser General Public" <<< "$terms" || fail "$ffmpeg is not under the LGPL"
    # ffmpeg-next 9.1 is for libavcodec 63 (FFmpeg 9).
    found="$(PKG_CONFIG_PATH="$prefix/lib/pkgconfig" pkg-config --modversion libavcodec)"
    [ "${found%%.*}" = 63 ] || fail "pkg-config finds libavcodec $found in $prefix, and ffmpeg-next 9.1 is for 63"
    needed=(libsvtav1 libopus libmp3lame h264_videotoolbox hevc_videotoolbox)
    ;;
  gpl)
    grep -q "GNU General Public" <<< "$terms" || fail "$ffmpeg is not under the GPL"
    linked="$(otool -L "$ffmpeg")"
    if grep -q 'libav[a-z]*\.[0-9]*\.dylib' <<< "$linked"; then
      fail "$ffmpeg loads libraries of libav, and is to have them linked in"
    fi
    [ -x "$prefix/bin/ffprobe" ] || fail "there is no ffprobe beside $ffmpeg"
    needed=(libx264 libx265 libaom-av1 libvpx-vp9 libwebp prores_ks dnxhd ffv1 mpeg2video aac)
    ;;
esac
for encoder in "${needed[@]}"; do
  grep -q " $encoder " <<< "$encoders" || fail "$ffmpeg has no $encoder"
done

printf '%s\n' "$lines" > "$prefix/recipe.txt"
echo "$said, $license, is in $prefix"
