//! Full-resolution straight RGBA for clipboard and sync. The preview renderer
//! uses ZSUI's scaled premultiplied frames and never writes them back here.
use std::io::Cursor;

pub(crate) fn decode(
    bytes: &[u8],
    max_side: usize,
    max_pixels: usize,
) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = (reader.info().width, reader.info().height);
    let pixels = (w as usize).checked_mul(h as usize)?;
    if w as usize > max_side || h as usize > max_side || pixels > max_pixels {
        return None;
    }
    let len = pixels.checked_mul(4)?;
    let required = reader.output_buffer_size()?;
    if required > len {
        return None;
    }
    let mut rgba = vec![0; len];
    let frame = reader.next_frame(&mut rgba).ok()?;
    let channels = frame.color_type.samples();
    if (frame.width, frame.height) != (w, h) || frame.buffer_size() != pixels * channels {
        return None;
    }
    // Expand from the end so unread input is never overwritten. RGBA is
    // already in the requested format and can be returned without a copy.
    if channels != 4 {
        for pixel in (0..pixels).rev() {
            let src = pixel * channels;
            let v = rgba[src];
            let color = match channels {
                1 => [v, v, v, 255],
                2 => [v, v, v, rgba[src + 1]],
                3 => [v, rgba[src + 1], rgba[src + 2], 255],
                _ => return None,
            };
            rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&color);
        }
    }
    Some((rgba, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_channels_without_losing_color_under_alpha_and_honors_bounds() {
        use png::ColorType::*;
        for (kind, input, expected) in [
            (Grayscale, vec![11, 22], [11, 11, 11, 255, 22, 22, 22, 255]),
            (GrayscaleAlpha, vec![1, 2, 3, 4], [1, 1, 1, 2, 3, 3, 3, 4]),
            (Rgb, vec![1, 2, 3, 4, 5, 6], [1, 2, 3, 255, 4, 5, 6, 255]),
            (Rgba, vec![1, 2, 3, 0, 4, 5, 6, 7], [1, 2, 3, 0, 4, 5, 6, 7]),
        ] {
            let mut png = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut png, 2, 1);
                encoder.set_color(kind);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&input)
                    .unwrap();
            }
            assert_eq!(decode(&png, 2, 2).unwrap().0, expected);
            assert!(decode(&png, 1, 2).is_none());
            assert!(decode(&png, 2, 1).is_none());
        }
    }
}
