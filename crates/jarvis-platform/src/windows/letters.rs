//! Draws letters in the fonts of this computer, to compare with letters in a picture.

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    FF_DONTCARE, FONT_QUALITY, FW_NORMAL, FillRect, GdiFlush, GetStockObject,
    GetTextExtentPoint32W, HBITMAP, HBRUSH, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject,
    SetBkMode, SetTextAlign, SetTextColor, TA_BASELINE, TRANSPARENT, TextOutW, WHITE_BRUSH,
};
use windows::core::HSTRING;

use crate::picture::Picture;

pub const WIDTH: i32 = 224;
pub const HEIGHT: i32 = 192;
/// The row that letters stand on.
pub const BASELINE: i32 = 136;

/// A small sheet of white paper to draw on.
pub struct Sheet {
    memory: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *const u8,
}

impl Sheet {
    pub fn new() -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIDTH,
                biHeight: -HEIGHT, // From the top down.
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the pointers are live locals. What is made here is freed in `drop`, or
        // here if the second step fails.
        unsafe {
            let memory = CreateCompatibleDC(None);
            let made =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &raw mut pixels, None, 0);
            let Some(bitmap) = made.ok().filter(|_| !pixels.is_null()) else {
                let _ = DeleteDC(memory);
                return None;
            };
            let old = SelectObject(memory, bitmap.into());
            SetBkMode(memory, TRANSPARENT);
            SetTextColor(memory, COLORREF(0));
            SetTextAlign(memory, TA_BASELINE);
            Some(Self { memory, bitmap, old, pixels: pixels.cast_const().cast() })
        }
    }

    /// Each text drawn in this font, black on white, on [`BASELINE`].
    pub fn draw(
        &self,
        font: &str,
        size: i32,
        texts: &[String],
        quality: FONT_QUALITY,
    ) -> Vec<Picture> {
        let font = HSTRING::from(font);
        // SAFETY: the font is freed after its last use, once another is selected.
        let font = unsafe {
            CreateFontW(
                -size,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                quality,
                u32::from(FF_DONTCARE.0),
                &font,
            )
        };
        // SAFETY: as above.
        let before = unsafe { SelectObject(self.memory, font.into()) };
        let one = |text: &String| {
            let text: Vec<u16> = text.encode_utf16().collect();
            let sheet = RECT { left: 0, top: 0, right: WIDTH, bottom: HEIGHT };
            // SAFETY: the sheet has four bytes for each pixel and lives as long as
            // `self`, and `GdiFlush` finishes the drawing.
            let colours = unsafe {
                FillRect(self.memory, &raw const sheet, HBRUSH(GetStockObject(WHITE_BRUSH).0));
                let _ = TextOutW(self.memory, 32, BASELINE, &text);
                let _ = GdiFlush();
                std::slice::from_raw_parts(self.pixels, (WIDTH * HEIGHT * 4) as usize)
            };
            let pixels = colours
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| ((u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2])) / 3) as u8)
                .collect();
            Picture { width: WIDTH as usize, height: HEIGHT as usize, pixels }
        };
        let drawn = texts.iter().map(one).collect();
        // SAFETY: as above.
        unsafe {
            SelectObject(self.memory, before);
            let _ = DeleteObject(font.into());
        }
        drawn
    }
}

impl Sheet {
    pub fn widths(&self, font: &str, size: i32, texts: &[String]) -> Vec<i32> {
        let font = HSTRING::from(font);
        unsafe {
            let font = CreateFontW(
                -size,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                FONT_QUALITY(4),
                u32::from(FF_DONTCARE.0),
                &font,
            );
            let before = SelectObject(self.memory, font.into());
            let all = texts
                .iter()
                .map(|t| {
                    let t: Vec<u16> = t.encode_utf16().collect();
                    let mut s = windows::Win32::Foundation::SIZE::default();
                    let _ = GetTextExtentPoint32W(self.memory, &t, &raw mut s);
                    s.cx
                })
                .collect();
            SelectObject(self.memory, before);
            let _ = DeleteObject(font.into());
            all
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: `new` made these, and nothing uses them any more.
        unsafe {
            SelectObject(self.memory, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
        }
    }
}
