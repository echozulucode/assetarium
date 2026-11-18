//! RGBA8 image, straight (not premultiplied) alpha, sRGB.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn new(width: u32, height: u32) -> Raster {
        Raster {
            width,
            height,
            rgba: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Fraction of pixels with alpha > 0 (S2 coverage rule).
    pub fn coverage(&self) -> f32 {
        let n = self.rgba.len() / 4;
        if n == 0 {
            return 0.0;
        }
        let lit = self.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        lit as f32 / n as f32
    }
}
