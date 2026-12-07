#!/usr/bin/env bash
# FFmpeg 9.0 for the jobs of the engine in .github/workflows/ci.yml, set up for the steps that
# follow through GITHUB_ENV and GITHUB_PATH. ffmpeg-next 9.1 is for FFmpeg 9 (libavcodec 63),
# and the FFmpeg of Ubuntu is older, so it is not taken.
#
# Linux and Windows: two builds, each checked against its SHA-256 below.
#   - The LGPL shared build, which the engine is built with and linked against: FFMPEG_DIR, and
#     its libraries where the loader looks (LD_LIBRARY_PATH; on Windows PATH, for the DLLs).
#     Its ffmpeg makes the proxies of an engine built with it. On Windows it is Columbina's own
#     build, columbina-ffmpeg-<version>-<build> (.github/scripts/ffmpeg-lgpl-windows.sh, from the
#     pins of .github/scripts/ffmpeg-pins.sh), the one that the package brings: the zip that is an
#     asset of the release ffmpeg-build-<build> of this repository, which the author made and
#     uploaded. Its MANIFEST.sha256 is checked too. On Linux (no package is made) it is still that
#     of BtbN below.
#   - The static GPL build of BtbN, whose ffmpeg has libx264 and libx265 and makes the media of the
#     tests. It comes first on PATH, so that `ffmpeg` and `ffprobe` are its own; it has no
#     libraries that could be loaded in place of those of the LGPL build. It is never packaged.
# The builds of BtbN are of its release of 2026-10-31. The release "latest" is not used: it has
# only the newest branches, and 9.0 was taken out of it on 2026-11-27. In November 2026 the
# repository also moved from BtbN to a new organisation, FFmpeg-Builds, with no public notice that
# we could find. These files were uploaded before that organisation existed and have not changed
# since. The last release of each month is kept for two years.
# macOS: none here. BtbN makes no build of macOS, so the jobs of macOS build FFmpeg 9.0.3 from the
# source of its release, checked against its SHA-256: .github/scripts/build-ffmpeg.sh for the
# engine of ci.yml, and .github/scripts/ffmpeg-lgpl-macos.sh for the package of desktop.yml.
#
# With FFMPEG_SH_PATH=none (the packaging of the desktop, Linux and Windows), neither build is put on
# PATH or LD_LIBRARY_PATH: FFMPEG_DIR names the LGPL build, and COLUMBINA_TEST_FFMPEG the ffmpeg of
# the GPL build, for what makes the media of a test, and for nothing else.
set -euo pipefail

release=autobuild-2026-10-31-12-59
build=ffmpeg-n9.0.2-39-g7adfbe40dc
base="${COLUMBINA_BTBN_URL:-https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/$release}"
root="$RUNNER_TEMP/ffmpeg"
# shellcheck source=ffmpeg-pins.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/ffmpeg-pins.sh"
# Columbina's build of Windows, the asset of the release ffmpeg-build-<build> of this repository.
own="columbina-ffmpeg-$ffmpeg_version-$ffmpeg_build"
own_base="${COLUMBINA_FFMPEG_BUILD_URL:-https://github.com/${GITHUB_REPOSITORY:?}/releases/download/ffmpeg-build-$ffmpeg_build}"
own_sha256=66f6efe7851a862ee4208a291df16bd65588ba91420200ed2765fd5aa7503ff2

# The SHA-256 of the archive of a build, named <platform>-<flavor>.
sha256_of() {
  case "$1" in
    win64-gpl) echo 693f3e224bc184b40524a62ca47526cfebaf2504414021b92fe75f677ad868b9 ;;
    linux64-lgpl-shared) echo 5a58e2dffad4835ee3418939f2676d6898489f8e047299f5f62ee0da3f8dd5dc ;;
    linux64-gpl) echo 73e29a56974ae5a651133a04584c7483b21afe941e17dc91d79814a758b608d3 ;;
    *)
      echo "::error::the SHA-256 of $1 is not known" >&2
      return 1
      ;;
  esac
}

# A path as the system has it: on Windows D:\a\_temp\ffmpeg, not /d/a/_temp/ffmpeg.
native() {
  if [ "$RUNNER_OS" = Windows ]; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

# Unpack an archive into $root/<flavor>: by default $build-<platform>-<flavor>-9.0 of the release of
# BtbN, else the archive <file> from <base>, whose folder is <name>.
fetch() {
  local flavor=$1 name=${3:-} file=${4:-} from=${5:-$base} sha256 attempt
  name="${name:-$build-$platform-$flavor-9.0}"
  file="${file:-$name.$archive}"
  sha256="${2:-$(sha256_of "$platform-$flavor")}"
  # A download that is cut short or does not match is tried again a little later. The name is
  # given without its folder: sha256sum -c reads a backslash, as a path of Windows has, as an
  # escape.
  for attempt in 1 2 3; do
    if curl -fsSL --retry 5 --retry-all-errors -o "$root/$file" "$from/$file" \
      && (cd "$root" && echo "$sha256  $file" | sha256sum -c -); then
      break
    fi
    if [ "$attempt" = 3 ]; then
      echo "::error::$file could not be downloaded from $from, or its sha256 is not $sha256"
      exit 1
    fi
    sleep 60
  done
  case "$file" in
    *.zip)
      if command -v unzip > /dev/null; then
        unzip -q "$root/$file" -d "$root"
      else
        7z x -y -bd "-o$root" "$root/$file" > /dev/null
      fi
      ;;
    *.tar.xz) tar -xJf "$root/$file" -C "$root" ;;
  esac
  rm -rf "${root:?}/$flavor"
  mv "$root/$name" "$root/$flavor"
  rm -f "$root/$file"
}

mkdir -p "$root"
case "$RUNNER_OS" in
  Linux | Windows)
    if [ "$RUNNER_OS" = Windows ]; then
      platform=win64 archive=zip exe=.exe
    else
      platform=linux64 archive=tar.xz exe=
    fi
    if [ "$RUNNER_OS" = Windows ]; then
      fetch lgpl-shared "$own_sha256" "$own" "$own-win64-lgpl-shared.zip" "$own_base"
      # Every file of it as the build wrote it.
      (cd "$root/lgpl-shared" && sha256sum --quiet -c MANIFEST.sha256) || {
        echo "::error::the files of $own are not those that its MANIFEST.sha256 names"
        exit 1
      }
      head -n 1 "$root/lgpl-shared/BUILD.txt"
    else
      fetch lgpl-shared
    fi
    fetch gpl
    include="$root/lgpl-shared/include"
    making="$root/gpl/bin/ffmpeg$exe"
    echo "FFMPEG_DIR=$(native "$root/lgpl-shared")" >> "$GITHUB_ENV"
    if [ "${FFMPEG_SH_PATH:-}" = none ]; then
      echo "COLUMBINA_TEST_FFMPEG=$(native "$making")" >> "$GITHUB_ENV"
    elif [ "$RUNNER_OS" = Linux ]; then
      echo "LD_LIBRARY_PATH=$root/lgpl-shared/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" >> "$GITHUB_ENV"
    else
      native "$root/lgpl-shared/bin" >> "$GITHUB_PATH"
    fi
    # Each line of GITHUB_PATH goes before those written earlier.
    if [ "${FFMPEG_SH_PATH:-}" != none ]; then
      native "$root/gpl/bin" >> "$GITHUB_PATH"
    fi
    ;;
  macOS)
    echo "::error::FFmpeg is built from its source on macOS: by .github/scripts/build-ffmpeg.sh for the engine of CI, and by .github/scripts/ffmpeg-lgpl-macos.sh for the package"
    exit 1
    ;;
  *)
    echo "::error::no FFmpeg for $RUNNER_OS"
    exit 1
    ;;
esac

major="$(awk '$2 == "LIBAVCODEC_VERSION_MAJOR" { print $3 }' "$include/libavcodec/version_major.h")"
if [ "$major" != 63 ]; then
  echo "::error::libavcodec of $include is $major, and ffmpeg-next 9.1 is for 63 (FFmpeg 9)"
  exit 1
fi
version="$("$making" -hide_banner -version)"
echo "${version%%$'\n'*}, libavcodec $major"
encoders="$("$making" -hide_banner -encoders)"
for encoder in libx264 libx265 prores_ks aac; do
  if ! grep -q " $encoder " <<< "$encoders"; then
    echo "::error::$making has no $encoder, which the media of the tests are made with"
    exit 1
  fi
done
