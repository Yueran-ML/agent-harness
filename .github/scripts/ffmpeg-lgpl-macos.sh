#!/usr/bin/env bash
# The LGPL shared build of FFmpeg 9.0 for macOS on Apple silicon, which the engine of the package
# of macOS is built against and which the package brings (desktop/electron/engine-bundle.mjs).
# BtbN makes no build of macOS, and the ffmpeg of Homebrew is configured with --enable-gpl, so it
# is built here from the source of its release, on macOS, in CI (.github/workflows/desktop.yml)
# and on the Mac of whoever packages alike.
#
# The source is the tarball of the release on ffmpeg.org, checked against its SHA-256 below, as
# .github/scripts/ffmpeg.sh checks the builds of BtbN; its files are those of the tag n$version of
# https://git.ffmpeg.org/ffmpeg.git (mirrored at https://github.com/FFmpeg/FFmpeg). It is
# configured as the LGPL build of Windows is: shared, --enable-version3, and neither --enable-gpl
# nor --enable-nonfree. --disable-autodetect, so that nothing that Homebrew or anything else put on
# the machine is found: the libraries and frameworks of macOS itself are enabled by name
# (VideoToolbox, AudioToolbox, zlib, bzip2, iconv), and so are the four libraries of others that the
# LGPL build of Windows links too and that the engine encodes and decodes with: dav1d (AV1), SVT-AV1
# (AV1), Opus and LAME (MP3). Each of these is built here first, as a static library, from the
# tarball of its release, checked against its SHA-256 below, and linked into the libraries of
# FFmpeg, so that they load nothing but macOS still. Their license files are put into the prefix,
# in share/licenses/<name>/, where the packaging takes them from. Of the programs only ffmpeg is
# built, which makes the proxies of the engine. Everything is built for the oldest macOS that the
# desktop runs on, 12, unless MACOSX_DEPLOYMENT_TARGET names another, with room in the headers for
# the install names that the packaging gives the libraries (@loader_path/<name>). The text of the
# LGPL version 3 is put into the prefix as LICENSE.txt, where the packaging takes it from, as from
# a build of BtbN.
#
# Building the four libraries takes meson and ninja (dav1d), cmake (SVT-AV1) and make, on PATH.
#
# ffmpeg-lgpl-macos.sh --prefix DIR [--work-dir DIR] [--tarball FILE] [--sources DIR] [--jobs N]
#
#   --prefix    The directory to install into, which FFMPEG_DIR names for the build of the engine,
#               and --ffmpeg= or COLUMBINA_FFMPEG_LGPL (else FFMPEG_DIR) for the packaging.
#   --work-dir  Where the sources are unpacked (src/), built (build/, codecs/) and, without
#               --tarball or --sources, downloaded. A folder of the system's temporary files by
#               default.
#   --tarball   The tarball of the source of FFmpeg already on disk, used in place of downloading
#               one. It is checked against the same SHA-256.
#   --sources   A folder of tarballs already on disk, each by the name of its release below
#               (ffmpeg-9.0.3.tar.xz, dav1d-1.5.3.tar.xz, ...): those found there are used in place
#               of downloading them, checked against the same SHA-256s.
#   --jobs      The number of jobs that make builds with: the processors of the machine by default.
set -euo pipefail

version=9.0.3
sha256=ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da
url="${COLUMBINA_FFMPEG_SOURCE_URL:-https://ffmpeg.org/releases/ffmpeg-$version.tar.xz}"

# The libraries of others linked into it: the tarballs of their releases, and their license files.
dav1d_version=1.5.3
dav1d_sha256=732010aa5ef461fa93355ed2c6c5fedb48ddc4b74e697eaabe8907eaeb943011
dav1d_url="https://downloads.videolan.org/pub/videolan/dav1d/$dav1d_version/dav1d-$dav1d_version.tar.xz"
dav1d_licenses="COPYING"
svtav1_version=4.1.0
svtav1_sha256=6c4c0c44ff0ba3d136d6f57f3a707f9de8e9c866f50f809c1d22a43f0d8c9583
svtav1_url="https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v$svtav1_version/SVT-AV1-v$svtav1_version.tar.gz"
svtav1_licenses="LICENSE.md LICENSE-BSD2.md PATENTS.md"
opus_version=1.6.1
opus_sha256=6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1
opus_url="https://downloads.xiph.org/releases/opus/opus-$opus_version.tar.gz"
opus_licenses="COPYING"
lame_version=3.100
lame_sha256=ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
lame_url="https://downloads.sourceforge.net/project/lame/lame/$lame_version/lame-$lame_version.tar.gz"
lame_licenses="COPYING LICENSE"

prefix=
work=
tarball=
sources=
jobs=

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix=$2; shift 2 ;;
    --work-dir) work=$2; shift 2 ;;
    --tarball) tarball=$2; shift 2 ;;
    --sources) sources=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    *)
      echo "ffmpeg-lgpl-macos.sh: $1 is no option (--prefix, --work-dir, --tarball, --sources, --jobs)" >&2
      exit 2
      ;;
  esac
done
if [ -z "$prefix" ]; then
  echo "ffmpeg-lgpl-macos.sh: --prefix names the directory to install into" >&2
  exit 2
fi
if [ "$(uname -s)" != Darwin ]; then
  echo "ffmpeg-lgpl-macos.sh: this builds FFmpeg for macOS, on macOS" >&2
  exit 1
fi
for tool in meson ninja cmake make; do
  if ! command -v "$tool" > /dev/null; then
    echo "ffmpeg-lgpl-macos.sh: $tool is not on PATH, and the libraries linked into FFmpeg are built with it (brew install meson ninja cmake)" >&2
    exit 1
  fi
done

# A path made whole, for a folder that may not be there yet.
whole() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "$PWD" "$1" ;;
  esac
}

prefix="$(whole "$prefix")"
work="$(whole "${work:-${TMPDIR:-/tmp}/ffmpeg-lgpl-build}")"
jobs="${jobs:-$(getconf _NPROCESSORS_ONLN 2> /dev/null || echo 4)}"
target="${MACOSX_DEPLOYMENT_TARGET:-12.0}"
mkdir -p "$work"

[ -n "$sources" ] && sources="$(whole "$sources")"

# A tarball, checked against its SHA-256: the one named, else the one of that name in --sources,
# else downloaded into the work folder. A download that is cut short or does not match is tried
# again a little later. Says where it is.
fetch() {
  local name=$1 from=$2 expected=$3 given=${4:-} file
  if [ -z "$given" ] && [ -n "$sources" ] && [ -f "$sources/$name" ]; then given="$sources/$name"; fi
  if [ -n "$given" ]; then
    file="$(whole "$given")"
    if [ "$(shasum -a 256 "$file" | awk '{ print $1 }')" != "$expected" ]; then
      echo "ffmpeg-lgpl-macos.sh: $file is not $name, whose SHA-256 is $expected" >&2
      return 1
    fi
  else
    file="$work/$name"
    for attempt in 1 2 3; do
      if curl -fsSL --retry 5 --retry-all-errors -o "$file" "$from" \
        && [ "$(shasum -a 256 "$file" | awk '{ print $1 }')" = "$expected" ]; then
        break
      fi
      if [ "$attempt" = 3 ]; then
        echo "::error::$name could not be downloaded from $from, or its sha256 is not $expected" >&2
        return 1
      fi
      sleep 60
    done
  fi
  echo "SHA-256 of $file is $expected, as expected" >&2
  printf '%s\n' "$file"
}

tarball="$(fetch "ffmpeg-$version.tar.xz" "$url" "$sha256" "$tarball")"
dav1d_tarball="$(fetch "dav1d-$dav1d_version.tar.xz" "$dav1d_url" "$dav1d_sha256")"
svtav1_tarball="$(fetch "SVT-AV1-v$svtav1_version.tar.gz" "$svtav1_url" "$svtav1_sha256")"
opus_tarball="$(fetch "opus-$opus_version.tar.gz" "$opus_url" "$opus_sha256")"
lame_tarball="$(fetch "lame-$lame_version.tar.gz" "$lame_url" "$lame_sha256")"
rm -rf "$work/src" "$work/build" "$work/codecs"
mkdir -p "$work/src" "$work/build" "$work/codecs"
tar -xJf "$tarball" -C "$work/src"
for each in "$dav1d_tarball" "$svtav1_tarball" "$opus_tarball" "$lame_tarball"; do
  tar -xf "$each" -C "$work/src"
done
tree="$work/src/ffmpeg-$version"
said="$(cat "$tree/VERSION")"
if [ "$said" != "$version" ]; then
  echo "ffmpeg-lgpl-macos.sh: the VERSION of $tarball says $said, not $version" >&2
  exit 1
fi

# The four libraries of others, each built out of the tree of its source as a static library only,
# for the same oldest macOS, into codecs/ of the work folder, and their license files put into the
# prefix. FFmpeg finds them there alone: pkg-config looks in codecs/ and nowhere else.
codecs="$work/codecs"
export MACOSX_DEPLOYMENT_TARGET="$target"
export PKG_CONFIG_LIBDIR="$codecs/lib/pkgconfig"
unset PKG_CONFIG_PATH

meson setup "$work/build/dav1d" "$work/src/dav1d-$dav1d_version" \
  --prefix="$codecs" --libdir=lib --buildtype=release --default-library=static \
  -Denable_tools=false -Denable_examples=false -Denable_tests=false -Denable_docs=false
ninja -C "$work/build/dav1d" -j "$jobs" install

cmake -S "$work/src/SVT-AV1-v$svtav1_version" -B "$work/build/svtav1" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$codecs" -DCMAKE_INSTALL_LIBDIR=lib \
  -DCMAKE_OSX_DEPLOYMENT_TARGET="$target" -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
cmake --build "$work/build/svtav1" -j "$jobs"
cmake --install "$work/build/svtav1"

mkdir -p "$work/build/opus"
(cd "$work/build/opus" && "$work/src/opus-$opus_version/configure" --prefix="$codecs" \
  --disable-shared --enable-static --disable-doc --disable-extra-programs \
  CFLAGS="-O2 -mmacosx-version-min=$target")
make -C "$work/build/opus" -j"$jobs" install

mkdir -p "$work/build/lame"
(cd "$work/build/lame" && "$work/src/lame-$lame_version/configure" --prefix="$codecs" \
  --disable-shared --enable-static --disable-frontend --disable-decoder --disable-gtktest \
  CFLAGS="-O2 -mmacosx-version-min=$target")
make -C "$work/build/lame" -j"$jobs" install

rm -rf "$prefix/share/licenses"
for each in dav1d:"dav1d-$dav1d_version":"$dav1d_licenses" SVT-AV1:"SVT-AV1-v$svtav1_version":"$svtav1_licenses" \
  Opus:"opus-$opus_version":"$opus_licenses" LAME:"lame-$lame_version":"$lame_licenses"; do
  IFS=: read -r name unpacked files <<< "$each"
  mkdir -p "$prefix/share/licenses/$name"
  for file in $files; do cp "$work/src/$unpacked/$file" "$prefix/share/licenses/$name/$file"; done
done

# Built out of the tree of the source, which is left as it was unpacked. Once autodetection is off,
# configure looks for iconv only in the C library, which on macOS has none: it is in the libiconv
# of macOS, which is named for every library and program.
mkdir -p "$work/build/ffmpeg"
cd "$work/build/ffmpeg"
"$tree/configure" \
  --prefix="$prefix" \
  --enable-shared \
  --disable-static \
  --enable-version3 \
  --disable-autodetect \
  --enable-videotoolbox \
  --enable-audiotoolbox \
  --enable-zlib \
  --enable-bzlib \
  --enable-iconv \
  --enable-libdav1d \
  --enable-libsvtav1 \
  --enable-libopus \
  --enable-libmp3lame \
  --pkg-config-flags=--static \
  --disable-programs \
  --enable-ffmpeg \
  --disable-doc \
  --disable-debug \
  --extra-cflags="-mmacosx-version-min=$target -I$codecs/include" \
  --extra-ldflags="-mmacosx-version-min=$target -Wl,-headerpad_max_install_names -L$codecs/lib" \
  --extra-libs=-liconv
make -j"$jobs"
make install
cp "$tree/COPYING.LGPLv3" "$prefix/LICENSE.txt"

# What was built loads nothing but itself and macOS: the libraries of this prefix, and those of
# /usr/lib and /System/Library/Frameworks, which every macOS has in itself.
for file in "$prefix/bin/ffmpeg" "$prefix"/lib/lib*.dylib; do
  [ -L "$file" ] && continue
  otool -L "$file" | tail -n +2 | awk '{ print $1 }' | while read -r library; do
    case "$library" in
      "$prefix/lib/"* | /usr/lib/* | /System/Library/Frameworks/*) ;;
      *)
        echo "ffmpeg-lgpl-macos.sh: $file loads $library, which is neither of this build nor of macOS" >&2
        exit 1
        ;;
    esac
  done
done
"$prefix/bin/ffmpeg" -hide_banner -version | head -n 1
echo "FFmpeg $version, LGPL version 3 or later, for macOS $target and later, is in $prefix"
