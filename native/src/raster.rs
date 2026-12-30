//! Indexed PNG output with the same bitmap fonts, pixel grid and Adam7
//! pass ordering as the GD palette renderer. All drawing is done in Rust.
use flate2::{write::ZlibEncoder, Compression};
use std::io::{self, Write};
pub struct Font(pub i32, pub i32, &'static [u8]);
pub const TINY: Font = Font(5, 8, include_bytes!("../fonts/tiny.bin"));
pub const SMALL: Font = Font(6, 13, include_bytes!("../fonts/small.bin"));
pub const LARGE: Font = Font(8, 16, include_bytes!("../fonts/large.bin"));
pub struct Image {
    w: usize,
    h: usize,
    pixels: Vec<u8>,
    colors: Vec<[u8; 3]>,
}
impl Image {
    pub fn new(width: u32, height: u32) -> io::Result<Self> {
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 128 * 1024 * 1024 {
            return Err(io::Error::other("invalid image dimensions"));
        }
        let (w, h) = (width as usize, height as usize);
        Ok(Self {
            w,
            h,
            pixels: vec![0; w * h],
            colors: vec![],
        })
    }
    pub fn color(&mut self, rgb: [u8; 3]) -> u8 {
        if let Some(n) = self.colors.iter().position(|c| c == &rgb) {
            return n as u8;
        }
        if self.colors.len() >= 256 {
            return 0;
        }
        self.colors.push(rgb);
        (self.colors.len() - 1) as u8
    }
    fn pixel(&mut self, x: i32, y: i32, c: u8) {
        if (x as usize) < self.w && (y as usize) < self.h {
            self.pixels[y as usize * self.w + x as usize] = c
        }
    }
    pub fn line(&mut self, mut x: i32, mut y: i32, mut x2: i32, mut y2: i32, c: u8) {
        let steep = (y2 - y).abs() > (x2 - x).abs();
        if steep {
            std::mem::swap(&mut x, &mut y);
            std::mem::swap(&mut x2, &mut y2)
        }
        if x > x2 {
            std::mem::swap(&mut x, &mut x2);
            std::mem::swap(&mut y, &mut y2)
        }
        let dx = x2 - x;
        let dy = (y2 - y).abs();
        let step = (y2 - y).signum();
        let mut error = 2 * dy - dx;
        for i in x..=x2 {
            if steep {
                self.pixel(y, i, c)
            } else {
                self.pixel(i, y, c)
            }
            if error >= 0 {
                y += step;
                error -= 2 * dx
            }
            error += 2 * dy;
        }
    }
    pub fn rect(&mut self, x: i32, y: i32, x2: i32, y2: i32, c: u8, fill: bool) {
        if fill {
            for j in y.min(y2).max(0)..=y.max(y2).min(self.h as i32 - 1) {
                self.line(x, j, x2, j, c)
            }
        } else {
            self.line(x, y, x2, y, c);
            self.line(x, y2, x2, y2, c);
            self.line(x, y, x, y2, c);
            self.line(x2, y, x2, y2, c)
        }
    }
    /// GD::Graph cycles through eight point shapes, one per data set.
    pub fn marker(&mut self, x: i32, y: i32, r: i32, series: usize, ink: u8) {
        let style = series % 8;
        match style {
            0 | 1 => self.rect(x - r, y - r, x + r, y + r, ink, style == 0),
            2 => {
                self.line(x - r, y, x + r, y, ink);
                self.line(x, y - r, x, y + r, ink);
            }
            3 => {
                self.line(x - r, y - r, x + r, y + r, ink);
                self.line(x - r, y + r, x + r, y - r, ink);
            }
            4 | 5 => {
                for dy in -r..=r {
                    let dx = r - dy.abs();
                    if style == 4 {
                        self.line(x - dx, y + dy, x + dx, y + dy, ink);
                    } else {
                        self.pixel(x - dx, y + dy, ink);
                        self.pixel(x + dx, y + dy, ink);
                    }
                }
            }
            _ => {
                // Match GD's arc grid. Sample integer degrees once and
                // connect adjacent points when the radius exceeds 57px.
                static ARC: std::sync::LazyLock<Vec<(i32, i32)>> = std::sync::LazyLock::new(|| {
                    (0..=360)
                        .map(|i| {
                            let (s, c) = f64::from(i).to_radians().sin_cos();
                            ((c * 1024.) as i32, (s * 1024.) as i32)
                        })
                        .collect()
                });
                let mut last = (x + r, y);
                for &(cos, sin) in ARC.iter() {
                    let point = (x + cos * r / 1024, y + sin * r / 1024);
                    if style == 6 {
                        self.line(x, y, point.0, point.1, ink);
                    }
                    self.line(last.0, last.1, point.0, point.1, ink);
                    last = point;
                }
            }
        }
    }
    pub fn text(&mut self, font: Font, x: i32, y: i32, s: &str, c: u8, up: bool) {
        let Font(w, h, bits) = font;
        for (i, ch) in s.chars().enumerate() {
            let glyph = u8::try_from(ch as u32).unwrap_or(b'?');
            for j in 0..h {
                let row = bits[(i32::from(glyph) * h + j) as usize];
                for k in 0..w {
                    if row & (1 << k) != 0 {
                        let col = i as i32 * w + k;
                        if up {
                            self.pixel(x + j, y - col, c)
                        } else {
                            self.pixel(x + col, y + j, c)
                        }
                    }
                }
            }
        }
    }
    pub fn save(self, out: &mut impl Write, alpha: bool, interlace: bool) -> io::Result<()> {
        fn chunk(out: &mut impl Write, tag: &[u8; 4], bytes: &[u8]) -> io::Result<()> {
            let mut crc = crc32fast::Hasher::new();
            crc.update(tag);
            crc.update(bytes);
            out.write_all(&(bytes.len() as u32).to_be_bytes())?;
            out.write_all(tag)?;
            out.write_all(bytes)?;
            out.write_all(&crc.finalize().to_be_bytes())
        }
        let depth = match self.colors.len() {
            0..=2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            _ => 8,
        };
        out.write_all(b"\x89PNG\r\n\x1a\n")?;
        let mut header = (self.w as u32).to_be_bytes().to_vec();
        header.extend((self.h as u32).to_be_bytes());
        header.extend([depth, 3, 0, 0, u8::from(interlace)]);
        chunk(out, b"IHDR", &header)?;
        let mut colors = self.colors;
        // GD remaps transparent colors to the front and opaque colors to
        // the end, allowing one alpha entry for a transparent background.
        if alpha {
            colors[1..].reverse()
        }
        chunk(out, b"PLTE", colors.as_flattened())?;
        if alpha {
            chunk(out, b"tRNS", &[0])?
        }
        chunk(out, b"pHYs", &[0, 0, 14, 196, 0, 0, 14, 196, 1])?;
        let mut z = ZlibEncoder::new(vec![], Compression::default());
        let passes: &[(usize, usize, usize, usize)] = if interlace {
            &[
                (0, 0, 8, 8),
                (4, 0, 8, 8),
                (0, 4, 4, 8),
                (2, 0, 4, 4),
                (0, 2, 2, 4),
                (1, 0, 2, 2),
                (0, 1, 1, 2),
            ]
        } else {
            &[(0, 0, 1, 1)]
        };
        let mut row = vec![];
        for &(x, y, dx, dy) in passes {
            if x >= self.w {
                continue;
            }
            for j in (y..self.h).step_by(dy) {
                row.clear();
                row.push(0);
                let mut shift = 0;
                for i in (x..self.w).step_by(dx) {
                    let mut c = self.pixels[j * self.w + i];
                    if alpha && c != 0 {
                        c = (colors.len() - c as usize) as u8
                    }
                    if shift == 0 {
                        row.push(0);
                        shift = 8
                    }
                    shift -= depth;
                    *row.last_mut().unwrap() |= c << shift;
                }
                z.write_all(&row)?;
            }
        }
        for bytes in z.finish()?.chunks(8192) {
            chunk(out, b"IDAT", bytes)?
        }
        chunk(out, b"IEND", &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_series_use_distinct_markers() {
        let mut seen = std::collections::HashSet::new();
        for series in 0..8 {
            let mut image = Image::new(11, 11).unwrap();
            image.marker(5, 5, 4, series, 1);
            assert_eq!(image.pixels[60], u8::from(!matches!(series, 1 | 5 | 7)));
            assert!(seen.insert(image.pixels.clone()));
            let mut repeated = Image::new(11, 11).unwrap();
            repeated.marker(5, 5, 4, series + 8, 1);
            assert_eq!(image.pixels, repeated.pixels);
        }
    }
}
