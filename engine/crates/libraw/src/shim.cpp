// A thin C interface over LibRaw 0.22.3, for the Rust crate clavilux-libraw (src/ffi.rs).
//
// This file is the engine's own (MIT), and holds no part of LibRaw: it includes LibRaw's headers
// and calls LibRaw only through its C interface (the libraw_* functions of libraw/libraw.h),
// reading the structure that libraw_init gives as a program in C reads it.
//
// LibRaw's C interface lets the exceptions of C++ through: only libraw_init catches one
// (std::bad_alloc). LibRaw's open_buffer and unpack catch what LibRaw throws, but not every
// exception there is (`...`), and nothing else of the interface catches anything. So every
// function here catches every exception, and gives a code in its place: no exception of C++
// ever reaches Rust.
//
// A handle is one LibRaw object and what the shim keeps of it (how many errors in its data
// LibRaw told of). LibRaw is not safe to share between threads, and a handle is used by one
// thread from its creation to its end: the Rust side holds it in a type that cannot be sent.

#include "libraw/libraw.h"

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <new>

namespace
{
// An exception that LibRaw did not catch itself, caught here.
const int CAUGHT = -200001;
// A call given what it cannot take: a null handle, or a buffer of the wrong size.
const int REFUSED = -200002;
// No mosaic of one sample a site was unpacked (the picture is of three or four colours a pixel,
// or of floats), or none at all yet.
const int NO_MOSAIC = -200003;
// The visible area is not within the samples that were unpacked.
const int OUTSIDE = -200004;
// (-200005, LAYOUT, is the Rust side's: the struct below is not laid out as its `Info`.)

struct Handle
{
    libraw_data_t * data;
    // How many times LibRaw told of an error in the data of the file as it read it.
    int data_errors;
};

// LibRaw's callback of an error in the data: counted, and nothing printed.
void counted(void * handle, const char *, const INT64)
{
    if (handle)
        static_cast<Handle *>(handle)->data_errors += 1;
}

void copy_text(char * into, std::size_t size, const char * from)
{
    if (size == 0)
        return;
    std::memset(into, 0, size);
    if (from)
        std::strncpy(into, from, size - 1);
}

// Whether any of `count` floats is other than `nothing`.
bool any_but(const float * values, std::size_t count, float nothing)
{
    for (std::size_t at = 0; at < count; at++)
        if (values[at] != nothing)
            return true;
    return false;
}

// What LibRaw parsed of the colour of a DNG, as the marks of LibRaw_dng_fields_mark. LibRaw 0.22
// marks it only in the copies that it keeps of each IFD, which its C interface does not show:
// the copies in libraw_data_t that it fills from them keep parsedfields at 0. So the marks are
// told by the values, against what LibRaw leaves where nothing was parsed (recycle(): all zero,
// but the illuminants LIBRAW_WBI_None), together with any that LibRaw marks itself.
unsigned color_fields(const libraw_dng_color_t & dng)
{
    unsigned marks = dng.parsedfields;
    if (any_but(&dng.colormatrix[0][0], 4 * 3, 0.0f))
        marks |= LIBRAW_DNGFM_COLORMATRIX;
    if (any_but(&dng.calibration[0][0], 4 * 4, 0.0f))
        marks |= LIBRAW_DNGFM_CALIBRATION;
    if (any_but(&dng.forwardmatrix[0][0], 3 * 4, 0.0f))
        marks |= LIBRAW_DNGFM_FORWARDMATRIX;
    if (dng.illuminant != LIBRAW_WBI_None)
        marks |= LIBRAW_DNGFM_ILLUMINANT;
    return marks;
}

// The same of its levels: where nothing was parsed, the analog balance is 1, the neutral as shot
// 0 and the baseline exposure -999.
unsigned level_fields(const libraw_dng_levels_t & levels)
{
    unsigned marks = levels.parsedfields;
    if (any_but(levels.analogbalance, 4, 1.0f))
        marks |= LIBRAW_DNGFM_ANALOGBALANCE;
    if (any_but(levels.asshotneutral, 4, 0.0f))
        marks |= LIBRAW_DNGFM_ASSHOTNEUTRAL;
    if (levels.baseline_exposure != -999.0f)
        marks |= LIBRAW_DNGFM_BASELINEEXPOSURE;
    return marks;
}
} // namespace

extern "C"
{
    // What the Rust side reads of a file, copied out of LibRaw's structure: see src/ffi.rs,
    // whose `Info` is this field for field.
    struct clavilux_libraw_info
    {
        uint32_t raw_width;
        uint32_t raw_height;
        uint32_t raw_pitch;
        uint32_t width;
        uint32_t height;
        uint32_t top_margin;
        uint32_t left_margin;
        uint32_t crop_left;
        uint32_t crop_top;
        uint32_t crop_width;
        uint32_t crop_height;
        int32_t flip;
        uint32_t filters;
        int32_t colors;
        uint32_t is_foveon;
        uint32_t dng_version;
        uint32_t raw_count;
        // The colour of each site of the first eight rows and two columns of the visible area,
        // as LibRaw's COLOR says it (an index into cdesc).
        int32_t pattern[8][2];
        // Of an X-Trans sensor (filters 9), the colour of each site of the first six rows and
        // six columns of the visible area, as LibRaw's COLOR says it (its xtrans, which it keeps
        // from the first site of the visible area); -1 of any other.
        int32_t xtrans[6][6];
        char cdesc[8];
        uint32_t has_mosaic;
        uint32_t has_other;
        uint32_t data_errors;
        uint32_t decoder_flags;
        char decoder[64];
        uint32_t black;
        uint32_t maximum;
        uint32_t cblack[LIBRAW_CBLACK_SIZE];
        float cam_mul[4];
        float pre_mul[4];
        float cam_xyz[4][3];
        uint32_t dng_color_fields[2];
        uint32_t illuminant[2];
        float calibration[2][4][4];
        float colormatrix[2][4][3];
        float forwardmatrix[2][3][4];
        uint32_t dng_level_fields;
        float analogbalance[4];
        float asshotneutral[4];
        float baseline_exposure;
        uint32_t raw_bps;
        float iso_speed;
        float shutter;
        float aperture;
        float focal_len;
        int64_t timestamp;
        char make[64];
        char model[64];
        // Of the lens (imgdata.lens), appended last: the name that the EXIF gives it (Lens, of
        // LensModel), its maker (LensMake), the name that the maker's notes give it
        // (makernotes.Lens), and the focal length in 35 mm film of the EXIF
        // (FocalLengthIn35mmFormat, of FocalLengthIn35mmFilm) and of the maker's notes.
        char lens[128];
        char lens_make[128];
        char makernotes_lens[128];
        uint32_t focal_35;
        float makernotes_focal_35;
    };

    // A new handle, whose LibRaw refuses to hold more than `max_raw_memory_mb` megabytes of
    // samples; null where it cannot be made.
    void * clavilux_libraw_new(unsigned max_raw_memory_mb)
    {
        Handle * handle = nullptr;
        try
        {
            handle = new (std::nothrow) Handle();
            if (!handle)
                return nullptr;
            handle->data = libraw_init(LIBRAW_OPTIONS_NO_DATAERR_CALLBACK);
            if (!handle->data)
            {
                delete handle;
                return nullptr;
            }
            handle->data_errors = 0;
            handle->data->rawparams.max_raw_memory_mb = max_raw_memory_mb;
            libraw_set_dataerror_handler(handle->data, counted, handle);
            return handle;
        }
        catch (...)
        {
            if (handle)
            {
                if (handle->data)
                    libraw_close(handle->data);
                delete handle;
            }
            return nullptr;
        }
    }

    // Open a file that is in memory: `bytes` must stay as they are until the handle is closed.
    // 0, or LibRaw's code of why not.
    int clavilux_libraw_open(void * raw, const void * bytes, size_t size)
    {
        Handle * handle = static_cast<Handle *>(raw);
        if (!handle || !handle->data || !bytes)
            return REFUSED;
        try
        {
            return libraw_open_buffer(handle->data, bytes, size);
        }
        catch (...)
        {
            return CAUGHT;
        }
    }

    // Unpack the samples of the file that is open. 0, or LibRaw's code of why not.
    int clavilux_libraw_unpack(void * raw)
    {
        Handle * handle = static_cast<Handle *>(raw);
        if (!handle || !handle->data)
            return REFUSED;
        try
        {
            return libraw_unpack(handle->data);
        }
        catch (...)
        {
            return CAUGHT;
        }
    }

    // What LibRaw has read of the file that is open, into `out`. 0, or a code.
    int clavilux_libraw_info(void * raw, clavilux_libraw_info * out)
    {
        Handle * handle = static_cast<Handle *>(raw);
        if (!handle || !handle->data || !out)
            return REFUSED;
        try
        {
            std::memset(out, 0, sizeof(*out));
            const libraw_data_t * data = handle->data;
            const libraw_image_sizes_t & sizes = data->sizes;
            const libraw_iparams_t & idata = data->idata;
            const libraw_colordata_t & color = data->color;
            out->raw_width = sizes.raw_width;
            out->raw_height = sizes.raw_height;
            out->raw_pitch = sizes.raw_pitch;
            out->width = sizes.width;
            out->height = sizes.height;
            out->top_margin = sizes.top_margin;
            out->left_margin = sizes.left_margin;
            out->crop_left = sizes.raw_inset_crops[0].cleft;
            out->crop_top = sizes.raw_inset_crops[0].ctop;
            out->crop_width = sizes.raw_inset_crops[0].cwidth;
            out->crop_height = sizes.raw_inset_crops[0].cheight;
            out->flip = sizes.flip;
            out->filters = idata.filters;
            out->colors = idata.colors;
            out->is_foveon = idata.is_foveon;
            out->dng_version = idata.dng_version;
            out->raw_count = idata.raw_count;
            if (idata.filters > 1000)
                for (int row = 0; row < 8; row++)
                    for (int col = 0; col < 2; col++)
                        out->pattern[row][col] = libraw_COLOR(handle->data, row, col);
            else
                for (int row = 0; row < 8; row++)
                    for (int col = 0; col < 2; col++)
                        out->pattern[row][col] = -1;
            for (int row = 0; row < 6; row++)
                for (int col = 0; col < 6; col++)
                    out->xtrans[row][col] =
                        idata.filters == 9 ? libraw_COLOR(handle->data, row, col) : -1;
            copy_text(out->cdesc, sizeof(out->cdesc), idata.cdesc);
            out->has_mosaic = data->rawdata.raw_image != nullptr ? 1 : 0;
            out->has_other = (data->rawdata.color3_image != nullptr ||
                              data->rawdata.color4_image != nullptr ||
                              data->rawdata.float_image != nullptr ||
                              data->rawdata.float3_image != nullptr ||
                              data->rawdata.float4_image != nullptr)
                                 ? 1
                                 : 0;
            out->data_errors = handle->data_errors > 0 ? uint32_t(handle->data_errors) : 0;
            libraw_decoder_info_t decoder;
            std::memset(&decoder, 0, sizeof(decoder));
            if (libraw_get_decoder_info(handle->data, &decoder) == LIBRAW_SUCCESS)
            {
                out->decoder_flags = decoder.decoder_flags;
                copy_text(out->decoder, sizeof(out->decoder), decoder.decoder_name);
            }
            out->black = color.black;
            out->maximum = color.maximum;
    // Keep the sensor's upper linear bound in the same code space as the
    // unprocessed mosaic. data_maximum is normally zero until raw2image.
    bool linear = false;
    for (unsigned channel = 0; channel < 4; ++channel)
    {
        const unsigned limit = color.linear_max[channel];
        if (limit > color.black && limit <= color.maximum)
        {
            if (limit < out->maximum) out->maximum = limit;
            linear = true;
        }
    }
    if (!linear && color.data_maximum > color.maximum * 0.75 &&
        color.data_maximum < color.maximum && color.data_maximum > color.black)
        out->maximum = color.data_maximum;
            std::memcpy(out->cblack, color.cblack, sizeof(out->cblack));
            std::memcpy(out->cam_mul, color.cam_mul, sizeof(out->cam_mul));
            std::memcpy(out->pre_mul, color.pre_mul, sizeof(out->pre_mul));
            std::memcpy(out->cam_xyz, color.cam_xyz, sizeof(out->cam_xyz));
            for (int which = 0; which < 2; which++)
            {
                const libraw_dng_color_t & dng = color.dng_color[which];
                out->dng_color_fields[which] = color_fields(dng);
                out->illuminant[which] = dng.illuminant;
                std::memcpy(out->calibration[which], dng.calibration,
                            sizeof(out->calibration[which]));
                std::memcpy(out->colormatrix[which], dng.colormatrix,
                            sizeof(out->colormatrix[which]));
                std::memcpy(out->forwardmatrix[which], dng.forwardmatrix,
                            sizeof(out->forwardmatrix[which]));
            }
            const libraw_dng_levels_t & levels = color.dng_levels;
            out->dng_level_fields = level_fields(levels);
            std::memcpy(out->analogbalance, levels.analogbalance, sizeof(out->analogbalance));
            std::memcpy(out->asshotneutral, levels.asshotneutral, sizeof(out->asshotneutral));
            out->baseline_exposure = levels.baseline_exposure;
            out->raw_bps = color.raw_bps;
            out->iso_speed = data->other.iso_speed;
            out->shutter = data->other.shutter;
            out->aperture = data->other.aperture;
            out->focal_len = data->other.focal_len;
            out->timestamp = int64_t(data->other.timestamp);
            copy_text(out->make, sizeof(out->make), idata.make);
            copy_text(out->model, sizeof(out->model), idata.model);
            const libraw_lensinfo_t & lens = data->lens;
            copy_text(out->lens, sizeof(out->lens), lens.Lens);
            copy_text(out->lens_make, sizeof(out->lens_make), lens.LensMake);
            copy_text(out->makernotes_lens, sizeof(out->makernotes_lens), lens.makernotes.Lens);
            out->focal_35 = lens.FocalLengthIn35mmFormat;
            out->makernotes_focal_35 = lens.makernotes.FocalLengthIn35mmFormat;
            return 0;
        }
        catch (...)
        {
            return CAUGHT;
        }
    }

    // The samples of the visible area of the mosaic that was unpacked, row after row, into
    // `out`, which holds `count` of them: `width · height` (of the info). 0, or a code.
    int clavilux_libraw_copy(void * raw, uint16_t * out, size_t count)
    {
        Handle * handle = static_cast<Handle *>(raw);
        if (!handle || !handle->data || !out)
            return REFUSED;
        try
        {
            const libraw_data_t * data = handle->data;
            const libraw_image_sizes_t & sizes = data->sizes;
            const uint16_t * samples = data->rawdata.raw_image;
            if (!samples)
                return NO_MOSAIC;
            const size_t width = sizes.width;
            const size_t height = sizes.height;
            const size_t left = sizes.left_margin;
            const size_t top = sizes.top_margin;
            const size_t pitch = sizes.raw_pitch / 2;
            if (width == 0 || height == 0 || count != width * height)
                return REFUSED;
            if (left + width > sizes.raw_width || top + height > sizes.raw_height ||
                pitch < sizes.raw_width)
                return OUTSIDE;
            for (size_t row = 0; row < height; row++)
                std::memcpy(out + row * width, samples + (top + row) * pitch + left,
                            width * sizeof(uint16_t));
            return 0;
        }
        catch (...)
        {
            return CAUGHT;
        }
    }

    // The size of `struct clavilux_libraw_info` as this compiler lays it out, which the Rust
    // side holds its `Info` to before it lets anything be written into one.
    size_t clavilux_libraw_info_size()
    {
        // `struct`: the function of the same name hides the name of the type.
        return sizeof(struct clavilux_libraw_info);
    }

    // Close a handle and free all that it holds. Nothing of a null handle.
    void clavilux_libraw_close(void * raw)
    {
        Handle * handle = static_cast<Handle *>(raw);
        if (!handle)
            return;
        try
        {
            if (handle->data)
                libraw_close(handle->data);
        }
        catch (...)
        {
        }
        delete handle;
    }
}
