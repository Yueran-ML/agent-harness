//! HEIF (HEIC) and AVIF, read with libav: the picture that the file shows, which libav gives as
//! a stream, or, where the file cuts it into tiles (a grid, as phones write it), as a group of
//! streams whose pictures are put together here (libav 7.1 and later).

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use ff::format::stream::Disposition;
use ff::media::Type;
use ffmpeg_next as ff;

use super::{Channels, Codes, Format, Orientation, Pixels, Samples, Still, MOST_BYTES};
use crate::ffi::{self, ColorCodes, TileGrid};
use crate::{native, probe, MediaError, NativePicture, YuvMatrix};

/// A picture of a tile to be decoded: where it lies on the canvas (a grid may put one picture in
/// more than one place), a decoder not open yet, what its stream says of its colours and its
/// bits, and its packets.
struct Tile {
    places: Vec<(u32, u32)>,
    context: ff::codec::Context,
    said: ColorCodes,
    bits: u8,
    packets: Vec<ff::Packet>,
}

/// Read the picture of a file of HEIF or AVIF (see [`super::decode`]).
pub(super) fn decode(path: &Path, format: Format) -> Result<Still, MediaError> {
    let mut input = probe::open(path)?;
    let grid = plan(&input)?;
    let [left, top, width, height] = grid.shown;
    if width == 0 || height == 0 {
        return Err(MediaError::Unsupported("its picture has no size".into()));
    }
    if u64::from(left) + u64::from(width) > u64::from(grid.canvas.0)
        || u64::from(top) + u64::from(height) > u64::from(grid.canvas.1)
    {
        return Err(MediaError::Decode(
            "its grid shows more than its canvas holds".into(),
        ));
    }
    let bytes = u64::from(width) * u64::from(height) * 3 * 2;
    if bytes > MOST_BYTES {
        return Err(MediaError::Unsupported(format!(
            "its picture of {width}×{height} is larger than a still may be"
        )));
    }
    let tiles = read_tiles(&mut input, &grid)?;
    let (rgb, codes, bits) = put_together(tiles, &grid)?;
    let orientation = grid
        .attached
        .matrix
        .as_ref()
        .and_then(Orientation::of_display_matrix)
        .unwrap_or_default();
    let said = |code: i32| {
        u8::try_from(code)
            .ok()
            .filter(|code| ![0, 2].contains(code))
    };
    let codes = match (said(codes.primaries), said(codes.transfer)) {
        (None, None) => None,
        (primaries, transfer) => Some(Codes {
            primaries: primaries.unwrap_or(2),
            transfer: transfer.unwrap_or(2),
        }),
    };
    Ok(Still {
        format,
        pixels: Pixels {
            width,
            height,
            channels: Channels::Rgb,
            samples: Samples::U16(rgb),
        },
        bits,
        orientation,
        icc: grid.attached.icc,
        codes,
        exif: grid.attached.exif.or_else(|| exif_of_container(path)),
    })
}

/// The EXIF of a file of HEIF or AVIF, where libav gives none: its item of EXIF, as `kamadak-exif`
/// finds it.
fn exif_of_container(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(file))
        .ok()?;
    Some(exif.buf().to_vec())
}

/// The pictures of the tiles of a grid, each with the packets of its stream, which are read
/// whole.
fn read_tiles(
    input: &mut ff::format::context::Input,
    grid: &TileGrid,
) -> Result<Vec<Tile>, MediaError> {
    let mut tiles: Vec<(usize, Tile)> = Vec::new();
    for &(index, x, y) in &grid.tiles {
        if let Some((_, tile)) = tiles.iter_mut().find(|(stream, _)| *stream == index) {
            tile.places.push((x, y));
            continue;
        }
        let stream = input
            .stream(index)
            .filter(|stream| stream.parameters().medium() == Type::Video)
            .ok_or_else(|| MediaError::Decode(format!("a tile of no picture, {index}")))?;
        let parameters = ffi::parameters(&stream);
        let bits = ffi::depth_of_number(parameters.format)
            .or_else(|| u8::try_from(parameters.bits_per_raw_sample).ok())
            .filter(|&bits| bits > 0)
            .unwrap_or(8);
        let codec = stream.parameters().id();
        if ff::decoder::find(codec).is_none() {
            return Err(MediaError::Unsupported(format!(
                "this build of libav cannot decode {}",
                codec.name()
            )));
        }
        let context = ff::codec::Context::from_parameters(stream.parameters())
            .map_err(|error| MediaError::Open(error.to_string()))?;
        tiles.push((
            index,
            Tile {
                places: vec![(x, y)],
                context,
                said: ffi::stream_colors(&stream),
                bits,
                packets: Vec::new(),
            },
        ));
    }
    let wanted: Vec<usize> = tiles.iter().map(|(index, _)| *index).collect();
    ffi::discard_all_but(input, &wanted);
    loop {
        let mut packet = ff::Packet::empty();
        match packet.read(input) {
            Ok(()) => {
                if let Some((_, tile)) = tiles
                    .iter_mut()
                    .find(|(index, _)| *index == packet.stream())
                {
                    tile.packets.push(packet);
                }
            }
            Err(ff::Error::Eof) => break,
            Err(error) => return Err(MediaError::Read(error.to_string())),
        }
    }
    if let Some(empty) = tiles.iter().position(|(_, tile)| tile.packets.is_empty()) {
        return Err(MediaError::Decode(format!(
            "tile {empty} of its picture has no data"
        )));
    }
    Ok(tiles.into_iter().map(|(_, tile)| tile).collect())
}

/// What is shown of a file: the grid of tiles that is its picture, or, where it is no grid, its
/// picture as a grid of one tile.
pub(super) fn plan(input: &ff::format::context::Input) -> Result<TileGrid, MediaError> {
    let grids = ffi::tile_grids(input);
    if let Some(grid) = grids
        .iter()
        .find(|grid| grid.default)
        .or_else(|| grids.first())
    {
        if grid.tiles.is_empty() {
            return Err(MediaError::Decode("its grid has no tiles".into()));
        }
        return Ok(grid.clone());
    }
    // The primary item, which libav marks as the default stream; else the best picture.
    let picture = |stream: &ff::format::stream::Stream| {
        stream.parameters().medium() == Type::Video
            && !stream.disposition().contains(Disposition::ATTACHED_PIC)
    };
    let index = match input
        .streams()
        .find(|stream| picture(stream) && stream.disposition().contains(Disposition::DEFAULT))
    {
        Some(stream) => stream.index(),
        None => probe::video_stream(input)?.ok_or(MediaError::NoVideo)?,
    };
    let stream = input.stream(index).ok_or(MediaError::NoVideo)?;
    let parameters = ffi::parameters(&stream);
    let (Ok(width), Ok(height)) = (
        u32::try_from(parameters.width),
        u32::try_from(parameters.height),
    ) else {
        return Err(MediaError::Unsupported("its picture has no size".into()));
    };
    Ok(TileGrid {
        default: true,
        canvas: (width, height),
        shown: [0, 0, width, height],
        background: [0, 0, 0, 255],
        tiles: vec![(index, 0, 0)],
        attached: ffi::stream_attached(&stream),
    })
}

/// Decode the tiles, on as many threads as there are processors (up to one a tile), and put
/// them on the canvas: R'G'B' of words, of what of the canvas is shown. Gives the pixels, what
/// the first tile says of its colours, and the most bits of a tile.
fn put_together(
    tiles: Vec<Tile>,
    grid: &TileGrid,
) -> Result<(Vec<u16>, ColorCodes, u8), MediaError> {
    let [left, top, width, height] = grid.shown;
    let (width, height) = (width as usize, height as usize);
    let background = grid.background.map(|byte| u16::from(byte) * 257);
    let mut canvas = Vec::with_capacity(width * height * 3);
    for _ in 0..width * height {
        canvas.extend_from_slice(&background[..3]);
    }
    let bits = tiles.iter().map(|tile| tile.bits).max().unwrap_or(8);
    let count = tiles.len();
    let queue: Vec<Mutex<Option<Tile>>> = tiles
        .into_iter()
        .map(|tile| Mutex::new(Some(tile)))
        .collect();
    let next = AtomicUsize::new(0);
    let canvas = Mutex::new(canvas);
    let first_codes = Mutex::new(None);
    let failed = Mutex::new(None);
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(count);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= count {
                    return;
                }
                let Some(tile) = queue[at].lock().ok().and_then(|mut tile| tile.take()) else {
                    return;
                };
                let places = tile.places.clone();
                match decode_tile(tile) {
                    Ok((picture, codes)) => {
                        if at == 0 {
                            if let Ok(mut first) = first_codes.lock() {
                                *first = Some(codes);
                            }
                        }
                        let rgb = super::ycc::rgb16(&picture);
                        if let Ok(mut canvas) = canvas.lock() {
                            for &place in &places {
                                paste(
                                    &mut canvas,
                                    (grid.shown[2], grid.shown[3]),
                                    (left, top),
                                    &rgb,
                                    (picture.width, picture.height),
                                    place,
                                );
                            }
                        }
                    }
                    Err(error) => {
                        if let Ok(mut failed) = failed.lock() {
                            if failed.is_none() {
                                *failed = Some(error);
                            }
                        }
                        next.store(count, Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    if let Some(error) = failed.into_inner().ok().flatten() {
        return Err(error);
    }
    let codes = first_codes
        .into_inner()
        .ok()
        .flatten()
        .unwrap_or(ColorCodes::UNSAID);
    let canvas = canvas
        .into_inner()
        .map_err(|_| MediaError::Decode("a tile could not be put on the canvas".into()))?;
    Ok((canvas, codes, bits))
}

/// Put the R'G'B' of a tile of `tile` pixels, whose top left corner lies at `at` of the canvas,
/// into what is shown of the canvas: `size` pixels from `origin` of it. What of the tile lies
/// beyond what is shown is left out.
fn paste(
    shown: &mut [u16],
    size: (u32, u32),
    origin: (u32, u32),
    rgb: &[u16],
    tile: (u32, u32),
    at: (u32, u32),
) {
    let span = |at: u32, length: u32, origin: u32, size: u32| {
        let first = u64::from(at).max(u64::from(origin));
        let end = (u64::from(at) + u64::from(length)).min(u64::from(origin) + u64::from(size));
        (first, end)
    };
    let (left, right) = span(at.0, tile.0, origin.0, size.0);
    let (top, bottom) = span(at.1, tile.1, origin.1, size.1);
    if left >= right {
        return;
    }
    let index = |value: u64| usize::try_from(value).unwrap_or(usize::MAX);
    let columns = index((right - left) * 3);
    for y in top..bottom {
        let from = index(((y - u64::from(at.1)) * u64::from(tile.0) + left - u64::from(at.0)) * 3);
        let to =
            index(((y - u64::from(origin.1)) * u64::from(size.0) + left - u64::from(origin.0)) * 3);
        shown[to..to + columns].copy_from_slice(&rgb[from..from + columns]);
    }
}

/// Decode the one picture of a tile, in its own sampling: what its stream says of its colours
/// before what the picture says. A matrix that neither says is BT.601, as MIAF and `libheif` take
/// it, whatever the size of the tile.
fn decode_tile(tile: Tile) -> Result<(NativePicture, ColorCodes), MediaError> {
    let failed = |error: ff::Error| MediaError::Decode(error.to_string());
    let mut context = tile.context;
    ffi::set_threads(&mut context, 1, false);
    let mut decoder = context.decoder().video().map_err(failed)?;
    let mut frame = ff::frame::Video::empty();
    let mut got = false;
    for packet in &tile.packets {
        decoder.send_packet(packet).map_err(failed)?;
        if decoder.receive_frame(&mut frame).is_ok() {
            got = true;
            break;
        }
    }
    if !got {
        decoder.send_eof().map_err(failed)?;
        decoder
            .receive_frame(&mut frame)
            .map_err(|error| MediaError::Decode(format!("a tile has no picture: {error}")))?;
    }
    let codes = tile.said.before(ffi::frame_colors(&frame));
    let mut picture = NativePicture::default();
    native::fill(&mut None, &frame, tile.bits, 0, codes, &mut picture)?;
    if codes.matrix == 2 && !picture.format.is_rgb() {
        picture.matrix = YuvMatrix::Bt601;
    }
    Ok((picture, codes))
}
