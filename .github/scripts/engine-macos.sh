#!/usr/bin/env bash
# The job "Engine / macOS" of .github/workflows/ci.yml, on a Mac: the same dependencies, built by
# the same scripts and kept in DEPS as the cache of CI keeps them, the same variables, and the same
# steps in the same order, each taken only if the one before it passed.
#
#   - FFmpeg twice (build-ffmpeg.sh), into DEPS/libav-<version>/lgpl and DEPS/libav-<version>/gpl,
#     built again when what a build depends on is no longer what its recipe.txt says;
#   - OpenColorIO (engine/crates/ocio/ci/build-ocio.sh) into DEPS/ocio-<version>, and the source of
#     LibRaw (libraw.sh) into DEPS/libraw, each where it is not there yet: remove its folder to
#     have it built or fetched again;
#   - the variables that the job sets, and CI=true, as the runner has it: there the tests that
#     measure the time of playback measure and do not judge. Those of Columbina that the job does
#     not set, FFMPEG_DIR, and MACOSX_DEPLOYMENT_TARGET, which the job sets for its build for
#     release alone, are taken out of the environment;
#   - the media of the tests (target/test-media) made again where another ffmpeg made them, as the
#     runner makes them on every run.
#
# The tests of the views make their contexts of Core Animation on the connection of the process to
# the window server, which the runner has, someone being logged in at its screen; the job has them
# fail without one. Run this in such a session too.
#
# The formulae of Homebrew that the builds of FFmpeg link are not installed here; what is missing
# is said, with the command that installs it. DEPS is the folder .deps of the checkout unless it is
# set; no folder on its path is to be named ffmpeg (see ci.yml). CARGO_TARGET_DIR is taken as cargo
# takes it. The versions are those of the job in ci.yml.
#
# DEPS=... CARGO_TARGET_DIR=... engine-macos.sh
set -euo pipefail

ffmpeg_version=9.0.3
ocio_version=2.6.0
formulae=(pkgconf xz dav1d svt-av1 opus lame x264 x265 aom libvpx)

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
scripts="$root/.github/scripts"
deps="${DEPS:-$root/.deps}"
case "$deps" in
  /*) ;;
  *) deps="$PWD/$deps" ;;
esac

if [ "$(uname -s)" != Darwin ]; then
  echo "engine-macos.sh: the job of macOS runs on macOS" >&2
  exit 2
fi
homebrew="$(brew --prefix)"
installed="$(brew list --formula -1)"
missing=()
for formula in "${formulae[@]}"; do
  grep -qx "$formula" <<< "$installed" || missing+=("$formula")
done
if [ ${#missing[@]} -gt 0 ]; then
  echo "engine-macos.sh: Homebrew has no ${missing[*]}: brew install ${formulae[*]}" >&2
  exit 1
fi
# Homebrew links rustup onto PATH, but not the cargo and rustc that it brings.
if ! command -v cargo > /dev/null && [ -x "$homebrew/opt/rustup/bin/cargo" ]; then
  PATH="$homebrew/opt/rustup/bin:$PATH"
fi
mkdir -p "$deps"
# The job sets it for its build for release alone, at the end: the builds of FFmpeg, whose recipes
# say it, and the tests are made without it.
unset MACOSX_DEPLOYMENT_TARGET

# The first of the files named that is there; nothing if none is.
first_file() {
  local file
  for file in "$@"; do
    if [ -f "$file" ]; then
      printf '%s\n' "$file"
      return
    fi
  done
}

# FFmpeg.
libav="$deps/libav-$ffmpeg_version"
for license in lgpl gpl; do
  want="$(bash "$scripts/build-ffmpeg.sh" --license "$license" --version "$ffmpeg_version" --recipe)"
  have="$(cat "$libav/$license/recipe.txt" 2> /dev/null || true)"
  if [ "$want" = "$have" ]; then
    echo "FFmpeg $ffmpeg_version ($license) is in $libav/$license, built before of the same recipe"
    continue
  fi
  tarball="$(first_file "$deps/src/ffmpeg-$ffmpeg_version.tar.xz" \
    "$deps/ffmpeg-build/ffmpeg-$ffmpeg_version.tar.xz")"
  bash "$scripts/build-ffmpeg.sh" --license "$license" --version "$ffmpeg_version" \
    --prefix "$libav/$license" --work-dir "$deps/ffmpeg-build" ${tarball:+--tarball "$tarball"}
done

# OpenColorIO.
ocio="$deps/ocio-$ocio_version"
if [ -f "$ocio/include/OpenColorIO/OpenColorIO.h" ] && [ -f "$ocio/lib/libOpenColorIO.a" ]; then
  echo "OpenColorIO $ocio_version is in $ocio, built before"
else
  tarball="$(first_file "$deps/ocio-build/OpenColorIO-$ocio_version.tar.gz")"
  bash "$root/engine/crates/ocio/ci/build-ocio.sh" --version "$ocio_version" --prefix "$ocio" \
    --work-dir "$deps/ocio-build" ${tarball:+--tarball "$tarball"}
fi

# LibRaw, as libraw.sh puts it under RUNNER_TEMP on the runner.
libraw_version="$(awk -F= '$1 == "version" { print $2; exit }' "$scripts/libraw.sh")"
libraw="$deps/libraw/LibRaw-$libraw_version"
if [ -f "$libraw/libraw/libraw.h" ]; then
  echo "LibRaw $libraw_version is in $libraw, fetched before"
else
  RUNNER_OS=macOS RUNNER_TEMP="$deps" GITHUB_ENV=/dev/null bash "$scripts/libraw.sh"
fi

# The variables of the job, and CI, which the runner sets; none other of Columbina.
while IFS= read -r name; do
  unset "$name"
done < <(env | sed -n 's/^\(COLUMBINA_[A-Z0-9_]*\)=.*/\1/p')
unset FFMPEG_DIR
export CARGO_TERM_COLOR=always
# As Swatinem/rust-cache sets it on the runner.
export CARGO_INCREMENTAL=0
export RUST_BACKTRACE=1
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
export LCMS2_STATIC=1
export PKG_CONFIG_PATH="$libav/lgpl/lib/pkgconfig"
export COLUMBINA_PROXY_FFMPEG="$libav/lgpl/bin/ffmpeg"
export COLUMBINA_FFMPEG="$libav/gpl/bin/ffmpeg"
export PATH="$libav/gpl/bin:$PATH"
export OCIO_DIR="$ocio"
export LIBRAW_DIR="$libraw"
export CI=true
"$COLUMBINA_PROXY_FFMPEG" -hide_banner -version | sed -n 1p
"$COLUMBINA_FFMPEG" -hide_banner -version | sed -n 1p

# The media of the tests, made again where another ffmpeg made them.
cd "$root/engine"
target="${CARGO_TARGET_DIR:-target}"
case "$target" in
  /*) ;;
  *) target="$root/engine/$target" ;;
esac
media="$target/test-media"
maker="$(sed -n 1p "$libav/gpl/recipe.txt"), recipe $(shasum -a 256 "$libav/gpl/recipe.txt" | awk '{ print $1 }')"
if [ -d "$media" ] && [ "$(cat "$media/made-by.txt" 2> /dev/null || true)" != "$maker" ]; then
  echo "The media of the tests in $media were made by another ffmpeg, and are made again"
  rm -rf "$media"
fi
mkdir -p "$media"
echo "$maker" > "$media/made-by.txt"

# The steps of the job, from Rust on. The status of each is kept by hand, since set -e does not
# hold in a function that is called on the left of ||.
step() {
  local began=$SECONDS status=0
  echo
  echo "==> $*"
  "$@" || status=$?
  local took="$(((SECONDS - began) / 60)) min $(((SECONDS - began) % 60)) s"
  if [ "$status" -ne 0 ]; then
    echo "==> failed ($status) after $took: $*"
    return "$status"
  fi
  echo "==> passed in $took: $*"
}
step rustup toolchain install || step rustup show
rustc --version
cargo clippy --version
step cargo fmt --all --check
step cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
step env COLUMBINA_REQUIRE_FFMPEG=1 COLUMBINA_REQUIRE_WINDOW_SERVER=1 \
  cargo test --workspace --locked --no-fail-fast -- --test-threads=1
step env RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
step env MACOSX_DEPLOYMENT_TARGET=12.0 \
  cargo build --release --locked --package columbina-server --bin columbina-engine
