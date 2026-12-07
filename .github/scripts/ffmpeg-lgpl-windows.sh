#!/usr/bin/env bash
# Columbina's LGPL shared build of FFmpeg for Windows on x64, which the engine is built and tested
# with in CI (.github/scripts/ffmpeg.sh) and which the package of Windows brings
# (desktop/electron/engine-bundle.mjs). It is built once, by the author, and kept as the assets of a
# release of the repository, ffmpeg-build-<build>: the zip of the build, and the archive of all of
# its source. Everything else takes that zip, by its SHA-256.
#
# It runs in the UCRT64 environment of MSYS2 (C:\msys64, as on the runners of GitHub), with
#   pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,clang,nasm,pkgconf,meson,ninja,cmake} make diffutils zip
# and builds, from the tarballs that .github/scripts/ffmpeg-pins.sh names, each checked against its
# SHA-256 there before it is unpacked:
#   - dav1d, SVT-AV1, Opus, LAME 3.100, zlib and the dispatcher of libvpl, as static libraries only,
#     which are linked into the DLLs of FFmpeg; and the headers of nv-codec-headers and AMF (NVENC,
#     NVDEC and CUDA; AMF), which load the drivers of the graphics card when they are there;
#   - FFmpeg itself, configured from --disable-everything with the components of ffmpeg-pins.sh,
#     shared, with ffmpeg and ffprobe. Neither --enable-gpl, --enable-nonfree nor --enable-version3,
#     so that it is under the LGPL version 2.1 or later. scale_cuda is compiled with clang
#     (--enable-cuda-llvm, never nvcc); where clang cannot, the build goes on without scale_cuda
#     (the proxies then scale on the processor) and BUILD.txt says so.
# libgcc, libstdc++ and winpthreads (for libvpl) are linked statically, and FFmpeg's threads are
# those of Windows, so that the DLLs and programs load nothing but one another and libraries of
# Windows itself: that is checked with objdump at the end, with the components of the build and
# its license.
#
# The build is written to <out>/columbina-ffmpeg-<version>-<build>/:
#   bin/          ffmpeg.exe, ffprobe.exe and the DLLs
#   lib/          the import libraries of the DLLs: <name>.lib for MSVC (ffmpeg-sys-next), with
#                 <name>-<major>.def and lib<name>.dll.a, and pkgconfig/
#   include/      the headers of FFmpeg
#   LICENSE.txt   the LGPL version 2.1, as the packaging takes it from every build of FFmpeg
#   share/licenses/<name>/  the license files of FFmpeg and of each library in it, unchanged
#   NOTICES.txt   what is in the build, under which license, and where its source is
#   BUILD.txt     how it was built: the configure line, the pins, the tools and their versions
#   changes.diff  what was changed in the sources before they were built: nothing, so it is empty
#   MANIFEST.sha256  the SHA-256 of every other file, which the packaging checks
# and to <out>/columbina-ffmpeg-<version>-<build>-release/ the two assets of the release:
#   columbina-ffmpeg-<version>-<build>-win64-lgpl-shared.zip   that folder
#   columbina-ffmpeg-<version>-<build>-source.tar.xz           every tarball, unchanged, with this
#                                                              script, ffmpeg-pins.sh, BUILD.txt,
#                                                              NOTICES.txt and changes.diff
# with SHA256SUMS of the two.
#
# ffmpeg-lgpl-windows.sh --out DIR [--work-dir DIR] [--sources DIR] [--jobs N]
#
#   --out       Where the build and its assets are written. A build that this script wrote there
#               is replaced; any other folder of that name is refused.
#   --work-dir  Where the sources are unpacked and built. configure of FFmpeg breaks on a path with
#               a blank, so it is refused. A folder of the system's temporary files by default.
#   --sources   A folder of the tarballs already on disk (or of folders of one each): those found
#               there by their names are used in place of downloading them, checked alike.
#   --jobs      The number of jobs to build with: the processors of the machine by default.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=ffmpeg-pins.sh
. "$here/ffmpeg-pins.sh"

out=
work=
sources=
jobs=
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out=$2; shift 2 ;;
    --work-dir) work=$2; shift 2 ;;
    --sources) sources=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    *)
      echo "ffmpeg-lgpl-windows.sh: $1 is no option (--out, --work-dir, --sources, --jobs)" >&2
      exit 2
      ;;
  esac
done

fail() {
  echo "ffmpeg-lgpl-windows.sh: $*" >&2
  exit 1
}

[ -n "$out" ] || { echo "ffmpeg-lgpl-windows.sh: --out names the folder to write the build into" >&2; exit 2; }
[ "${MSYSTEM:-}" = UCRT64 ] || fail "this runs in the UCRT64 environment of MSYS2 (MSYSTEM=UCRT64 bash -l), not in ${MSYSTEM:-another shell}"
for tool in gcc clang nasm pkgconf meson ninja cmake make diff zip xz tar sha256sum dlltool objdump cygpath; do
  command -v "$tool" > /dev/null || fail "$tool is not on PATH: pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,clang,nasm,pkgconf,meson,ninja,cmake} make diffutils zip"
done

# A path made whole, for a folder that may not be there yet.
whole() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    [A-Za-z]:*) cygpath -u "$1" ;;
    *) printf '%s/%s\n' "$PWD" "$1" ;;
  esac
}
# A path as the programs of Windows take it: F:/cb-ffmpeg/work, not /f/cb-ffmpeg/work.
mixed() { cygpath -m "$1"; }

out="$(whole "$out")"
work="$(whole "${work:-${TMPDIR:-/tmp}/columbina-ffmpeg-build}")"
case "$work" in
  *' '*) fail "the work folder $work has a blank in its path, which configure of FFmpeg does not take: name another with --work-dir" ;;
esac
[ -n "$sources" ] && sources="$(whole "$sources")"
jobs="${jobs:-$(nproc)}"
name="columbina-ffmpeg-$ffmpeg_version-$ffmpeg_build"
started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
began=$SECONDS

# The value of a pin: pin dav1d version is $dav1d_version.
pin() { local variable="$1_$2"; printf '%s\n' "${!variable:-}"; }

# A tarball, checked against its SHA-256: the one of its name in --sources (or in a folder of
# it), else downloaded into the work folder. Says where it is.
fetch() {
  local key=$1 file url expected found attempt
  file="$(pin "$key" file)"
  url="$(pin "$key" url)"
  expected="$(pin "$key" sha256)"
  found=
  if [ -n "$sources" ]; then
    if [ -f "$sources/$file" ]; then
      found="$sources/$file"
    else
      found="$(find "$sources" -mindepth 2 -maxdepth 2 -type f -name "$file" | sort | head -n 1)"
    fi
  fi
  if [ -z "$found" ]; then
    found="$work/tarballs/$file"
    for attempt in 1 2 3; do
      if curl -fsSL --retry 5 --retry-all-errors -o "$found" "$url" \
        && [ "$(sha256sum "$found" | awk '{ print $1 }')" = "$expected" ]; then
        break
      fi
      [ "$attempt" = 3 ] && fail "$file could not be downloaded from $url, or its SHA-256 is not $expected"
      sleep 60
    done
  fi
  [ "$(sha256sum "$found" | awk '{ print $1 }')" = "$expected" ] || fail "$found is not $file, whose SHA-256 is $expected"
  echo "SHA-256 of $found is $expected, as pinned" >&2
  printf '%s\n' "$found"
}

rm -rf "$work"
mkdir -p "$work/tarballs" "$work/src" "$work/pristine" "$work/build" "$work/deps" "$work/stage" "$work/out"
deps="$work/deps"
keys="ffmpeg $ffmpeg_libraries_windows"
declare -A tarball
for key in $keys; do
  tarball[$key]="$(fetch "$key")"
  # Kept as it is, for the archive of the source.
  [ "${tarball[$key]}" = "$work/tarballs/$(pin "$key" file)" ] || cp "${tarball[$key]}" "$work/tarballs/"
done
# The signature of FFmpeg's tarball goes into the archive of the source too, where it is at hand.
if [ -f "${tarball[ffmpeg]}.asc" ]; then cp "${tarball[ffmpeg]}.asc" "$work/tarballs/"; fi

# Each source is unpacked twice: once to build from, once to compare with afterwards (changes.diff).
for key in $keys; do
  tar -xf "${tarball[$key]}" -C "$work/src"
  tar -xf "${tarball[$key]}" -C "$work/pristine"
  [ -d "$work/src/$(pin "$key" dir)" ] || fail "$(pin "$key" file) does not unpack into $(pin "$key" dir)"
done
src() { printf '%s\n' "$work/src/$(pin "$1" dir)"; }
[ "$(cat "$(src ffmpeg)/VERSION")" = "$ffmpeg_version" ] || fail "the VERSION of $ffmpeg_file is not $ffmpeg_version"

# Only what is built here is found: pkgconf looks in deps/ and nowhere else.
export PKG_CONFIG_LIBDIR="$(mixed "$deps/lib/pkgconfig")"
unset PKG_CONFIG_PATH
export CFLAGS="-O2" CXXFLAGS="-O2"
deps_m="$(mixed "$deps")"

# zlib: its makefile for MinGW builds in the tree of its source, so in a copy of it.
cp -r "$(src zlib)" "$work/build/zlib"
make -C "$work/build/zlib" -f win32/Makefile.gcc -j "$jobs" libz.a
mkdir -p "$deps/include" "$deps/lib"
cp "$work/build/zlib/zlib.h" "$work/build/zlib/zconf.h" "$deps/include/"
cp "$work/build/zlib/libz.a" "$deps/lib/"

# dav1d
meson setup "$work/build/dav1d" "$(src dav1d)" --prefix="$deps_m" --libdir=lib --buildtype=release \
  --default-library=static -Denable_tools=false -Denable_examples=false -Denable_tests=false -Denable_docs=false
ninja -C "$work/build/dav1d" -j "$jobs" install

# SVT-AV1, from a copy of its tree: it writes its library into Bin/Release of the tree itself.
cp -r "$(src svtav1)" "$work/build/svtav1-tree"
cmake -S "$work/build/svtav1-tree" -B "$work/build/svtav1" -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$deps_m" -DCMAKE_INSTALL_LIBDIR=lib \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
cmake --build "$work/build/svtav1" -j "$jobs"
cmake --install "$work/build/svtav1"

# Opus; without the stack protector, whose library MinGW would link as a DLL of its own.
mkdir -p "$work/build/opus"
(cd "$work/build/opus" && "$(src opus)/configure" --prefix="$deps_m" --disable-shared --enable-static \
  --disable-doc --disable-extra-programs --disable-stack-protector)
make -C "$work/build/opus" -j "$jobs" install

# LAME, the library alone.
mkdir -p "$work/build/lame"
(cd "$work/build/lame" && "$(src lame)/configure" --prefix="$deps_m" --disable-shared --enable-static \
  --disable-frontend --disable-decoder --disable-gtktest)
make -C "$work/build/lame" -j "$jobs" install

# nv-codec-headers: headers and ffnvcodec.pc, which its makefile writes beside itself, so from a copy.
cp -r "$(src nvcodec)" "$work/build/nvcodec"
make -C "$work/build/nvcodec" PREFIX="$deps_m" install

# AMF: its headers, as configure looks for them (AMF/core/Version.h).
cp -r "$(src amf)/AMF" "$deps/include/AMF"

# libvpl: the dispatcher, static. Outside MSVC it makes wcscpy_s a macro of its own, which breaks
# an inline function of the stralign.h of MinGW that windows.h brings in later; windows.h is read
# first, so that its functions are declared before the macro is (its source is not changed).
CXXFLAGS="-O2 -include windows.h" \
cmake -S "$(src libvpl)" -B "$work/build/libvpl" -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$deps_m" -DCMAKE_INSTALL_LIBDIR=lib \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTS=OFF -DBUILD_EXAMPLES=OFF -DINSTALL_EXAMPLES=OFF
cmake --build "$work/build/libvpl" -j "$jobs"
cmake --install "$work/build/libvpl"
# The dispatcher is C++, and its vpl.pc names no C++ runtime for a static link: the static one of
# GCC and the winpthreads that it uses, so that the DLLs load no libstdc++-6.dll or
# libwinpthread-1.dll (their notices are in share/licenses, see below).
sed -i 's|^Libs.private:.*$|Libs.private: -l:libstdc++.a -l:libwinpthread.a|' "$deps/lib/pkgconfig/vpl.pc"
grep -q '^Libs.private: -l:libstdc++.a -l:libwinpthread.a$' "$deps/lib/pkgconfig/vpl.pc" || fail "vpl.pc has no line Libs.private"

# FFmpeg. The components of ffmpeg-pins.sh, comma separated.
listed() { printf '%s' "$1" | tr ' ' ','; }
filters="$ffmpeg_filters"
cuda_llvm=--enable-cuda-llvm
configure_ffmpeg() {
  options=(
    --prefix="$work/stage"
    --target-os=mingw32
    --arch=x86_64
    --disable-everything
    --disable-autodetect
    --disable-doc
    --disable-debug
    --disable-programs
    --enable-ffmpeg
    --enable-ffprobe
    --disable-avdevice
    --disable-network
    --enable-shared
    --disable-static
    --enable-w32threads
    --enable-zlib
    $ffmpeg_lib_options_windows
    --enable-ffnvcodec
    --enable-nvenc
    --enable-nvdec
    $cuda_llvm
    --enable-d3d11va
    --enable-amf
    --enable-mediafoundation
    --enable-protocol="$(listed "$ffmpeg_protocols")"
    --enable-demuxer="$(listed "$ffmpeg_demuxers")"
    --enable-muxer="$(listed "$ffmpeg_muxers")"
    --enable-decoder="$(listed "$ffmpeg_decoders")"
    --enable-encoder="$(listed "$ffmpeg_encoders")"
    --enable-parser="$(listed "$ffmpeg_parsers")"
    --enable-hwaccel="$(listed "$ffmpeg_hwaccels")"
    --enable-filter="$(listed "$filters")"
    --pkg-config=pkgconf
    --pkg-config-flags=--static
    --extra-cflags="-I$deps_m/include"
    --extra-ldflags="-L$deps_m/lib -static-libgcc -static-libstdc++"
  )
  rm -rf "$work/build/ffmpeg"
  mkdir -p "$work/build/ffmpeg"
  (cd "$work/build/ffmpeg" && "$(src ffmpeg)/configure" "${options[@]}") > "$work/configure.out" 2>&1
}
fallback=
if ! configure_ffmpeg; then
  tail -n 30 "$work/build/ffmpeg/ffbuild/config.log" >&2 || true
  cat "$work/configure.out" >&2
  # Only a failure of CUDA with clang falls back; any other is the failure of the build.
  grep -qiE 'cuda|nvptx' "$work/configure.out" || fail "configure of FFmpeg failed, not for --enable-cuda-llvm"
  # D6: without clang for CUDA, no scale_cuda; NVENC and NVDEC stay.
  echo "ffmpeg-lgpl-windows.sh: configure failed with --enable-cuda-llvm; configuring again without it, and without scale_cuda" >&2
  cuda_llvm=
  filters="${ffmpeg_filters/scale_cuda /}"
  fallback="scale_cuda is not built: configure could not compile CUDA with clang (--enable-cuda-llvm), so the proxies scale on the processor."
  configure_ffmpeg || { cat "$work/configure.out" >&2; tail -n 40 "$work/build/ffmpeg/ffbuild/config.log" >&2; fail "configure of FFmpeg failed"; }
fi
cat "$work/configure.out"
if grep -q "did not match anything" "$work/configure.out"; then
  fail "configure names components that FFmpeg $ffmpeg_version does not have: $(grep 'did not match anything' "$work/configure.out" | tr '\n' ' ')"
fi
# Every component asked for is enabled: configure turns off one whose dependencies are missing, silently.
enabled="$work/build/ffmpeg/config_components.h"
for kind in protocol:PROTOCOL demuxer:DEMUXER muxer:MUXER decoder:DECODER encoder:ENCODER parser:PARSER hwaccel:HWACCEL filter:FILTER; do
  IFS=: read -r lower upper <<< "$kind"
  case "$lower" in
    protocol) list="$ffmpeg_protocols" ;; demuxer) list="$ffmpeg_demuxers" ;; muxer) list="$ffmpeg_muxers" ;;
    decoder) list="$ffmpeg_decoders" ;; encoder) list="$ffmpeg_encoders" ;; parser) list="$ffmpeg_parsers" ;;
    hwaccel) list="$ffmpeg_hwaccels" ;; filter) list="$filters" ;;
  esac
  for one in $list; do
    symbol="CONFIG_$(printf '%s' "${one}_$lower" | tr '[:lower:]' '[:upper:]') 1"
    grep -q "^#define $symbol$" "$enabled" || fail "configure did not enable the $lower $one (no '#define $symbol' in config_components.h): a dependency of it is missing"
  done
done
make -C "$work/build/ffmpeg" -j "$jobs"
make -C "$work/build/ffmpeg" install
stage="$work/stage"

# The import libraries for MSVC: <name>.lib, made by configure with lib.exe where it is on PATH,
# else here with dlltool from the .def of each DLL.
for dll in "$stage"/bin/*.dll; do
  base="$(basename "$dll" .dll)"
  lib="${base%-*}"
  [ -f "$stage/lib/$lib.lib" ] && continue
  def="$stage/lib/$base.def"
  [ -f "$def" ] || def="$(find "$work/build/ffmpeg" -name "$base.def" -o -name "lib$lib.def" | head -n 1)"
  [ -n "$def" ] && [ -f "$def" ] || fail "there is no .def of $base.dll to make $lib.lib from"
  [ -f "$stage/lib/$base.def" ] || cp "$def" "$stage/lib/$base.def"
  dlltool -m i386:x86-64 -d "$stage/lib/$base.def" -l "$stage/lib/$lib.lib" -D "$base.dll"
  echo "made lib/$lib.lib from $base.def with dlltool"
done

# The folder of the build.
folder="$work/out/$name"
mkdir -p "$folder/bin" "$folder/lib/pkgconfig" "$folder/share/licenses"
cp "$stage"/bin/*.exe "$stage"/bin/*.dll "$folder/bin/"
cp "$stage"/lib/*.lib "$stage"/lib/*.def "$stage"/lib/*.dll.a "$folder/lib/"
# Found where the folder lies, not where it was built.
for pc in "$stage"/lib/pkgconfig/*.pc; do
  sed 's|^prefix=.*|prefix=${pcfiledir}/../..|' "$pc" > "$folder/lib/pkgconfig/$(basename "$pc")"
done
cp -r "$stage/include" "$folder/include"
cp "$(src ffmpeg)/COPYING.LGPLv2.1" "$folder/LICENSE.txt"

# The license files, unchanged; for the headers that have none, the notices at their heads.
head_notice() {
  # The comment that a header begins with: /* … */, or the lines of // at its top.
  awk 'NR == 1 && /^\/\*/ { block = 1 } block { print; if (/\*\//) exit; next } /^\/\// { print; next } { exit }' "$1"
}
for key in $keys; do
  to="$folder/share/licenses/$(pin "$key" name)"
  mkdir -p "$to"
  from="$(pin "$key" licenses_from)"
  if [ -n "$from" ]; then
    {
      echo "$(pin "$key" name) $(pin "$key" version) has no license file of its own: each of its headers begins with its"
      echo "notice. These are the notices of its headers, each once, with the headers that it heads."
      find "$(src "$key")/$from" -type f -name '*.h' | sort | while read -r header; do
        printf '%s\t%s\n' "$(head_notice "$header" | sha256sum | awk '{ print $1 }')" "${header#"$(src "$key")/"}"
      done | sort -s -k1,1 | awk -F'\t' '{ if ($1 != last) { printf "\n%s ", $1 } printf "%s ", $2; last = $1 } END { print "" }' \
        | while read -r hash files; do
            [ -n "$hash" ] || continue
            echo
            echo "----- $files"
            echo
            notice="$(head_notice "$(src "$key")/${files%% *}")"
            if [ -n "$notice" ]; then printf '%s\n' "$notice"; else echo "(These headers begin with no notice.)"; fi
          done
    } > "$to/LICENSE"
    grep -q "Permission is hereby granted" "$to/LICENSE" || fail "the headers of $(pin "$key" name) have no notice of the MIT license at their heads"
  else
    for file in $(pin "$key" licenses); do cp "$(src "$key")/$file" "$to/$file"; done
  fi
done

# The runtime of the toolchain, linked into every file: the start-up code of MinGW-w64, whose notices
# are to go with the files, and winpthreads, for the C++ runtime of libvpl. libgcc and libstdc++,
# also linked in, are of GCC, under its Runtime Library Exception, which asks for no notice.
mkdir -p "$folder/share/licenses/MinGW-w64" "$folder/share/licenses/winpthreads"
cp "$MINGW_PREFIX/share/licenses/crt/COPYING.MinGW-w64-runtime.txt" "$folder/share/licenses/MinGW-w64/"
cp "$MINGW_PREFIX/share/licenses/winpthreads/COPYING" "$folder/share/licenses/winpthreads/"
runtime_crt="$(pacman -Q "${MINGW_PACKAGE_PREFIX}-crt")"
runtime_winpthreads="$(pacman -Q "${MINGW_PACKAGE_PREFIX}-winpthreads")"
runtime_gcc="$(pacman -Q "${MINGW_PACKAGE_PREFIX}-gcc")"

# What was changed in the sources before they were built: nothing. They were built out of their
# trees, or from copies, so the trees are as they were unpacked.
changes="$work/changes.diff"
(cd "$work" && diff -ruN pristine src > "$changes") || [ $? = 1 ]
[ -s "$changes" ] && echo "ffmpeg-lgpl-windows.sh: the sources differ from their tarballs after the build; changes.diff says how" >&2
cp "$changes" "$folder/changes.diff"

# Check the build: its version and license, what it is configured with, its components, and what
# its files load.
export PATH="$folder/bin:$PATH"
ffmpeg="$folder/bin/ffmpeg.exe"
ffprobe="$folder/bin/ffprobe.exe"
said="$("$ffmpeg" -hide_banner -version | sed -n 1p | tr -d '\r')"
case "$said" in "ffmpeg version $ffmpeg_version "*) ;; *) fail "$ffmpeg says \"$said\", not FFmpeg $ffmpeg_version" ;; esac
"$ffprobe" -hide_banner -version | sed -n 1p | grep -q "^ffprobe version $ffmpeg_version " || fail "$ffprobe is not of FFmpeg $ffmpeg_version"
# What the program says of its license, on one line (it wraps its lines).
license_said="$("$ffmpeg" -hide_banner -L | tr -d '\r' | tr '\n' ' ' | tr -s ' ')"
grep -q "GNU Lesser General Public License as published by" <<< "$license_said" || fail "$ffmpeg -L is not the LGPL's"
grep -q "version 2.1 of the License, or (at your option) any later version" <<< "$license_said" || fail "$ffmpeg -L is not the LGPL version 2.1 or later"
buildconf="$("$ffmpeg" -hide_banner -buildconf | tr -d '\r')"
for forbidden in --enable-gpl --enable-nonfree --enable-version3 --enable-cuda-nvcc --enable-libnpp; do
  grep -q -- "$forbidden\b" <<< "$buildconf" && fail "$ffmpeg is configured with $forbidden"
done
linked="$(grep -o -- '--enable-lib[a-z0-9_-]*' <<< "$buildconf" | sort | tr '\n' ' ')"
wanted="$(printf '%s\n' $ffmpeg_lib_options_windows | sort | tr '\n' ' ')"
[ "$linked" = "$wanted" ] || fail "$ffmpeg is configured with $linked, not with $wanted"
for library in "$folder"/bin/*.dll; do
  strings -n 8 "$library" | grep -E '^lib[a-z]+ license: ' | grep -v ': LGPL version 2.1 or later$' && fail "$(basename "$library") says another license than the LGPL version 2.1 or later"
done
check() { # <option of ffmpeg> <marks of a line> <names>
  local flag=$1 marks=$2 names=$3 listed one
  listed="$("$ffmpeg" -hide_banner "$flag" | tr -d '\r')"
  for one in $names; do
    # A format may be listed with its other names: "mov,mp4,m4a,3gp,3g2,mj2".
    grep -Eq "^ $marks ([^ ]*,)?$one(,[^ ]*)?( |$)" <<< "$listed" || fail "$ffmpeg $flag has no $one"
  done
}
# The lines of -decoders and -encoders begin with six marks (V....D), those of -demuxers and
# -muxers with three (D, E, and d of a device), those of -filters with two (T, S).
check -decoders '[A-Z.]{6}' "$ffmpeg_decoders"
check -encoders '[A-Z.]{6}' "$ffmpeg_encoders"
# ffmpeg -demuxers names a demuxer by its format, not by its name in configure (ffmpeg-pins.sh).
check -demuxers 'D[ E][ d]' "$(printf '%s\n' $ffmpeg_demuxers | sed 's/^image_//; s/^mpegps$/mpeg/' | tr '\n' ' ')"
check -muxers '[ D]E[ d]' "$ffmpeg_muxers"
check -filters '[A-Z.]{2}' "$filters"
"$ffmpeg" -hide_banner -decoders | grep -Eiw 'evc|libxevd' && fail "$ffmpeg has a decoder of EVC, and a file of EVC is to be refused"
hwaccels="$("$ffmpeg" -hide_banner -hwaccels | tr -d '\r')"
for one in cuda d3d11va; do grep -qx "$one" <<< "$hwaccels" || fail "$ffmpeg -hwaccels has no $one"; done
protocols="$("$ffmpeg" -hide_banner -protocols | tr -d '\r')"
for one in $ffmpeg_protocols; do grep -qx "  $one" <<< "$protocols" || fail "$ffmpeg -protocols has no $one"; done
# Loads nothing but its own DLLs and libraries of Windows itself (desktop/electron/engine-bundle.mjs
# refuses anything else the same way).
system='advapi32 avicap32 avrt bcrypt bcryptprimitives cfgmgr32 combase crypt32 d2d1 d3d11 d3d12 d3dcompiler_47 dnsapi dwmapi dwrite dxgi gdi32 imm32 iphlpapi kernel32 kernelbase mf mfplat mfreadwrite mmdevapi msimg32 ncrypt ntdll ole32 oleaut32 propsys psapi rpcrt4 secur32 setupapi shcore shell32 shlwapi user32 userenv usp10 uxtheme version winmm ws2_32'
own="$(cd "$folder/bin" && ls *.dll | tr '[:upper:]' '[:lower:]')"
for file in "$folder"/bin/*.exe "$folder"/bin/*.dll; do
  objdump -p "$file" | awk '/DLL Name:/ { print tolower($3) }' | while read -r imported; do
    case "$imported" in api-ms-win-*) continue ;; esac
    grep -qx "$imported" <<< "$own" && continue
    grep -qw "${imported%.dll}" <<< "$system" && [ "${imported%.dll}.dll" = "$imported" ] && continue
    fail "$(basename "$file") imports $imported, which is neither a DLL of this build nor a library of Windows itself"
  done
done

# BUILD.txt and NOTICES.txt.
digest() { sha256sum "$1" | awk '{ print $1 }'; }
version_of() { "$@" 2>&1 | sed -n 1p | tr -d '\r'; }
{
  echo "Columbina's build of FFmpeg $ffmpeg_version for Windows on x64: $name (win64, LGPL, shared)"
  echo
  echo "Built:    $started to $(date -u +%Y-%m-%dT%H:%M:%SZ), in $((SECONDS - began)) seconds, with $jobs jobs"
  echo "Script:   .github/scripts/ffmpeg-lgpl-windows.sh (SHA-256 $(digest "${BASH_SOURCE[0]}"))"
  echo "Pins:     .github/scripts/ffmpeg-pins.sh (SHA-256 $(digest "$here/ffmpeg-pins.sh"))"
  [ -n "${COLUMBINA_COMMIT:-}" ] && echo "Commit:   $COLUMBINA_COMMIT of Columbina's repository"
  echo "License:  LGPL version 2.1 or later (no --enable-gpl, --enable-nonfree or --enable-version3)"
  [ -n "$fallback" ] && echo "Note:     $fallback"
  echo
  echo "Sources (each tarball unchanged; changes.diff is empty):"
  for key in $keys; do
    printf '  %-17s %-10s %s\n      %s\n      SHA-256 %s\n' "$(pin "$key" name)" "$(pin "$key" version)" "$(pin "$key" file)" "$(pin "$key" url)" "$(pin "$key" sha256)"
  done
  echo
  echo "FFmpeg was configured with:"
  printf '  %s\n' "${options[@]}"
  echo
  echo "ffmpeg -buildconf:"
  printf '%s\n' "$buildconf"
  echo
  echo "Tools:"
  echo "  $(version_of gcc --version)"
  echo "  $(version_of clang --version)"
  echo "  $(version_of nasm --version)"
  echo "  meson $(version_of meson --version)"
  echo "  ninja $(version_of ninja --version)"
  echo "  $(version_of cmake --version)"
  echo "  pkgconf $(version_of pkgconf --version)"
  echo "  $(version_of make --version)"
  echo "  $(version_of ld --version)"
  echo "  $(version_of uname -srmo)"
  echo
  echo "Packages of MSYS2 (pacman -Q):"
  pacman -Q | sed 's/^/  /'
} > "$folder/BUILD.txt"

license_of() {
  case "$1" in
    ffmpeg) echo "GNU Lesser General Public License, version 2.1 or later" ;;
    dav1d) echo "BSD 2-Clause" ;;
    svtav1) echo "BSD 3-Clause Clear and BSD 2-Clause, with the Alliance for Open Media Patent License 1.0" ;;
    opus) echo "BSD 3-Clause" ;;
    lame) echo "GNU Lesser General Public License, version 2 or later" ;;
    zlib) echo "zlib License" ;;
    nvcodec | amf | libvpl) echo "MIT" ;;
  esac
}
use_of() {
  case "$1" in
    dav1d) echo "decodes AV1 (--enable-libdav1d)" ;;
    svtav1) echo "encodes AV1 (--enable-libsvtav1)" ;;
    opus) echo "encodes Opus (--enable-libopus)" ;;
    lame) echo "encodes MP3 (--enable-libmp3lame)" ;;
    zlib) echo "compression in PNG, TIFF, OpenEXR, MOV and Matroska (--enable-zlib)" ;;
    nvcodec) echo "headers that load NVENC, NVDEC and CUDA of the driver of an NVIDIA card (--enable-ffnvcodec)" ;;
    amf) echo "headers that load AMF of the driver of an AMD card (--enable-amf)" ;;
    libvpl) echo "the dispatcher of Intel VPL, which loads the runtime of an Intel graphics (--enable-libvpl)" ;;
  esac
}
{
  echo "Columbina's build of FFmpeg $ffmpeg_version for Windows on x64 ($name)"
  echo
  echo "The programs and DLLs in bin/ are FFmpeg $ffmpeg_version (https://ffmpeg.org), under the $(license_of ffmpeg):"
  echo "LICENSE.txt, and share/licenses/FFmpeg/. They are built from the tarball of its release,"
  echo "$ffmpeg_url (SHA-256 $ffmpeg_sha256), whose files are those of the tag n$ffmpeg_version of"
  echo "https://git.ffmpeg.org/ffmpeg.git, with no file changed (changes.diff is empty). How it was configured"
  echo "and built is in BUILD.txt."
  echo
  echo "Linked into the DLLs, each built as a static library from the tarball of its release, unchanged:"
  for key in $ffmpeg_libraries_windows; do
    echo
    echo "  $(pin "$key" name) $(pin "$key" version): $(use_of "$key")"
    echo "    License: $(license_of "$key"), in share/licenses/$(pin "$key" name)/ ($(pin "$key" licenses))"
    echo "    Source:  $(pin "$key" url)"
    echo "             SHA-256 $(pin "$key" sha256)"
  done
  echo
  echo "Linked into each file from the toolchain that built it (MSYS2 UCRT64), as BUILD.txt lists its packages:"
  echo
  echo "  MinGW-w64 runtime ($runtime_crt): the start-up code and runtime support of each file"
  echo "    License: MinGW-w64 runtime licensing, in share/licenses/MinGW-w64/ (COPYING.MinGW-w64-runtime.txt)"
  echo "  winpthreads ($runtime_winpthreads): the threads of the C++ runtime of the dispatcher of libvpl"
  echo "    License: MIT, with parts under BSD 3-Clause, in share/licenses/winpthreads/ (COPYING)"
  echo "  libgcc and libstdc++ ($runtime_gcc): GNU General Public License, version 3, with the GCC Runtime"
  echo "    Library Exception, under which they are linked into these files and ask for no notice"
  echo
  echo "The source of all of it, every tarball above unchanged with the scripts that built it from them,"
  echo "is $name-source.tar.xz, published with this build as an asset of the release"
  echo "ffmpeg-build-$ffmpeg_build of Columbina's repository, and with each release of Columbina that brings it."
  [ -n "$fallback" ] && { echo; echo "$fallback"; }
} > "$folder/NOTICES.txt"

# The manifest: the SHA-256 of every other file of the folder, by its path in it.
(cd "$folder" && find . -type f ! -name MANIFEST.sha256 | sed 's|^\./||' | LC_ALL=C sort | while read -r file; do
  printf '%s  %s\n' "$(digest "$file")" "$file"
done) > "$work/MANIFEST.sha256"
mv "$work/MANIFEST.sha256" "$folder/MANIFEST.sha256"

# The two assets.
release="$work/out/$name-release"
mkdir -p "$release"
(cd "$work/out" && zip -q -r -X "$release/$name-win64-lgpl-shared.zip" "$name")
source_folder="$work/out/$name-source"
mkdir -p "$source_folder/tarballs" "$source_folder/scripts"
cp "$work"/tarballs/* "$source_folder/tarballs/"
cp "${BASH_SOURCE[0]}" "$here/ffmpeg-pins.sh" "$source_folder/scripts/"
cp "$folder/BUILD.txt" "$folder/NOTICES.txt" "$folder/changes.diff" "$source_folder/"
cat > "$source_folder/README.txt" << EOF
The source of $name, Columbina's build of FFmpeg $ffmpeg_version for Windows on x64.

tarballs/   every source that it is built from, as downloaded and unchanged (their SHA-256 are
            in scripts/ffmpeg-pins.sh and BUILD.txt)
scripts/    ffmpeg-lgpl-windows.sh, which built it, and ffmpeg-pins.sh, which it reads
BUILD.txt   how it was configured and built, and with which tools
NOTICES.txt the licenses of what is in it
changes.diff  what was changed in the sources: nothing

To build it again, in the UCRT64 environment of MSYS2 with the packages that the script names:
  bash scripts/ffmpeg-lgpl-windows.sh --sources tarballs --work-dir /c/build --out /c/out
EOF
(cd "$work/out" && tar -cJf "$release/$name-source.tar.xz" "$name-source")
(cd "$release" && sha256sum "$name-win64-lgpl-shared.zip" "$name-source.tar.xz" > SHA256SUMS)

# Into --out: a folder that this script wrote there before is replaced, any other is refused.
mkdir -p "$out"
for target in "$out/$name" "$out/$name-release"; do
  if [ -e "$target" ]; then
    [ -f "$target/MANIFEST.sha256" ] || [ -f "$target/SHA256SUMS" ] || fail "$target is there and was not written by this script; name another --out"
    rm -rf "$target"
  fi
done
cp -r "$folder" "$out/$name"
cp -r "$release" "$out/$name-release"

echo
echo "$said, LGPL version 2.1 or later, is in $out/$name"
[ -n "$fallback" ] && echo "$fallback"
ls -l "$out/$name/bin"
cat "$out/$name-release/SHA256SUMS"
echo "Built in $((SECONDS - began)) seconds."
