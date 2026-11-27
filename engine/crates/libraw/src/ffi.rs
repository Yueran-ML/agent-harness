//! The C interface of the shim (`src/shim.cpp`), and the only unsafe code of the crate: a
//! [`Handle`] is one `LibRaw` object, opened on the bytes of a file that it owns, and closed when
//! it is dropped, whatever happened to it. Each call here wraps one function of the shim, which
//! catches every exception of C++ and gives a code in its place.
//!
//! A handle cannot be sent to another thread (it holds a raw pointer, which is neither `Send`
//! nor `Sync`): `LibRaw` is safe only where an object of it is made and used on one thread.

use std::ffi::{c_int, c_uint, c_void};
use std::ptr::NonNull;

/// How many values `LibRaw` keeps of the black of a sensor (`LIBRAW_CBLACK_SIZE`): four, one a
/// colour; the rows and the columns of a pattern; and the pattern.
pub const CBLACK_SIZE: usize = 4104;

/// The code of a handle that could not be made (`LibRaw` could not be given its memory).
pub const NO_HANDLE: i32 = -200_000;

/// The code of a shim whose `struct columbina_libraw_info` is not of the size of [`Info`]: one
/// of the two was changed without the other, and nothing is read through them.
pub const LAYOUT: i32 = -200_005;

/// What the shim reads of a file (`struct columbina_libraw_info` of `src/shim.cpp`), field for
/// field and in the same order.
#[repr(C)]
#[derive(Clone)]
pub struct Info {
    pub raw_width: u32,
    pub raw_height: u32,
    pub raw_pitch: u32,
    pub width: u32,
    pub height: u32,
    pub top_margin: u32,
    pub left_margin: u32,
    pub crop_left: u32,
    pub crop_top: u32,
    pub crop_width: u32,
    pub crop_height: u32,
    pub flip: i32,
    pub filters: u32,
    pub colors: i32,
    pub is_foveon: u32,
    pub dng_version: u32,
    pub raw_count: u32,
    pub pattern: [[i32; 2]; 8],
    pub xtrans: [[i32; 6]; 6],
    pub cdesc: [u8; 8],
    pub has_mosaic: u32,
    pub has_other: u32,
    pub data_errors: u32,
    pub decoder_flags: u32,
    pub decoder: [u8; 64],
    pub black: u32,
    pub maximum: u32,
    pub cblack: [u32; CBLACK_SIZE],
    pub cam_mul: [f32; 4],
    pub pre_mul: [f32; 4],
    pub cam_xyz: [[f32; 3]; 4],
    pub dng_color_fields: [u32; 2],
    pub illuminant: [u32; 2],
    pub calibration: [[[f32; 4]; 4]; 2],
    pub colormatrix: [[[f32; 3]; 4]; 2],
    pub forwardmatrix: [[[f32; 4]; 3]; 2],
    pub dng_level_fields: u32,
    pub analogbalance: [f32; 4],
    pub asshotneutral: [f32; 4],
    pub baseline_exposure: f32,
    pub raw_bps: u32,
    pub iso_speed: f32,
    pub shutter: f32,
    pub aperture: f32,
    pub focal_len: f32,
    pub timestamp: i64,
    pub make: [u8; 64],
    pub model: [u8; 64],
    /// Of the lens: the name that the EXIF gives it, its maker, the name that the maker's notes
    /// give it, and the focal length in 35 mm film of the EXIF and of the maker's notes.
    pub lens: [u8; 128],
    pub lens_make: [u8; 128],
    pub makernotes_lens: [u8; 128],
    pub focal_35: u32,
    pub makernotes_focal_35: f32,
}

impl Info {
    /// An info of nothing: what the shim fills.
    #[must_use]
    pub fn empty() -> Box<Info> {
        // SAFETY: every field of an `Info` is an integer, a float or an array of them, for each
        // of which all bits zero is a value (0 or 0.0). It is made on the heap at once, since
        // `cblack` alone is 16 KiB.
        unsafe { Box::<Info>::new_zeroed().assume_init() }
    }
}

/// The handle of the shim: a `LibRaw` object and what the shim keeps of it.
#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

extern "C" {
    fn columbina_libraw_new(max_raw_memory_mb: c_uint) -> *mut Opaque;
    fn columbina_libraw_open(raw: *mut Opaque, bytes: *const c_void, size: usize) -> c_int;
    fn columbina_libraw_unpack(raw: *mut Opaque) -> c_int;
    fn columbina_libraw_info(raw: *mut Opaque, out: *mut Info) -> c_int;
    fn columbina_libraw_copy(raw: *mut Opaque, out: *mut u16, count: usize) -> c_int;
    fn columbina_libraw_close(raw: *mut Opaque);
    fn columbina_libraw_info_size() -> usize;
}

/// Whether the shim lays out `struct columbina_libraw_info` in as many bytes as [`Info`] takes.
#[must_use]
pub fn info_laid_out_alike() -> bool {
    // SAFETY: the function takes nothing and gives a number.
    let shim = unsafe { columbina_libraw_info_size() };
    shim == std::mem::size_of::<Info>()
}

/// A `LibRaw` object opened on the bytes of a file, which it owns: they stay where they are
/// until it is closed, as `LibRaw` reads them in place.
pub struct Handle {
    raw: NonNull<Opaque>,
    /// The file, which `LibRaw` reads in place. It is dropped after the object is closed
    /// ([`Drop`] closes it first, and the fields are dropped after).
    bytes: Vec<u8>,
}

impl Handle {
    /// A `LibRaw` object that holds no more than `max_raw_memory_mb` megabytes of samples, opened
    /// on `bytes`; `LibRaw`'s code of why not, or [`NO_HANDLE`]. Nothing is kept of one that
    /// fails: it is closed before this returns.
    pub fn open(bytes: Vec<u8>, max_raw_memory_mb: u32) -> Result<Handle, i32> {
        // SAFETY: the shim makes a handle or gives null, and catches every exception.
        let raw = unsafe { columbina_libraw_new(max_raw_memory_mb) };
        let raw = NonNull::new(raw).ok_or(NO_HANDLE)?;
        let handle = Handle { raw, bytes };
        // SAFETY: the handle is live, and the bytes are owned by it and not moved (a vector's
        // buffer stays where it is when the vector is moved) until it is closed.
        let code = unsafe {
            columbina_libraw_open(
                handle.raw.as_ptr(),
                handle.bytes.as_ptr().cast::<c_void>(),
                handle.bytes.len(),
            )
        };
        if code == 0 {
            Ok(handle)
        } else {
            // Dropped, and so closed.
            Err(code)
        }
    }

    /// Unpack the samples of the file. `LibRaw`'s code of why not.
    pub fn unpack(&mut self) -> Result<(), i32> {
        // SAFETY: the handle is live and used by this thread alone.
        let code = unsafe { columbina_libraw_unpack(self.raw.as_ptr()) };
        if code == 0 {
            Ok(())
        } else {
            Err(code)
        }
    }

    /// What `LibRaw` has read of the file. A code of the shim where it cannot be read.
    pub fn info(&mut self) -> Result<Box<Info>, i32> {
        if !info_laid_out_alike() {
            return Err(LAYOUT);
        }
        let mut info = Info::empty();
        // SAFETY: the handle is live; `info` is a whole `Info`, which the shim writes field for
        // field (`struct columbina_libraw_info` is laid out alike).
        let code = unsafe { columbina_libraw_info(self.raw.as_ptr(), &raw mut *info) };
        if code == 0 {
            Ok(info)
        } else {
            Err(code)
        }
    }

    /// The samples of the visible area of the mosaic that was unpacked, into `out`, which is
    /// to hold `width · height` of them (of the info). A code of the shim where they cannot be.
    pub fn copy(&mut self, out: &mut [u16]) -> Result<(), i32> {
        // SAFETY: the handle is live; the shim writes no more than `out.len()` samples, and
        // refuses a length that is not that of the area.
        let code = unsafe { columbina_libraw_copy(self.raw.as_ptr(), out.as_mut_ptr(), out.len()) };
        if code == 0 {
            Ok(())
        } else {
            Err(code)
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and closed once, here; the bytes are dropped after.
        unsafe { columbina_libraw_close(self.raw.as_ptr()) };
    }
}
