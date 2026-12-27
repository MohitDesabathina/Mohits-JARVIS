//! Draws letters in this computer's fonts, to compare them with a picture's.

use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_NATURAL_QUALITY, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, FF_DONTCARE, FONT_QUALITY, FW_NORMAL, FillRect,
    GdiFlush, GetStockObject, GetTextExtentPoint32W, GetTextFaceW, HBITMAP, HBRUSH, HDC, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextAlign, TA_BASELINE, TRANSPARENT,
    TextOutW, WHITE_BRUSH,
};
use windows::core::HSTRING;

use crate::letters::{Drawn, Fonts, SMOOTHINGS};
use crate::picture::{Area, Picture};

const WIDTH: usize = 160;
const HEIGHT: usize = 128;
/// Where letters begin on the sheet, and the row they stand on.
const ORIGIN: usize = 32;
const BASELINE: usize = 80;
/// Widths are measured this large, so that rounding them doesn't matter.
const LARGE: i32 = 1024;
/// Fonts that text on a screen is usually shown in.
const NAMES: [&str; 14] = [
    "Consolas", "Segoe UI", "Calibri", "Arial", "Courier New", "Times New Roman", "Cascadia Mono",
    "Lucida Console", "Verdana", "Tahoma", "Aptos", "Cambria", "Georgia", "Trebuchet MS",
];
/// Smoothed as apps draw letters now, and as older ones do.
const QUALITIES: [FONT_QUALITY; SMOOTHINGS] =
    [FONT_QUALITY(CLEARTYPE_NATURAL_QUALITY as u8), CLEARTYPE_QUALITY];

/// A sheet of white paper to draw on.
pub struct Sheet {
    names: Vec<&'static str>,
    memory: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *const u8,
}

impl Sheet {
    pub fn new() -> Result<Self, String> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIDTH as i32,
                biHeight: -(HEIGHT as i32), // From the top down.
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the pointers are live locals. What is made here is freed in `drop`, or
        // below if the second step fails.
        let mut sheet = unsafe {
            let memory = CreateCompatibleDC(None);
            let made =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &raw mut pixels, None, 0);
            let bitmap = match made {
                Ok(bitmap) if !pixels.is_null() => bitmap,
                _ => {
                    let _ = DeleteDC(memory);
                    return Err("Windows couldn't make room to draw letters.".into());
                }
            };
            let old = SelectObject(memory, bitmap.into());
            SetBkMode(memory, TRANSPARENT);
            SetTextAlign(memory, TA_BASELINE);
            let pixels = pixels.cast_const().cast();
            Self { names: Vec::new(), memory, bitmap, old, pixels }
        };
        sheet.names = NAMES.into_iter().filter(|name| sheet.has(name)).collect();
        Ok(sheet)
    }

    /// Does this with a font of this size in use.
    fn with<T>(&self, name: &str, size: i32, quality: FONT_QUALITY, act: impl FnOnce() -> T) -> T {
        // SAFETY: the font is freed after its last use, once the one before is back.
        unsafe {
            let font: HFONT = CreateFontW(
                -size, // Of the letters, without the space above them.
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
                &HSTRING::from(name),
            );
            let before = SelectObject(self.memory, font.into());
            let done = act();
            SelectObject(self.memory, before);
            let _ = DeleteObject(font.into());
            done
        }
    }

    fn measure(&self, font: &str, size: i32, letter: char) -> Option<i32> {
        let text: Vec<u16> = letter.to_string().encode_utf16().collect();
        let mut found = SIZE::default();
        // SAFETY: the pointers are live locals.
        let measured = self.with(font, size, CLEARTYPE_QUALITY, || unsafe {
            GetTextExtentPoint32W(self.memory, &text, &raw mut found)
        });
        measured.as_bool().then_some(found.cx)
    }

    /// Windows quietly takes another font for one that it doesn't have.
    fn has(&self, name: &str) -> bool {
        let mut found = [0; 64];
        // SAFETY: the buffer is a live local.
        let length = self.with(name, 16, CLEARTYPE_QUALITY, || unsafe {
            GetTextFaceW(self.memory, Some(&mut found))
        });
        let found = &found[..usize::try_from(length).unwrap_or(0).min(found.len())];
        String::from_utf16_lossy(found).trim_end_matches('\0').eq_ignore_ascii_case(name)
    }
}

impl Fonts for Sheet {
    fn names(&self) -> &[&'static str] {
        &self.names
    }

    fn width(&self, font: &str, letter: char) -> Option<f32> {
        self.measure(font, LARGE, letter).map(|width| width as f32 / LARGE as f32)
    }

    fn step(&self, font: &str, size: usize, letter: char) -> Option<usize> {
        usize::try_from(self.measure(font, size as i32, letter)?).ok()
    }

    fn draw(&self, font: &str, size: usize, smoothing: usize, letter: char) -> Option<Drawn> {
        let text: Vec<u16> = letter.to_string().encode_utf16().collect();
        let all = RECT { left: 0, top: 0, right: WIDTH as i32, bottom: HEIGHT as i32 };
        // SAFETY: the sheet has four bytes for each pixel and lives as long as `self`.
        // `GdiFlush` finishes the drawing, and nothing else draws on it.
        let colours = self.with(font, size as i32, *QUALITIES.get(smoothing)?, || unsafe {
            FillRect(self.memory, &raw const all, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            let drawn = TextOutW(self.memory, ORIGIN as i32, BASELINE as i32, &text);
            let _ = GdiFlush();
            drawn.as_bool().then(|| std::slice::from_raw_parts(self.pixels, WIDTH * HEIGHT * 4))
        })?;
        let grey = |colour: &[u8; 4]| {
            let [blue, green, red, _] = colour.map(u32::from);
            ((red * 77 + green * 150 + blue * 29) >> 8) as u8
        };
        let pixels = colours.as_chunks().0.iter().map(grey).collect();
        let sheet = Picture { width: WIDTH, height: HEIGHT, pixels };
        // Some letters reach a little to the left of where they begin.
        let before = size / 2 + 1;
        let area = Area {
            left: ORIGIN.saturating_sub(before),
            right: (ORIGIN + size * 2 + 2).min(WIDTH),
            top: BASELINE.saturating_sub(size * 5 / 4 + 2),
            bottom: (BASELINE + size / 2 + 2).min(HEIGHT),
        };
        Some(Drawn {
            picture: sheet.crop(area),
            origin: ORIGIN - area.left,
            baseline: BASELINE - area.top,
        })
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
