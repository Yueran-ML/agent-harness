# The sources of the LGPL builds of FFmpeg that the packages bring, and what is enabled in them: one
# list for the build of Windows (.github/scripts/ffmpeg-lgpl-windows.sh) and that of macOS
# (.github/scripts/ffmpeg-lgpl-macos.sh), which source this file, and for the FFmpeg of the engine
# of CI on macOS (.github/scripts/build-ffmpeg.sh), which takes the tarball of FFmpeg from it.
# desktop/scripts/engine-notices.mjs names the same versions, sources and license files in the
# notices of the packages, and desktop/tests/engine-bundle-*.test.ts hold the two to each other.
#
# Each source is the tarball of a release, by <key>_file, downloaded from <key>_url and checked
# against <key>_sha256 before anything is unpacked; <key>_dir is the folder that it unpacks into,
# and <key>_licenses its license files there, which the builds copy unchanged into
# share/licenses/<key>_name/ of their prefix (two are written from the notices in the headers of
# the source: <key>_licenses_from). Where the SHA-256 came from, checked on 2026-12-07:
#   ffmpeg    the tarball is signed: its .asc was checked with gpg against the release key of
#             https://ffmpeg.org/ffmpeg-devel.asc, whose fingerprint ffmpeg.org/download.html gives
#             as FCF986EA15E6E293A5644F10B4322F04D67658D8 (a good signature of that key), and the
#             SHA-256 of the tarball then taken.
#   dav1d     the .sha256 published beside the tarball, and the same on the page of release-plan §0.3.
#   opus      the SHA-256 that https://opus-codec.org/downloads/ gives.
#   zlib      the SHA-256 that https://zlib.net/ gives.
#   nvcodec   the digest that GitHub gives of the asset of the release n13.0.19.1.
#   amf       the digest that GitHub gives of the asset AMF-headers-v1.5.3.tar.gz of the release v1.5.3.
#   svtav1    none published: taken on the first download, of the archive of the tag v4.3.0 of
#             https://github.com/AOMediaCodec/SVT-AV1 (where the project moved from GitLab with that
#             release; the tag is the commit e3d63405f9ba8219913a7276c2c47d10e5d022fe on both).
#   lame      none published: taken on the first download, and the same as the pin of macOS since 2026-11.
#   libvpl    none published: taken on the first download, of the archive of the tag v2.17.0
#             (commit d77f9195cf495b937631607333288fd917ae8939).
# The tarballs are kept, unchanged, in the source archive of each build of Windows.

# The number of the build of Windows made from these: columbina-ffmpeg-<version>-<build>. A build
# made from anything else here takes the next number.
ffmpeg_build=1

ffmpeg_name=FFmpeg
ffmpeg_version=9.0.3
ffmpeg_file="ffmpeg-$ffmpeg_version.tar.xz"
ffmpeg_url="https://ffmpeg.org/releases/ffmpeg-$ffmpeg_version.tar.xz"
ffmpeg_sha256=ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da
ffmpeg_dir="ffmpeg-$ffmpeg_version"
ffmpeg_licenses="COPYING.LGPLv2.1 LICENSE.md"
ffmpeg_signing_key=FCF986EA15E6E293A5644F10B4322F04D67658D8

dav1d_name=dav1d
dav1d_version=1.5.5
dav1d_file="dav1d-$dav1d_version.tar.xz"
dav1d_url="https://downloads.videolan.org/pub/videolan/dav1d/$dav1d_version/dav1d-$dav1d_version.tar.xz"
dav1d_sha256=ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e
dav1d_dir="dav1d-$dav1d_version"
dav1d_licenses="COPYING"

svtav1_name=SVT-AV1
svtav1_version=4.3.0
svtav1_file="SVT-AV1-v$svtav1_version.tar.gz"
svtav1_url="https://github.com/AOMediaCodec/SVT-AV1/archive/refs/tags/v$svtav1_version.tar.gz"
svtav1_sha256=687da7bc19b7f1bc8a18325d4ce2a468ecb41e3e59a807a5bd3393c537c95363
svtav1_dir="SVT-AV1-$svtav1_version"
svtav1_licenses="LICENSE.md LICENSE-BSD2.md PATENTS.md"

opus_name=Opus
opus_version=1.6.1
opus_file="opus-$opus_version.tar.gz"
opus_url="https://downloads.xiph.org/releases/opus/opus-$opus_version.tar.gz"
opus_sha256=6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1
opus_dir="opus-$opus_version"
opus_licenses="COPYING"

lame_name=LAME
lame_version=3.100
lame_file="lame-$lame_version.tar.gz"
lame_url="https://downloads.sourceforge.net/project/lame/lame/$lame_version/lame-$lame_version.tar.gz"
lame_sha256=ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
lame_dir="lame-$lame_version"
lame_licenses="COPYING LICENSE"

# Of Windows only from here on: macOS has zlib in itself, and none of the three below.
zlib_name=zlib
zlib_version=1.4
zlib_file="zlib-$zlib_version.tar.gz"
zlib_url="https://zlib.net/zlib-$zlib_version.tar.gz"
zlib_sha256=02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584
zlib_dir="zlib-$zlib_version"
zlib_licenses="LICENSE"

nvcodec_name=nv-codec-headers
nvcodec_version=13.0.19.1
nvcodec_file="nv-codec-headers-$nvcodec_version.tar.gz"
nvcodec_url="https://github.com/FFmpeg/nv-codec-headers/releases/download/n$nvcodec_version/nv-codec-headers-$nvcodec_version.tar.gz"
nvcodec_sha256=eab9d02d461035a4baded23d4f2e2834e5b17934820b79cea45baaf0c85383eb
nvcodec_dir="nv-codec-headers-$nvcodec_version"
# No license file: each header begins with its notice (MIT), which the build writes into LICENSE.
nvcodec_licenses="LICENSE"
nvcodec_licenses_from="include/ffnvcodec"

amf_name=AMF
amf_version=1.5.3
amf_file="AMF-headers-v$amf_version.tar.gz"
amf_url="https://github.com/GPUOpen-LibrariesAndSDKs/AMF/releases/download/v$amf_version/AMF-headers-v$amf_version.tar.gz"
amf_sha256=0f521ad98041f8001147cded4a660127f18b1c27a801a5cd691bda1fa48381be
amf_dir="amf-headers-v$amf_version"
# As nv-codec-headers: the notices (MIT) at the head of its headers, written into LICENSE.
amf_licenses="LICENSE"
amf_licenses_from="AMF"

libvpl_name=libvpl
libvpl_version=2.17.0
libvpl_file="libvpl-$libvpl_version.tar.gz"
libvpl_url="https://github.com/intel/libvpl/archive/refs/tags/v$libvpl_version.tar.gz"
libvpl_sha256=4de3e2faf1e8307fb282e4a43f443191810f6a6b0a484fffa7995ba1c814c6ec
libvpl_dir="libvpl-$libvpl_version"
libvpl_licenses="LICENSE third-party-programs.txt"

# The libraries of others in each build, by their keys above, and the --enable-lib… options of
# configure that link them: no other --enable-lib… option is given, and the packaging refuses a
# build configured with any other.
ffmpeg_libraries_windows="dav1d svtav1 opus lame zlib nvcodec amf libvpl"
ffmpeg_libraries_macos="dav1d svtav1 opus lame"
ffmpeg_lib_options_windows="--enable-libdav1d --enable-libsvtav1 --enable-libopus --enable-libmp3lame --enable-libvpl"
ffmpeg_lib_options_macos="--enable-libdav1d --enable-libsvtav1 --enable-libopus --enable-libmp3lame"

# What the build of Windows enables, from --disable-everything: what the engine, the ffmpeg of its
# proxies and the agent (ffmpeg and ffprobe) use, and the decoders that the studio promises
# (release-plan §1). No decoder of EVC: a file of EVC is to be refused as unsupported. These are
# the names of configure; ffmpeg -demuxers lists mpegps as mpeg, and image_<x>_pipe as <x>_pipe.
# mpegvideo, h264 and m4v are never opened by the engine (they are not in its DEMUXERS): MPEG-PS
# finds what a stream of its picture is by probing it with the raw demuxers: mpegvideo finds
# MPEG-1 and MPEG-2 in a VOB or MPG, h264 finds H.264 and m4v MPEG-4 Part 2; without them it takes
# such a picture for MP3. The build of macOS is not configured from these lists: it has every
# component of FFmpeg, these among them. The muxer and encoder rawvideo let this ffmpeg decode a
# frame into raw planes, which the tests compare the decoders of the engine with (they have to be
# of the version of the libav linked: DNxHR is decoded otherwise by 9.0.3 than by 9.0.2).
ffmpeg_protocols="file pipe"
ffmpeg_demuxers="mov matroska avi mpegts mpegps mxf wav mp3 flac ogg aac image_png_pipe image_jpeg_pipe image_webp_pipe image_tiff_pipe image_exr_pipe rawvideo mpegvideo h264 m4v"
ffmpeg_muxers="mp4 mov mxf wav ipod flac mp3 opus null rawvideo"
ffmpeg_decoders="h264 hevc av1 libdav1d vp8 vp9 mpeg1video mpeg2video mpeg4 mjpeg prores prores_raw dnxhd dvvideo ffv1 theora png webp tiff exr rawvideo aac aac_latm ac3 eac3 mp2 mp2float mp3 mp3float flac alac opus vorbis pcm_s16le pcm_s16be pcm_s24le pcm_s24be pcm_s32le pcm_f32le pcm_dvd pcm_bluray"
ffmpeg_encoders="rawvideo libsvtav1 prores_ks dnxhd aac pcm_s16le pcm_s24le pcm_f32le flac libmp3lame libopus h264_nvenc hevc_nvenc av1_nvenc h264_qsv hevc_qsv av1_qsv h264_amf hevc_amf av1_amf h264_mf hevc_mf"
ffmpeg_parsers="h264 hevc av1 vp8 vp9 mpegvideo mpeg4video mjpeg png webp dnxhd aac aac_latm ac3 mpegaudio flac opus vorbis"
ffmpeg_hwaccels="h264_d3d11va h264_d3d11va2 hevc_d3d11va hevc_d3d11va2 av1_d3d11va av1_d3d11va2 vp9_d3d11va vp9_d3d11va2 mpeg2_d3d11va mpeg2_d3d11va2 h264_nvdec hevc_nvdec av1_nvdec vp9_nvdec mpeg2_nvdec"
# amovie is never used: configure links libavfilter against libavformat only when movie or amovie
# is enabled, and ametadata (which writes with avio) needs libavformat.
ffmpeg_filters="scale scale_cuda format null realtime aresample aformat anull silencedetect ametadata amovie"
