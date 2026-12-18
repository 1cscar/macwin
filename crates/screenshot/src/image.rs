//! In-memory BGRA image + PNG / clipboard / file helpers.

use std::io::Cursor;
use std::path::Path;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::core::w;

const CF_DIB: u32 = 8;

/// Top-down BGRA8 pixels (Windows' native layout).
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn from_points(a: (i32, i32), b: (i32, i32)) -> Rect {
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
    pub fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }
}

impl Image {
    pub fn new(width: u32, height: u32) -> Image {
        Image { width, height, bgra: vec![0; (width * height * 4) as usize] }
    }

    /// Copy `src` into self with its top-left at (x, y); clipped.
    pub fn blit(&mut self, src: &Image, x: i32, y: i32) {
        let dst = Rect { x: 0, y: 0, w: self.width as i32, h: self.height as i32 };
        let Some(r) = dst.intersect(&Rect { x, y, w: src.width as i32, h: src.height as i32 }) else { return };
        for row in 0..r.h {
            let sy = (r.y - y + row) as usize;
            let sx = (r.x - x) as usize;
            let s = (sy * src.width as usize + sx) * 4;
            let d = ((r.y + row) as usize * self.width as usize + r.x as usize) * 4;
            let n = r.w as usize * 4;
            self.bgra[d..d + n].copy_from_slice(&src.bgra[s..s + n]);
        }
    }

    /// Crop to `r` (image coordinates), clipped to the image.
    pub fn crop(&self, r: Rect) -> Option<Image> {
        let bounds = Rect { x: 0, y: 0, w: self.width as i32, h: self.height as i32 };
        let r = bounds.intersect(&r)?;
        let mut out = Image::new(r.w as u32, r.h as u32);
        out.blit(self, -r.x, -r.y);
        Some(out)
    }

    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let mut rgba = self.bgra.clone();
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&rgba).map_err(|e| e.to_string())?;
        }
        Ok(out)
    }

    pub fn from_png(bytes: &[u8]) -> Result<Image, String> {
        let mut dec = png::Decoder::new(Cursor::new(bytes));
        dec.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("PNG 太大")?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width, info.height);
        let mut img = Image::new(w, h);
        let px = (w * h) as usize;
        for i in 0..px {
            let (r, g, b, a) = match info.color_type {
                png::ColorType::Rgba => (buf[i * 4], buf[i * 4 + 1], buf[i * 4 + 2], buf[i * 4 + 3]),
                png::ColorType::Rgb => (buf[i * 3], buf[i * 3 + 1], buf[i * 3 + 2], 255),
                png::ColorType::GrayscaleAlpha => (buf[i * 2], buf[i * 2], buf[i * 2], buf[i * 2 + 1]),
                _ => (buf[i], buf[i], buf[i], 255),
            };
            img.bgra[i * 4..i * 4 + 4].copy_from_slice(&[b, g, r, a]);
        }
        Ok(img)
    }

    /// Darkened copy (for the selection overlay background).
    pub fn dimmed(&self, keep: u8) -> Image {
        let mut out = self.clone();
        for px in out.bgra.as_chunks_mut::<4>().0 {
            for c in &mut px[..3] {
                *c = ((*c as u16 * keep as u16) / 255) as u8;
            }
        }
        out
    }

    /// Put the image on the clipboard as CF_DIB plus a "PNG" format.
    pub fn to_clipboard(&self, png: Option<&[u8]>) -> Result<(), String> {
        // CF_DIB: BITMAPINFOHEADER + bottom-up 32-bit pixels.
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width as i32,
            biHeight: self.height as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: self.width * self.height * 4,
            ..Default::default()
        };
        let mut dib = Vec::with_capacity(header.biSize as usize + self.bgra.len());
        dib.extend_from_slice(unsafe {
            std::slice::from_raw_parts(&header as *const _ as *const u8, header.biSize as usize)
        });
        let stride = self.width as usize * 4;
        for row in (0..self.height as usize).rev() {
            let line = &self.bgra[row * stride..(row + 1) * stride];
            dib.extend(line.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]));
        }

        unsafe {
            let mut opened = false;
            for _ in 0..10 {
                if OpenClipboard(None).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            if !opened {
                return Err("無法開啟剪貼簿".into());
            }
            let _ = EmptyClipboard();
            let res = put(CF_DIB, &dib);
            if let Some(png) = png {
                let fmt = RegisterClipboardFormatW(w!("PNG"));
                if fmt != 0 {
                    let _ = put(fmt, png);
                }
            }
            let _ = CloseClipboard();
            res
        }
    }
}

unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
    let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
    let p = GlobalLock(h) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(h);
        return Err("GlobalLock 失敗".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = GlobalUnlock(h);
    if SetClipboardData(format, HANDLE(h.0)).is_err() {
        let _ = GlobalFree(HGLOBAL(h.0));
        return Err("SetClipboardData 失敗".into());
    }
    Ok(())
}

/// The image on the clipboard as PNG bytes ("PNG" format if present, else CF_DIB).
pub fn clipboard_png() -> Option<Vec<u8>> {
    unsafe {
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        if !opened {
            return None;
        }
        let read = |fmt: u32| -> Option<Vec<u8>> {
            if IsClipboardFormatAvailable(fmt).is_err() {
                return None;
            }
            let h = GetClipboardData(fmt).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
            let _ = GlobalUnlock(g);
            Some(v)
        };
        let png_fmt = RegisterClipboardFormatW(w!("PNG"));
        let out = (png_fmt != 0).then(|| read(png_fmt)).flatten().or_else(|| {
            let dib = read(CF_DIB)?;
            Image::from_dib(&dib)?.to_png().ok()
        });
        let _ = CloseClipboard();
        out
    }
}

impl Image {
    /// Parse a CF_DIB block (32/24-bit, BI_RGB or BI_BITFIELDS).
    pub fn from_dib(dib: &[u8]) -> Option<Image> {
        let u32_at = |o: usize| dib.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let header = u32_at(0)? as usize;
        let w = u32_at(4)? as i32;
        let h = u32_at(8)? as i32;
        let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
        let compression = u32_at(16)?;
        if w <= 0 || h == 0 || !(bits == 32 || bits == 24) {
            return None;
        }
        // BI_BITFIELDS with a plain BITMAPINFOHEADER: three masks follow it.
        let masks = if compression == 3 && header == 40 { 12 } else { 0 };
        let start = header + masks;
        let (w, rows) = (w as usize, h.unsigned_abs() as usize);
        let stride = (w * bits as usize / 8).div_ceil(4) * 4;
        let mut img = Image::new(w as u32, rows as u32);
        for y in 0..rows {
            let src_row = if h > 0 { rows - 1 - y } else { y };
            let row = dib.get(start + src_row * stride..start + src_row * stride + stride)?;
            for x in 0..w {
                let px = &row[x * bits as usize / 8..];
                let d = (y * w + x) * 4;
                img.bgra[d..d + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        Some(img)
    }
}

pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_and_png_roundtrip() {
        let mut img = Image::new(4, 3);
        for (i, px) in img.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px.copy_from_slice(&[i as u8, 10, 20, 255]);
        }
        let c = img.crop(Rect { x: 1, y: 1, w: 10, h: 10 }).unwrap();
        assert_eq!((c.width, c.height), (3, 2));
        assert_eq!(c.bgra[0], 5);
        let back = Image::from_png(&c.to_png().unwrap()).unwrap();
        assert_eq!(back.bgra, c.bgra);
        assert!(img.crop(Rect { x: 9, y: 9, w: 2, h: 2 }).is_none());
    }

    #[test]
    fn dib_roundtrip_bottom_up() {
        // 2×2, 32-bit, bottom-up: first row in memory is the bottom row.
        let mut dib = vec![0u8; 40];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib.extend([1, 1, 1, 0, 2, 2, 2, 0, 3, 3, 3, 0, 4, 4, 4, 0]);
        let img = Image::from_dib(&dib).unwrap();
        assert_eq!(&img.bgra[0..4], &[3, 3, 3, 255]); // top-left = last row in memory
        assert_eq!(&img.bgra[12..16], &[2, 2, 2, 255]);
    }

    #[test]
    fn rect_from_points_normalises() {
        assert_eq!(Rect::from_points((10, 5), (2, 8)), Rect { x: 2, y: 5, w: 8, h: 3 });
    }
}
