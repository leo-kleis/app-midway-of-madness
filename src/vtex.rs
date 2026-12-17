use image::{ImageBuffer, ImageFormat, Rgba};
use std::io::Cursor;

const RESOURCE_HEADER_MIN_LEN: usize = 16;
const VTEX_FMT_DXT1: u8 = 1;
const VTEX_FMT_DXT5: u8 = 2;
const VTEX_FMT_RGBA8888: u8 = 4;
const VTEX_FMT_BGRA8888: u8 = 28;
// El pixel data es un archivo PNG completo incrustado (lo usan varios Recuerdos del evento)
const VTEX_FMT_PNG_RGBA8888: u8 = 16;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

// Decodifica un recurso Source 2 .vtex_c (formatos DXT1, DXT5, RGBA8888, BGRA8888 y
// PNG_RGBA8888) a bytes PNG.
pub fn decode_vtex_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < RESOURCE_HEADER_MIN_LEN {
        return None;
    }

    let file_header_size = read_u32_le(bytes, 0)? as usize;
    let block_offset_rel = read_u32_le(bytes, 8)? as usize;
    let block_count = read_u32_le(bytes, 12)? as usize;

    let mut data_block_offset: Option<usize> = None;
    let blocks_start = 8usize.checked_add(block_offset_rel)?;

    for i in 0..block_count {
        let entry_pos = blocks_start.checked_add(i.checked_mul(12)?)?;
        let tag = bytes.get(entry_pos..entry_pos + 4)?;
        let rel_off = read_u32_le(bytes, entry_pos + 4)? as usize;
        if tag == b"DATA" {
            data_block_offset = Some(entry_pos.checked_add(4)?.checked_add(rel_off)?);
            break;
        }
    }

    let data_pos = data_block_offset?;
    if bytes.len() < data_pos + 28 || file_header_size >= bytes.len() {
        return None;
    }

    let width = read_u16_le(bytes, data_pos + 20)? as u32;
    let height = read_u16_le(bytes, data_pos + 22)? as u32;
    let format = *bytes.get(data_pos + 26)?;
    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return None;
    }

    let is_ycocg = header_contains_ascii(&bytes[..file_header_size], b"YCoCg");
    let pixel_data = &bytes[file_header_size..];
    if format == VTEX_FMT_PNG_RGBA8888 {
        return extract_embedded_png(pixel_data);
    }
    let mut rgba = match format {
        VTEX_FMT_RGBA8888 => decode_rgba8888(pixel_data, width, height)?,
        VTEX_FMT_BGRA8888 => decode_bgra8888(pixel_data, width, height)?,
        VTEX_FMT_DXT1 => decode_dxt1(pixel_data, width, height)?,
        VTEX_FMT_DXT5 => decode_dxt5(pixel_data, width, height)?,
        _ => return None,
    };

    if format == VTEX_FMT_DXT5 && is_ycocg {
        apply_ycocg_to_rgb(&mut rgba);
    }

    let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(width, height, rgba)?;
    let mut png_out = Cursor::new(Vec::new());
    img.write_to(&mut png_out, ImageFormat::Png).ok()?;
    Some(png_out.into_inner())
}

// Toma el PNG incrustado y lo vuelve a codificar: valida que sea legible y descarta
// cualquier dato extra despues del fin del archivo
fn extract_embedded_png(pixel_data: &[u8]) -> Option<Vec<u8>> {
    let start = pixel_data
        .windows(PNG_SIGNATURE.len())
        .position(|w| w == PNG_SIGNATURE)?;
    let img = image::load_from_memory_with_format(&pixel_data[start..], ImageFormat::Png).ok()?;
    let mut png_out = Cursor::new(Vec::new());
    img.to_rgba8().write_to(&mut png_out, ImageFormat::Png).ok()?;
    Some(png_out.into_inner())
}

fn decode_rgba8888(src: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let needed = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    // Si hay multiples mipmaps, el mip 0 (resolucion completa) esta al final del buffer
    if src.len() < needed {
        return None;
    }
    let slice = &src[src.len() - needed..];
    Some(slice.to_vec())
}

fn decode_bgra8888(src: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let needed = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if src.len() < needed {
        return None;
    }
    let slice = &src[src.len() - needed..];
    let mut out = Vec::with_capacity(needed);
    for px in slice.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Some(out)
}

fn decode_dxt1(src: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let bw = (width as usize).div_ceil(4);
    let bh = (height as usize).div_ceil(4);
    let needed = bw.checked_mul(bh)?.checked_mul(8)?;
    if src.len() < needed {
        return None;
    }
    let slice = &src[src.len() - needed..];
    let mut out = vec![0u8; (width as usize) * (height as usize) * 4];

    for by in 0..bh {
        for bx in 0..bw {
            let block = &slice[(by * bw + bx) * 8..(by * bw + bx + 1) * 8];
            let c0 = u16::from_le_bytes([block[0], block[1]]);
            let c1 = u16::from_le_bytes([block[2], block[3]]);
            let palette = build_rgb565_palette(c0, c1, true);
            let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);

            for py in 0..4 {
                for px in 0..4 {
                    let x = bx * 4 + px;
                    let y = by * 4 + py;
                    if x < width as usize && y < height as usize {
                        let code = ((indices >> (2 * (py * 4 + px))) & 0x03) as usize;
                        let dst = (y * width as usize + x) * 4;
                        out[dst..dst + 4].copy_from_slice(&palette[code]);
                    }
                }
            }
        }
    }

    Some(out)
}

fn decode_dxt5(src: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let bw = (width as usize).div_ceil(4);
    let bh = (height as usize).div_ceil(4);
    let needed = bw.checked_mul(bh)?.checked_mul(16)?;
    if src.len() < needed {
        return None;
    }
    let slice = &src[src.len() - needed..];
    let mut out = vec![0u8; (width as usize) * (height as usize) * 4];

    for by in 0..bh {
        for bx in 0..bw {
            let block = &slice[(by * bw + bx) * 16..(by * bw + bx + 1) * 16];

            // Primeros 8 bytes: bloque de alfa interpolada BC3
            let a0 = block[0];
            let a1 = block[1];
            let alphas = build_dxt5_alpha_palette(a0, a1);
            let alpha_bits: u64 = u64::from(block[2])
                | (u64::from(block[3]) << 8)
                | (u64::from(block[4]) << 16)
                | (u64::from(block[5]) << 24)
                | (u64::from(block[6]) << 32)
                | (u64::from(block[7]) << 40);

            // Siguientes 8 bytes: bloque de color RGB565
            let c0 = u16::from_le_bytes([block[8], block[9]]);
            let c1 = u16::from_le_bytes([block[10], block[11]]);
            let palette = build_rgb565_palette(c0, c1, false);
            let color_bits = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);

            for py in 0..4 {
                for px in 0..4 {
                    let x = bx * 4 + px;
                    let y = by * 4 + py;
                    if x < width as usize && y < height as usize {
                        let bit_idx = py * 4 + px;
                        let c_code = ((color_bits >> (2 * bit_idx)) & 0x03) as usize;
                        let a_code = ((alpha_bits >> (3 * bit_idx)) & 0x07) as usize;
                        let dst = (y * width as usize + x) * 4;
                        out[dst] = palette[c_code][0];
                        out[dst + 1] = palette[c_code][1];
                        out[dst + 2] = palette[c_code][2];
                        out[dst + 3] = alphas[a_code];
                    }
                }
            }
        }
    }

    Some(out)
}

fn build_rgb565_palette(c0: u16, c1: u16, allow_transparent: bool) -> [[u8; 4]; 4] {
    let [r0, g0, b0] = unpack_rgb565(c0);
    let [r1, g1, b1] = unpack_rgb565(c1);

    if !allow_transparent || c0 > c1 {
        let r2 = ((2 * u16::from(r0) + u16::from(r1)) / 3) as u8;
        let g2 = ((2 * u16::from(g0) + u16::from(g1)) / 3) as u8;
        let b2 = ((2 * u16::from(b0) + u16::from(b1)) / 3) as u8;
        let r3 = ((u16::from(r0) + 2 * u16::from(r1)) / 3) as u8;
        let g3 = ((u16::from(g0) + 2 * u16::from(g1)) / 3) as u8;
        let b3 = ((u16::from(b0) + 2 * u16::from(b1)) / 3) as u8;
        [
            [r0, g0, b0, 255],
            [r1, g1, b1, 255],
            [r2, g2, b2, 255],
            [r3, g3, b3, 255],
        ]
    } else {
        let r2 = ((u16::from(r0) + u16::from(r1)) / 2) as u8;
        let g2 = ((u16::from(g0) + u16::from(g1)) / 2) as u8;
        let b2 = ((u16::from(b0) + u16::from(b1)) / 2) as u8;
        [
            [r0, g0, b0, 255],
            [r1, g1, b1, 255],
            [r2, g2, b2, 255],
            [0, 0, 0, 0],
        ]
    }
}

fn build_dxt5_alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
    let mut p = [0u8; 8];
    p[0] = a0;
    p[1] = a1;
    let a0f = u16::from(a0);
    let a1f = u16::from(a1);
    if a0 > a1 {
        p[2] = ((6 * a0f + a1f) / 7) as u8;
        p[3] = ((5 * a0f + 2 * a1f) / 7) as u8;
        p[4] = ((4 * a0f + 3 * a1f) / 7) as u8;
        p[5] = ((3 * a0f + 4 * a1f) / 7) as u8;
        p[6] = ((2 * a0f + 5 * a1f) / 7) as u8;
        p[7] = ((a0f + 6 * a1f) / 7) as u8;
    } else {
        p[2] = ((4 * a0f + a1f) / 5) as u8;
        p[3] = ((3 * a0f + 2 * a1f) / 5) as u8;
        p[4] = ((2 * a0f + 3 * a1f) / 5) as u8;
        p[5] = ((a0f + 4 * a1f) / 5) as u8;
        p[6] = 0;
        p[7] = 255;
    }
    p
}

fn unpack_rgb565(c: u16) -> [u8; 3] {
    let r5 = ((c >> 11) & 0x1F) as u8;
    let g6 = ((c >> 5) & 0x3F) as u8;
    let b5 = (c & 0x1F) as u8;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

fn header_contains_ascii(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

// Reversion de YCoCg-DXT5 (Co=R, Cg=G, Scale=B>>3 + 1, Y=A) usada por Source 2
fn apply_ycocg_to_rgb(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let r = i32::from(px[0]);
        let g = i32::from(px[1]);
        let b = i32::from(px[2]);
        let y = i32::from(px[3]);

        let scale = (b >> 3) + 1;
        let co = (r - 128) / scale;
        let cg = (g - 128) / scale;

        px[0] = (y + co - cg).clamp(0, 255) as u8;
        px[1] = (y + cg).clamp(0, 255) as u8;
        px[2] = (y - co - cg).clamp(0, 255) as u8;
        px[3] = 255;
    }
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
