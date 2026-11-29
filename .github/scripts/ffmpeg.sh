#!/usr/bin/env bash
# FFmpeg 9.0 for the jobs of the engine in .github/workflows/ci.yml, set up for the steps that
# follow through GITHUB_ENV and GITHUB_PATH. ffmpeg-next 9.1 is for FFmpeg 9 (libavcodec 63),
# and the FFmpeg of Ubuntu is older, so it is not taken.
#
# Linux and Windows: two builds of BtbN, from the release of 2026-10-31, each checked against its
# SHA-256 below. The release "latest" is not used: it has only the newest branches, and 9.0 was
# taken out of it on 2026-11-27. In November 2026 the repository also moved from BtbN to a new
# organisation, FFmpeg-Builds, with no public notice that we could find. These files were uploaded
# before that organisation existed and have not changed since. The last release of each month is
# kept for two years.
#   - The LGPL shared build, which the engine is built with and linked against: FFMPEG_DIR, and
#     its libraries where the loader looks (LD_LIBRARY_PATH; on Windows PATH, for the DLLs).
#     Its ffmpeg makes the proxies of an engine built with it.
#   - The static GPL build, whose ffmpeg has libx264 and libx265 and makes the media of the
#     tests. It comes first on PATH, so that `ffmpeg` and `ffprobe` are its own; it has no
#     libraries that could be loaded in place of those of the LGPL build.
# macOS: ffmpeg of Homebrew (9.1; there is no ffmpeg@9), which pkg-config finds for the build and
# whose ffmpeg makes both the media of the tests and the proxies.
#
# With FFMPEG_SH_PATH=none (the packaging of the desktop, Linux and Windows), neither build is put on
# PATH or LD_LIBRARY_PATH: FFMPEG_DIR names the LGPL build, and COLUMBINA_TEST_FFMPEG the ffmpeg of
# the GPL build, for what makes the media of a test, and for nothing else.
set -euo pipefail

release=autobuild-2026-10-31-12-59
build=ffmpeg-n9.0.2-39-g7adfbe40dc
base="${COLUMBINA_BTBN_URL:-https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/$release}"
root="$RUNNER_TEMP/ffmpeg"

# The SHA-256 of the archive of a build, named <platform>-<flavor>.
sha256_of() {
  case "$1" in
    win64-lgpl-shared) echo e907b01fa4783913151237e37df2a10fa97d99a1598a021bf59d4ae62ffed4c0 ;;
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

# Unpack $build-<platform>-<flavor>-9.0 of the release into $root/<flavor>.
fetch() {
  local flavor=$1 name file sha256 attempt
  name="$build-$platform-$flavor-9.0"
  file="$name.$archive"
  sha256="$(sha256_of "$platform-$flavor")"
  # A download that is cut short or does not match is tried again a little later. The name is
  # given without its folder: sha256sum -c reads a backslash, as a path of Windows has, as an
  # escape.
  for attempt in 1 2 3; do
    if curl -fsSL --retry 5 --retry-all-errors -o "$root/$file" "$base/$file" \
      && (cd "$root" && echo "$sha256  $file" | sha256sum -c -); then
      break
    fi
    if [ "$attempt" = 3 ]; then
      echo "::error::$file could not be downloaded from $base, or its sha256 is not $sha256"
      exit 1
    fi
    sleep 60
  done
  case "$archive" in
    zip)
      if command -v unzip > /dev/null; then
        unzip -q "$root/$file" -d "$root"
      else
        7z x -y -bd "-o$root" "$root/$file" > /dev/null
      fi
      ;;
    tar.xz) tar -xJf "$root/$file" -C "$root" ;;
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
    fetch lgpl-shared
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
    # pkgconf is there already on the images of GitHub; asked for so that it is sure to be.
    HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK=1 \
      brew install --quiet ffmpeg pkgconf
    prefix="$(brew --prefix ffmpeg)"
    include="$prefix/include"
    making="$prefix/bin/ffmpeg"
    # Its pkgconfig and bin go first, so that it is found before any other FFmpeg that may be there.
    search="$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
    found="$(PKG_CONFIG_PATH="$search" pkg-config --modversion libavcodec)"
    if [ "${found%%.*}" != 63 ]; then
      echo "::error::pkg-config finds libavcodec $found, and ffmpeg-next 9.1 is for 63 (FFmpeg 9)"
      exit 1
    fi
    echo "PKG_CONFIG_PATH=$search" >> "$GITHUB_ENV"
    echo "$prefix/bin" >> "$GITHUB_PATH"
    # The engine never takes the ffmpeg of its proxies from PATH, and FFMPEG_DIR, where it looks
    # otherwise, is not set on macOS, since ffmpeg-sys-next is to use pkg-config there.
    echo "COLUMBINA_PROXY_FFMPEG=$prefix/bin/ffmpeg" >> "$GITHUB_ENV"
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
