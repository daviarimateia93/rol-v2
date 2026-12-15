//! An image read back from the GPU, and a BMP writer for it.
//!
//! BMP is the simplest image file there is: a fixed 54-byte header followed by
//! the raw pixels, so writing it needs no dependency. It stores 24-bit BGR pixels,
//! bottom row first, each row padded to a multiple of 4 bytes.

/// RGBA pixels, 8 bits per channel, sRGB-encoded (what the screen shows), top row
/// first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Bytes before the pixels: the file header (14) and the BITMAPINFOHEADER (40).
pub const BMP_HEADER_SIZE: usize = 54;

impl Image {
    /// The pixel at column `x`, row `y` (from the top).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * self.width + x) * 4) as usize;
        let mut pixel = [0; 4];
        pixel.copy_from_slice(&self.rgba[start..start + 4]);
        pixel
    }

    /// The image as a BMP file.
    pub fn to_bmp(&self) -> Vec<u8> {
        let row_size = bmp_row_size(self.width);
        let pixel_bytes = row_size * self.height as usize;
        let file_size = BMP_HEADER_SIZE + pixel_bytes;

        let mut bmp = Vec::with_capacity(file_size);
        // file header
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]); // reserved
        bmp.extend_from_slice(&(BMP_HEADER_SIZE as u32).to_le_bytes()); // where pixels start
        // BITMAPINFOHEADER
        bmp.extend_from_slice(&40_u32.to_le_bytes()); // size of this header
        bmp.extend_from_slice(&(self.width as i32).to_le_bytes());
        // positive height = rows stored bottom to top
        bmp.extend_from_slice(&(self.height as i32).to_le_bytes());
        bmp.extend_from_slice(&1_u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24_u16.to_le_bytes()); // bits per pixel
        bmp.extend_from_slice(&0_u32.to_le_bytes()); // no compression
        bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&2835_i32.to_le_bytes()); // 72 dpi, horizontal
        bmp.extend_from_slice(&2835_i32.to_le_bytes()); // vertical
        bmp.extend_from_slice(&0_u32.to_le_bytes()); // palette colors
        bmp.extend_from_slice(&0_u32.to_le_bytes()); // important colors

        let padding = row_size - self.width as usize * 3;
        for y in (0..self.height).rev() {
            for x in 0..self.width {
                let [r, g, b, _] = self.pixel(x, y);
                bmp.extend_from_slice(&[b, g, r]);
            }
            bmp.extend(std::iter::repeat_n(0, padding));
        }
        bmp
    }
}

/// Bytes per BMP row: 3 per pixel, padded to a multiple of 4.
fn bmp_row_size(width: u32) -> usize {
    (width as usize * 3).next_multiple_of(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
    }

    fn read_u16(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(bytes[at..at + 2].try_into().expect("2 bytes"))
    }

    /// A 3 x 2 image: red, green, blue on top; white, black, gray below.
    fn sample() -> Image {
        Image {
            width: 3,
            height: 2,
            rgba: [
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255, 255, 255, 255],
                [0, 0, 0, 255],
                [128, 128, 128, 255],
            ]
            .concat(),
        }
    }

    #[test]
    fn bmp_header_is_valid() {
        let bmp = sample().to_bmp();
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(read_u32(&bmp, 2) as usize, bmp.len());
        assert_eq!(read_u32(&bmp, 10), 54);
        assert_eq!(read_u32(&bmp, 14), 40);
        assert_eq!(read_u32(&bmp, 18), 3);
        assert_eq!(read_u32(&bmp, 22), 2);
        assert_eq!(read_u16(&bmp, 26), 1);
        assert_eq!(read_u16(&bmp, 28), 24);
        assert_eq!(read_u32(&bmp, 30), 0);
    }

    #[test]
    fn bmp_size_includes_row_padding() {
        // 3 pixels * 3 bytes = 9, padded to 12 per row
        assert_eq!(sample().to_bmp().len(), 54 + 12 * 2);
        // a 1280 x 720 capture: rows are already a multiple of 4
        assert_eq!(bmp_row_size(1280), 3840);
        assert_eq!(bmp_row_size(1), 4);
        assert_eq!(bmp_row_size(5), 16);
    }

    #[test]
    fn bmp_pixels_are_bgr_bottom_row_first() {
        let bmp = sample().to_bmp();
        let pixels = &bmp[54..];
        // first stored row = bottom row: white, black, gray, then 3 padding bytes
        assert_eq!(
            &pixels[..12],
            &[255, 255, 255, 0, 0, 0, 128, 128, 128, 0, 0, 0]
        );
        // then the top row: red, green, blue as BGR
        assert_eq!(&pixels[12..21], &[0, 0, 255, 0, 255, 0, 255, 0, 0]);
    }
}
