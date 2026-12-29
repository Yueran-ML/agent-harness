# Third-party software in the engine of the studio

<!--
For maintainers (this comment is not shipped: electron/engine-bundle.mjs drops it).
FFmpeg is built from the tarballs that .github/scripts/ffmpeg-pins.sh pins, on Windows by
.github/scripts/ffmpeg-lgpl-windows.sh (whose zip CI fetches from the release ffmpeg-build-1 by
its SHA-256, .github/scripts/ffmpeg.sh) and on macOS by .github/scripts/ffmpeg-lgpl-macos.sh, and
so are the libraries of others that it links in, whose notices the packaging writes
(FFMPEG_LIBRARIES of scripts/engine-notices.mjs).
The passages between the comments `win32` and `/win32` (or `darwin` and `/darwin`), each on a
line of its own, are shipped in the package of that system alone (forSystem() of
scripts/engine-notices.mjs).
-->

<!-- win32 -->
The engine of the studio, `clavilux-engine.exe`, is part of Clavilux and is under its MIT
license. The package brings it in `resources/engine/`, together with software of others that it
needs, each under its own license. This file is copied there as well, followed by what only the
build can tell: the exact build of FFmpeg, the DirectX Shader Compiler of Microsoft that it compiles
its shaders with, with its terms and version, the versions of OpenColorIO and of the libraries
linked with it, the source of LibRaw, the database of Lensfun and the build of ONNX Runtime that
the package brings, and the Rust crates in the engine.
<!-- /win32 -->
<!-- darwin -->
The engine of the studio, `clavilux-engine`, is part of Clavilux and is under its MIT license.
The package brings it in `Clavilux.app/Contents/Resources/engine/`, together with software of
others that it needs, each under its own license. This file is copied there as well, followed by
what only the build can tell: the exact build of FFmpeg and its source, the versions of
OpenColorIO and of the libraries linked with it, the source of LibRaw, the database of Lensfun
and the build of ONNX Runtime that the package brings, and the Rust crates in the engine.
<!-- /darwin -->

## FFmpeg

<!-- win32 -->
`avcodec-63.dll`, `avformat-63.dll`, `avutil-61.dll`, `swresample-7.dll`, `swscale-10.dll`,
`avfilter-12.dll`, `ffmpeg.exe` and `ffprobe.exe` are FFmpeg (https://ffmpeg.org), copyright (c)
2000-2026 the FFmpeg developers. FFmpeg is a trademark of Fabrice Bellard.

- **Which build.** FFmpeg 9.0, built for Windows on x64 from the source of its release by
  `.github/scripts/ffmpeg-lgpl-windows.sh` of Clavilux's repository, as a shared build with only
  the parts that Clavilux uses. It is configured with neither `--enable-gpl`,
  `--enable-version3` nor `--enable-nonfree`. It links no library but those of Windows itself and
  the libraries of others that the same script builds as static libraries from the tarballs of
  their releases and links into the files of FFmpeg: dav1d (AV1 decoding), SVT-AV1 (AV1
  encoding), Opus, LAME (MP3 encoding), zlib and libvpl (Intel Quick Sync Video), and the headers
  of nv-codec-headers (NVIDIA NVENC and NVDEC) and of AMF (AMD). The toolchain that built it links
  in its own runtime: the start-up code of MinGW-w64, and winpthreads for libvpl. *This build of
  FFmpeg* below names their versions, sources and licenses. The packaging checks that its `ffmpeg
  -buildconf` says so.
<!-- /win32 -->
<!-- darwin -->
`libavcodec.63.dylib`, `libavformat.63.dylib`, `libavutil.61.dylib`, `libswresample.7.dylib`,
`libswscale.10.dylib`, `libavfilter.12.dylib`, `libavdevice.63.dylib`, `ffmpeg` and `ffprobe` are
FFmpeg (https://ffmpeg.org), copyright (c) 2000-2026 the FFmpeg developers. FFmpeg is a trademark
of Fabrice Bellard.

- **Which build.** FFmpeg 9.0, built for macOS on Apple silicon from the source of its release by
  `.github/scripts/ffmpeg-lgpl-macos.sh` of Clavilux's repository, as a shared build. It is
  configured with neither `--enable-gpl`, `--enable-version3` nor `--enable-nonfree`. It links no
  library but those of macOS itself and four libraries of others, which the same script builds as
  static libraries from the tarballs of their releases and links into the files of FFmpeg: dav1d
  (AV1 decoding), SVT-AV1 (AV1 encoding), Opus and LAME (MP3 encoding). *This build of FFmpeg*
  below names their versions, sources and licenses. The packaging checks that its `ffmpeg
  -buildconf` says so.
<!-- /darwin -->
- **License.** These files are under the GNU Lesser General Public License, version 2.1 or (at
  your option) any later version. Its text is `licenses/FFmpeg/LICENSE.txt`; FFmpeg's own
  `COPYING.LGPLv2.1` and `LICENSE.md` are in `licenses/FFmpeg/FFmpeg/`. FFmpeg comes with no
  warranty.
<!-- win32 -->
- **How the engine uses them.** The engine is linked dynamically against the five libraries
  `avcodec`, `avformat`, `avutil`, `swresample` and `swscale`. Windows loads them by name from this
  folder when the engine starts. `ffmpeg.exe` and `ffprobe.exe` are separate programs that the
  engine runs to make proxies of media and to look into media; they also load `avfilter`.
<!-- /win32 -->
<!-- darwin -->
- **How the engine uses them.** The engine is linked dynamically against the five libraries
  `avcodec`, `avformat`, `avutil`, `swresample` and `swscale`. macOS loads them from this folder
  when the engine starts: each file names the libraries that it loads by `@loader_path/<name>`,
  the folder of the file itself. `ffmpeg` and `ffprobe` are separate programs that the engine
  runs to make proxies of media and to look into media; they also load `avfilter` and `avdevice`.
<!-- /darwin -->
- **Replacing them.** You may replace these files with your own build of FFmpeg 9.0, modified or
  not, as long as it keeps the same names and interface (libavcodec 63, libavformat 63, libavutil
  61, libswresample 7, libswscale 10). The engine uses whatever libraries lie in this folder. The
  `ffmpeg` that makes proxies may also be named by its full path with the variable
  `CLAVILUX_PROXY_FFMPEG`.
<!-- win32 -->
  The import libraries (`.lib`, `.def`), headers and `pkg-config` files of this build, to build
  against it, are in its zip, named below.
<!-- /win32 -->
<!-- darwin -->
  A library that replaces one of these is to load the others by `@loader_path/<name>` too
  (`install_name_tool -change`), and to be signed, ad hoc at least (`codesign --sign -`), since
  Apple silicon runs no code that is not signed.
<!-- /darwin -->
- **Source.** The tarball of the release that it is built from, and the tag of the FFmpeg
  repository (https://git.ffmpeg.org/ffmpeg.git, mirrored at https://github.com/FFmpeg/FFmpeg)
  whose files it holds, are given below under *This build of FFmpeg*, with the tarballs of the
  libraries linked into it. No file of FFmpeg or of those libraries is changed. The script that
  configured and built them, and the file `.github/scripts/ffmpeg-pins.sh` that pins their
  versions and SHA-256, are in Clavilux's repository.
<!-- win32 -->
  The archive of all of that source, with those scripts, is an asset of the release of this build
  named below; what was changed in the sources, which is nothing, is `licenses/FFmpeg/changes.diff`.
<!-- /win32 -->
  These libraries are under their own licenses, whose files are in `licenses/FFmpeg/<name>/`.
- **The Independent JPEG Group.** This software is based in part on the work of the Independent
  JPEG Group: the discrete cosine transforms of libavcodec (`jfdctfst.c`, `jfdctint_template.c`
  and `jrevdct.c` of FFmpeg) come from libjpeg, as FFmpeg's `LICENSE.md` says.

## OpenColorIO

The engine manages colour with OpenColorIO (https://opencolorio.org), copyright Contributors to
the OpenColorIO Project. It is linked statically into the engine, together with the libraries
that OpenColorIO is built with: yaml-cpp, expat, Imath, pystring, minizip-ng and zlib.
None of them is a file of its own in this folder.

- **Which build.** OpenColorIO is built as a static library from the source of its release,
  checked against its SHA-256, by `engine/crates/ocio/ci/build-ocio.ps1` (on Windows) or
  `build-ocio.sh` beside it (on macOS) of Clavilux's repository. Its own CMake fetches the other
  libraries at the versions that it recommends. The versions, and the source of each, are listed
  below under *OpenColorIO and the libraries linked with it*. The packaging checks that the
  OpenColorIO that the engine is built with is of that version.
- **License.** OpenColorIO is under the BSD 3-Clause License, whose text is
  `licenses/OpenColorIO/LICENSE`. It includes code of other projects, whose notices are
  `licenses/OpenColorIO/THIRD-PARTY.md` (among them SampleICC and xxHash, which are compiled into
  the library; it lists some that only its tools and plugins use, which are not built here) and
  `licenses/OpenColorIO/FileFormatCDL-NOTICE.txt`. yaml-cpp and expat are under the MIT license
  (yaml-cpp includes dragonbox, `licenses/yaml-cpp/dragonbox-NOTICE.txt`), Imath and pystring under
  the BSD 3-Clause License, and minizip-ng and zlib under the zlib license. The text of each is in
  `licenses/<name>/`. They come with no warranty.
- **The ACES configs.** The colour spaces, displays and views of the studio are those of the
  configs for the Academy Color Encoding System (ACES) that are built into OpenColorIO
  (`ocio://studio-config-latest`, the ACES Studio config). They are part of its source
  (`src/OpenColorIO/builtinconfigs`), under its BSD 3-Clause License, and are made by the
  OpenColorIO-Config-ACES project
  (https://github.com/AcademySoftwareFoundation/OpenColorIO-Config-ACES).
- **Source.** https://github.com/AcademySoftwareFoundation/OpenColorIO, and the repository of each
  library at the tag listed below.

## LibRaw

The engine reads the raw files of cameras (CinemaDNG and the raw files of photographs) with LibRaw
(https://www.libraw.org), copyright (C) 2008-2025 LibRaw LLC. It is compiled from its source and
linked statically into the engine. It is not a file of its own in this folder.

- **Which version.** LibRaw 0.22.3, from the tarball of its release,
  https://www.libraw.org/data/LibRaw-0.22.3.tar.gz (SHA-256
  `789f3c33466210a1a0907f747a97c715d21bbf4af712f257fcbbd90111b227e4`), whose files are those of
  the tag 0.22.3 of https://github.com/LibRaw/LibRaw. The build checks the tarball against that
  SHA-256, and the packaging checks that the source the engine was built with is of that version.
- **Unmodified.** No file of LibRaw is changed. The engine calls it through its C interface,
  through a shim of its own (`engine/crates/libraw/src/shim.cpp` of Clavilux's repository), which
  is part of Clavilux, under its MIT license, and contains no part of LibRaw.
- **License.** LibRaw is offered under the GNU Lesser General Public License version 2.1 or the
  Common Development and Distribution License (CDDL) version 1.0, at the choice of whoever uses it.
  The engine uses it under the CDDL 1.0, whose text is `licenses/LibRaw/LICENSE.CDDL`. Its
  copyright notice, which names the code of others that LibRaw includes (of dcraw by Dave Coffin,
  DCB and FBDD by Jacek Gozdz, the X3F library by Roland Karlsson, and the Adobe DNG SDK), is
  `licenses/LibRaw/COPYRIGHT`. It comes with no warranty.
- **Source.** The source of LibRaw, as it is compiled into the engine, is the tarball and the tag
  named above, and is available from them under the CDDL 1.0.

## Signalsmith Stretch

The engine changes the speed of sound without changing its pitch, and moves its pitch, with
Signalsmith Stretch (https://github.com/Signalsmith-Audio/signalsmith-stretch), copyright (c) 2022
Geraint Luff / Signalsmith Audio Ltd., which uses Signalsmith Linear
(https://github.com/Signalsmith-Audio/linear), copyright (c) 2025 Signalsmith Audio, for its
transforms. Both are libraries of C++ headers, compiled into the engine from their
sources. Neither is a file of its own in this folder.

- **Which version.** The headers are kept in Clavilux's repository
  (`engine/crates/stretch/vendor/`), copied unchanged from the releases listed below under
  *Libraries compiled into the engine from their sources*.
- **License.** Both are under the MIT license, whose texts are
  `licenses/signalsmith-stretch/LICENSE.txt` and `licenses/signalsmith-linear/LICENSE.txt`. They
  come with no warranty.

## Lensfun

The lens corrections of the Photo page find the profile of a lens in the database of the Lensfun
project (https://lensfun.github.io), made by the Lensfun contributors:

Lens profiles from the Lensfun project's database, CC BY-SA 3.0.

- **What is brought.** The XML files of the database, `data/db/*.xml` of
  https://github.com/lensfun/lensfun, unchanged, in `resources/lensfun/` of the application
  (`Contents/Resources/lensfun/` of `Clavilux.app` on macOS), where the package brings them:
  *The database of Lensfun* below says how many, and of which commit. The engine reads them
  with a reader of its own (`engine/crates/media/src/lens/lensfun.rs` of Clavilux's repository).
  No code of Lensfun, whose library is under the LGPL, is in the engine or in this folder.
- **License.** The database is under the Creative Commons Attribution-ShareAlike 3.0 Unported
  License (CC BY-SA 3.0), whose text is `licenses/Lensfun/cc-by-sa-3.0.txt`. Files of the
  database that were changed would be released under the same licence. It comes with no
  warranty.
- **Source.** https://github.com/lensfun/lensfun, its folder `data/db`.

## ONNX Runtime

The models of the Photo page (the selections of a subject, of people, of an object and of the sky,
removing, super resolution and the analysis of faces) run with ONNX Runtime
(https://onnxruntime.ai), copyright (c) Microsoft Corporation.

<!-- win32 -->
- **Which build.** `onnxruntime/onnxruntime.dll` is ONNX Runtime 1.32.0 for the processor on
  Windows x64, Microsoft's build of its release as `onnxruntime-win-x64-1.32.0.zip` or the NuGet
  package `Microsoft.ML.OnnxRuntime` 1.32.0 (`runtimes/win-x64/native/`) brings it,
  unmodified, where the package brings it: *This build of ONNX Runtime* below says whether it
  does. The engine loads it when a model first runs. ONNX Runtime with DirectML, for the graphics
  card, requires manual import of the runtime and its licence files. Automatic download
  is unavailable until the registry includes verified release files.
<!-- /win32 -->
<!-- darwin -->
- **Which build.** `onnxruntime/libonnxruntime.dylib` is ONNX Runtime 1.32.0, Microsoft's build
  for macOS on Apple silicon of its release as `onnxruntime-osx-arm64-1.32.0.tgz`
  (`lib/libonnxruntime.1.32.0.dylib`) or the NuGet package `Microsoft.ML.OnnxRuntime` 1.32.0
  (`runtimes/osx-arm64/native/libonnxruntime.dylib`) brings it, where the package brings it: *This build of ONNX Runtime*
  below says whether it does. Its install name is made `@loader_path/libonnxruntime.dylib` and it
  is signed again, ad hoc; nothing else of it is changed. The engine loads it when a model first
  runs, on the processor and, with CoreML, on the graphics card: nothing is downloaded for the
  graphics card on macOS.
<!-- /darwin -->
- **License.** ONNX Runtime is under the MIT License, whose text is
  `licenses/ONNXRuntime/LICENSE`. The notices of the software of others that it holds are
  `licenses/ONNXRuntime/ThirdPartyNotices.txt`. It comes with no warranty.
- **Source.** https://github.com/microsoft/onnxruntime, the tag `v1.32.0`.
- **The models.** No model is in the package. Each is downloaded, or imported by hand, when its
  feature is first used, with its own licence files beside it. The application lists them, with
  their licences, under Settings, *Credits and licences*.

## Rust crates

The engine is compiled from crates of crates.io. Most of them are under the MIT license or the
Apache License 2.0, or both. The list below is generated from `engine/Cargo.lock` by
`desktop/scripts/engine-notices.mjs` when the package is made. It covers the crates that the
engine is compiled from on this system. It leaves out those used only for building or testing it,
and the procedural macros, which run in the compiler and are not part of the program.
The license files of each crate (its copyright notice and license text) are copied unchanged into
`licenses/crates/<name>-<version>/`.
