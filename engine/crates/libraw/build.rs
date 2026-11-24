//! Builds `LibRaw` 0.22.3 and the shim between it and Rust (`src/shim.cpp`) as one static library,
//! and links it.
//!
//! `LibRaw` is found by the environment variable `LIBRAW_DIR`, as `columbina-ocio` finds
//! `OpenColorIO` by `OCIO_DIR`: the folder of its source as its tarball unpacks
//! (`https://www.libraw.org/data/LibRaw-0.22.3.tar.gz`, which `.github/scripts/libraw.sh`
//! fetches and checks), with `libraw/libraw.h` and `src/`. Nothing of it is copied into the
//! repository, and nothing of it is changed: it is compiled as it is, under its CDDL-1.0.
//!
//! What is compiled is the library and nothing else: the 79 files of `LIB_OBJECTS` of its
//! `Makefile.dist` (every `.cpp` under `src/` but the three `*_ph.cpp`, which only gather others),
//! none of its samples. None of them can be left out: the C interface (`libraw_c_api.cpp`) calls
//! every stage, its own developing among them, and the table of the virtual functions of the
//! class `LibRaw` names its demosaics, so that a file left out is a symbol that the linker does
//! not find.
//!
//! The defines are those of its static library in `Makefile.msvc` (`LIBRAW_NODLL`,
//! `LIBRAW_BUILDLIB`), and nothing that would need another library: no `USE_JPEG` (libjpeg), no
//! `USE_ZLIB`, no `USE_LCMS`/`USE_LCMS2`, no `USE_RAWSPEED`, no `USE_DNGSDK`, no `USE_X3FTOOLS`,
//! no `USE_6BY9RPI`; and no `OpenMP` (no `/openmp` or `-fopenmp`, so that `_OPENMP` is not defined
//! and `LIBRAW_USE_OPENMP` is not either). The engine decodes frames on threads of its own, each
//! with an instance of its own.
//!
//! The engine is linked with the static C runtime of Microsoft (`engine/.cargo/config.toml`,
//! `+crt-static`), and so is this: `cc` is told so where the target says it, which makes it
//! compile with `/MT`.

use std::env;
use std::path::{Path, PathBuf};

/// The source files of the library, from the folder that `LIBRAW_DIR` names.
const SOURCES: [&str; 79] = [
    "src/decoders/canon_600.cpp",
    "src/decoders/crx.cpp",
    "src/decoders/decoders_dcraw.cpp",
    "src/decoders/decoders_libraw.cpp",
    "src/decoders/decoders_libraw_dcrdefs.cpp",
    "src/decoders/dng.cpp",
    "src/decoders/fp_dng.cpp",
    "src/decoders/fuji_compressed.cpp",
    "src/decoders/generic.cpp",
    "src/decoders/kodak_decoders.cpp",
    "src/decoders/load_mfbacks.cpp",
    "src/decoders/olympus14.cpp",
    "src/decoders/pana8.cpp",
    "src/decoders/smal.cpp",
    "src/decoders/sonycc.cpp",
    "src/decoders/unpack.cpp",
    "src/decoders/unpack_thumb.cpp",
    "src/decompressors/losslessjpeg.cpp",
    "src/demosaic/aahd_demosaic.cpp",
    "src/demosaic/ahd_demosaic.cpp",
    "src/demosaic/dcb_demosaic.cpp",
    "src/demosaic/dht_demosaic.cpp",
    "src/demosaic/misc_demosaic.cpp",
    "src/demosaic/xtrans_demosaic.cpp",
    "src/integration/dngsdk_glue.cpp",
    "src/integration/rawspeed_glue.cpp",
    "src/libraw_c_api.cpp",
    "src/libraw_datastream.cpp",
    "src/metadata/adobepano.cpp",
    "src/metadata/canon.cpp",
    "src/metadata/ciff.cpp",
    "src/metadata/cr3_parser.cpp",
    "src/metadata/epson.cpp",
    "src/metadata/exif_gps.cpp",
    "src/metadata/fuji.cpp",
    "src/metadata/hasselblad_model.cpp",
    "src/metadata/identify.cpp",
    "src/metadata/identify_tools.cpp",
    "src/metadata/kodak.cpp",
    "src/metadata/leica.cpp",
    "src/metadata/makernotes.cpp",
    "src/metadata/mediumformat.cpp",
    "src/metadata/minolta.cpp",
    "src/metadata/misc_parsers.cpp",
    "src/metadata/nikon.cpp",
    "src/metadata/normalize_model.cpp",
    "src/metadata/olympus.cpp",
    "src/metadata/p1.cpp",
    "src/metadata/pentax.cpp",
    "src/metadata/samsung.cpp",
    "src/metadata/sony.cpp",
    "src/metadata/tiff.cpp",
    "src/postprocessing/aspect_ratio.cpp",
    "src/postprocessing/dcraw_process.cpp",
    "src/postprocessing/mem_image.cpp",
    "src/postprocessing/postprocessing_aux.cpp",
    "src/postprocessing/postprocessing_utils.cpp",
    "src/postprocessing/postprocessing_utils_dcrdefs.cpp",
    "src/preprocessing/ext_preprocess.cpp",
    "src/preprocessing/raw2image.cpp",
    "src/preprocessing/subtract_black.cpp",
    "src/tables/cameralist.cpp",
    "src/tables/colorconst.cpp",
    "src/tables/colordata.cpp",
    "src/tables/wblists.cpp",
    "src/utils/curves.cpp",
    "src/utils/decoder_info.cpp",
    "src/utils/init_close_utils.cpp",
    "src/utils/open.cpp",
    "src/utils/phaseone_processing.cpp",
    "src/utils/read_utils.cpp",
    "src/utils/thumb_utils.cpp",
    "src/utils/utils_dcraw.cpp",
    "src/utils/utils_libraw.cpp",
    "src/write/apply_profile.cpp",
    "src/write/file_write.cpp",
    "src/write/tiff_writer.cpp",
    "src/x3f/x3f_parse_process.cpp",
    "src/x3f/x3f_utils_patched.cpp",
];

/// The version that the shim is written against, as `libraw/libraw_version.h` says it.
const VERSION: (&str, &str, &str) = ("0", "22", "3");

fn main() {
    println!("cargo:rerun-if-env-changed=LIBRAW_DIR");
    println!("cargo:rerun-if-changed=src/shim.cpp");
    let Some(dir) = env::var_os("LIBRAW_DIR").map(PathBuf::from) else {
        fail(
            "the environment variable LIBRAW_DIR is not set. It must name the folder of the \
             source of LibRaw 0.22.3, as https://www.libraw.org/data/LibRaw-0.22.3.tar.gz \
             unpacks (with libraw/libraw.h and src/); .github/scripts/libraw.sh fetches it and \
             checks its sha256.",
        );
    };
    let header = dir.join("libraw/libraw.h");
    if !header.is_file() {
        fail(&format!(
            "LIBRAW_DIR is {}, which has no libraw/libraw.h. It must name the folder that the \
             tarball of LibRaw 0.22.3 unpacks into.",
            dir.display()
        ));
    }
    check_version(&dir);
    for source in SOURCES {
        if !dir.join(source).is_file() {
            fail(&format!(
                "LIBRAW_DIR is {}, which has no {source}: it is not the source of LibRaw 0.22.3 \
                 as its tarball unpacks.",
                dir.display()
            ));
        }
    }

    let target_feature = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    let crt_static = target_feature
        .split(',')
        .any(|feature| feature == "crt-static");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .include(&dir)
        .define("LIBRAW_NODLL", None)
        .define("LIBRAW_BUILDLIB", None)
        .static_crt(crt_static)
        // LibRaw is old C++ that warns much, and its warnings are not ours to mend.
        .warnings(false)
        .file("src/shim.cpp");
    for source in SOURCES {
        build.file(dir.join(source));
    }
    let windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if windows {
        // As `Makefile.msvc` compiles it (`/DWIN32`).
        build.define("WIN32", None);
    }
    // The standard of C++ is the compiler's own, as LibRaw's makefiles leave it.
    if build.get_compiler().is_like_msvc() {
        // Exceptions of C++ as LibRaw throws and catches them, and no warnings, as its
        // Makefile.msvc has it.
        build.flag("/EHsc").flag("/W0");
    } else {
        build.flag("-w");
    }
    build.compile("columbina_libraw");
    if windows {
        // The data streams of LibRaw name the sockets of Windows (libraw_datastream.h includes
        // winsock2.h and uses ntohs), as its samples link ws2_32.
        println!("cargo:rustc-link-lib=ws2_32");
    }
    println!("cargo:root={}", dir.display());
}

/// Fail unless `libraw/libraw_version.h` says the version of [`VERSION`].
fn check_version(dir: &Path) {
    let path = dir.join("libraw/libraw_version.h");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let said = |name: &str| {
        text.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            if words.next() == Some("#define") && words.next() == Some(name) {
                words.next().map(str::to_owned)
            } else {
                None
            }
        })
    };
    let found = (
        said("LIBRAW_MAJOR_VERSION"),
        said("LIBRAW_MINOR_VERSION"),
        said("LIBRAW_PATCH_VERSION"),
    );
    let wanted = (
        Some(VERSION.0.to_owned()),
        Some(VERSION.1.to_owned()),
        Some(VERSION.2.to_owned()),
    );
    if found != wanted {
        fail(&format!(
            "LIBRAW_DIR is {}, whose libraw/libraw_version.h says {found:?}, and the shim \
             (src/shim.cpp) is written for LibRaw {}.{}.{}.",
            dir.display(),
            VERSION.0,
            VERSION.1,
            VERSION.2
        ));
    }
}

fn fail(message: &str) -> ! {
    // A panic of a build script is printed with its message, and fails the build of the crate.
    panic!("\n\ncolumbina-libraw: {message}\n\n");
}
