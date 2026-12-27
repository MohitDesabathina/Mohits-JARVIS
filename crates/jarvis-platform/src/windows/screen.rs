//! Reads a window that offers only a picture of its text, such as a remote desktop.
//!
//! It turns the mouse wheel over the window, finds how far the text moved, and has
//! Windows' own text recognition read the new rows. Pictures stay in memory, on this
//! computer. A window that keeps its picture from other programs is left alone.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use jarvis_core::retype::Side;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetWindowRect, PW_RENDERFULLCONTENT, SetCursorPos,
    SetForegroundWindow, WindowFromPoint,
};
use windows::core::h;

use super::told;
use crate::picture::{Area, Picture, Rows, Word, Writer, moved, scrolled_area};
use crate::retype::{Page, Typist};

/// Longer than a remote screen should take to answer the wheel.
const ANSWER: Duration = Duration::from_millis(1500);
/// A screen that never rests, as with a video, is read as it is.
const REST: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(10);
/// About 2 million lines.
const PAGES: usize = 60_000;
const READERS: usize = 3;
/// Pages that wait to be read or typed. More would only fill the memory.
const WAITING: usize = 12;
const LARGER: usize = 2;
const BORDER: usize = 24;
const WHEEL_STEP: i32 = 120;

/// Takes pictures of one window, which must keep its size.
struct Camera {
    window: HWND,
    width: i32,
    height: i32,
    memory: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *const u8,
    /// Whether the window can't draw itself, and is copied off the screen instead.
    from_screen: bool,
}

impl Camera {
    fn new(window: HWND) -> Result<Self, String> {
        let mut place = RECT::default();
        // SAFETY: the pointer is a live local.
        unsafe { GetWindowRect(window, &raw mut place) }.map_err(told)?;
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // From the top down.
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the pointers are live locals. What is made here is freed in `drop`,
        // or below if the second step fails.
        let mut camera = unsafe {
            let memory = CreateCompatibleDC(None);
            let made =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &raw mut pixels, None, 0);
            let bitmap = match made {
                Ok(bitmap) if !pixels.is_null() => bitmap,
                _ => {
                    let _ = DeleteDC(memory);
                    return Err("Windows couldn't make room for a picture of the window.".into());
                }
            };
            let old = SelectObject(memory, bitmap.into());
            let pixels = pixels.cast_const().cast();
            Self { window, width, height, memory, bitmap, old, pixels, from_screen: false }
        };
        if camera.shoot()?.is_blank() {
            camera.from_screen = true;
            if camera.shoot()?.is_blank() {
                return Err("That window keeps its picture from other programs, so I can't read \
                            it."
                .into());
            }
        }
        Ok(camera)
    }

    fn shoot(&self) -> Result<Picture, String> {
        let mut place = RECT::default();
        // SAFETY: the bitmap is as large as the window was, which is checked, and
        // nothing else draws on it. The screen is released right after its use.
        let taken = unsafe {
            GetWindowRect(self.window, &raw mut place).map_err(told)?;
            if (place.right - place.left, place.bottom - place.top) != (self.width, self.height) {
                return Err("The window changed its size.".into());
            }
            if self.from_screen {
                let screen = GetDC(None);
                let (left, top) = (place.left, place.top);
                let (width, height) = (self.width, self.height);
                let copied =
                    BitBlt(self.memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
                ReleaseDC(None, screen);
                copied.is_ok()
            } else {
                PrintWindow(self.window, self.memory, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT))
                    .as_bool()
            }
        };
        if !taken {
            return Err("Windows couldn't take a picture of the window.".into());
        }
        let (width, height) = (self.width as usize, self.height as usize);
        // SAFETY: the bitmap has four bytes for each pixel, lives as long as `self`, and
        // `GdiFlush` finishes what is still being drawn.
        let colours = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.pixels, width * height * 4)
        };
        let grey = |colour: &[u8; 4]| {
            let [blue, green, red, _] = colour.map(u32::from);
            ((red * 77 + green * 150 + blue * 29) >> 8) as u8
        };
        let pixels = colours.as_chunks().0.iter().map(grey).collect();
        Ok(Picture { width, height, pixels })
    }

    /// The window once it has answered and come to rest, or `None` if it didn't change.
    fn after(&self, before: &Picture, area: Area) -> Result<Option<Picture>, String> {
        let asked = Instant::now();
        let mut now = loop {
            let now = self.shoot()?;
            if moved(before, &now, area) {
                break now;
            }
            if asked.elapsed() > ANSWER {
                return Ok(None);
            }
            thread::sleep(LOOK);
        };
        let answered = Instant::now();
        loop {
            thread::sleep(LOOK);
            let next = self.shoot()?;
            if !moved(&now, &next, area) || answered.elapsed() > REST {
                return Ok(Some(next));
            }
            now = next;
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: `new` made these, and nothing uses them any more.
        unsafe {
            SelectObject(self.memory, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
        }
    }
}

/// The mouse, held over the window. It goes back afterwards.
struct Wheel {
    window: HWND,
    at: POINT,
    before: POINT,
}

impl Wheel {
    fn over(window: HWND) -> Result<Self, String> {
        let (mut place, mut before) = (RECT::default(), POINT::default());
        // SAFETY: the pointers are live locals.
        unsafe {
            GetWindowRect(window, &raw mut place).map_err(told)?;
            GetCursorPos(&raw mut before).map_err(told)?;
            // A remote desktop takes the wheel only in front. If Windows refuses, the
            // wheel still reaches most windows.
            let _ = SetForegroundWindow(window);
        }
        let at = POINT {
            x: i32::midpoint(place.left, place.right),
            y: i32::midpoint(place.top, place.bottom),
        };
        let wheel = Self { window, at, before };
        // SAFETY: takes no pointers.
        unsafe { SetCursorPos(at.x, at.y) }.map_err(told)?;
        Ok(wheel)
    }

    /// Turns only while the mouse is where this put it and nothing covers the window, so
    /// it never scrolls something else and the person can take over.
    fn turn(&self, steps: i32) -> Result<(), String> {
        let mut now = POINT::default();
        let one = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: (-WHEEL_STEP * steps.signum()) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    ..Default::default()
                },
            },
        };
        let all = vec![one; steps.unsigned_abs() as usize];
        // SAFETY: the pointers are live locals with their true size.
        unsafe {
            GetCursorPos(&raw mut now).map_err(told)?;
            if (now.x - self.at.x).abs() > 3 || (now.y - self.at.y).abs() > 3 {
                return Err("You moved the mouse, so I stopped.".into());
            }
            if GetAncestor(WindowFromPoint(now), GA_ROOT) != self.window {
                return Err("Something covers the window that I was reading.".into());
            }
            if SendInput(&all, size_of::<INPUT>() as i32) as usize != all.len() {
                return Err("Windows didn't let me scroll that window.".into());
            }
        }
        Ok(())
    }
}

impl Drop for Wheel {
    fn drop(&mut self) {
        // SAFETY: takes no pointers. Fails only if Windows is locked.
        let _ = unsafe { SetCursorPos(self.before.x, self.before.y) };
    }
}

/// New rows of the text, and how far below its start they begin.
struct Strip {
    picture: Picture,
    down: usize,
}

type Read = Result<Vec<Word>, String>;

fn recognise(engine: &OcrEngine, strip: &Strip) -> windows::core::Result<Vec<Word>> {
    let large = strip.picture.enlarged(LARGER, BORDER);
    let writer = DataWriter::new()?;
    writer.WriteBytes(&large.pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        large.width as i32,
        large.height as i32,
    )?;
    let mut words = Vec::new();
    for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
        for word in line.Words()? {
            let place = word.BoundingRect()?;
            let real = |large: f32| (large - BORDER as f32) / LARGER as f32;
            let down = strip.down as f32;
            words.push(Word {
                text: word.Text()?.to_string(),
                left: real(place.X),
                right: real(place.X + place.Width),
                top: real(place.Y) + down,
                bottom: real(place.Y + place.Height) + down,
            });
        }
    }
    Ok(words)
}

fn engine() -> windows::core::Result<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(h!("en-US"))?))
}

/// Reads strips until there are no more.
fn read_strips(strips: &Mutex<Receiver<(Strip, SyncSender<Read>)>>) {
    // SAFETY: paired with `CoUninitialize` below, on the same thread.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return; // Each waiting strip then reports that nobody read it.
    }
    {
        let engine = engine();
        loop {
            let next = strips.lock().unwrap_or_else(PoisonError::into_inner).recv();
            let Ok((strip, answer)) = next else { break };
            let read = match &engine {
                Ok(engine) => recognise(engine, &strip).map_err(told),
                Err(_) => Err("Windows' text recognition isn't installed. Add it in Settings, \
                               under Language & region."
                    .into()),
            };
            let _ = answer.send(read); // Nobody waits any more after a stop.
        }
    }
    // SAFETY: the engine and everything it made are gone.
    unsafe { CoUninitialize() };
}

/// Types strips in their order while others are still being read.
struct Desk<'a, P> {
    strips: SyncSender<(Strip, SyncSender<Read>)>,
    waiting: std::collections::VecDeque<Receiver<Read>>,
    writer: Writer,
    typist: Typist<'a, P>,
}

impl<P: Page> Desk<'_, P> {
    fn take(&mut self, strip: Strip) -> Result<(), String> {
        let (answer, read) = sync_channel(1);
        let nobody = |_| "Windows' text recognition didn't start.".to_string();
        self.strips.send((strip, answer)).map_err(nobody)?;
        self.waiting.push_back(read);
        self.type_until(WAITING)
    }

    fn type_until(&mut self, waiting: usize) -> Result<(), String> {
        while self.waiting.len() > waiting {
            let Some(read) = self.waiting.pop_front() else { break };
            let words = read.recv().map_err(|_| "Windows' text recognition stopped.")??;
            let text: Vec<u16> = self.writer.write(words).encode_utf16().collect();
            self.typist.add(&text)?;
        }
        Ok(())
    }
}

pub fn type_what_shows<P: Page>(
    window: HWND,
    typist: Typist<'_, P>,
    from: Side,
) -> Result<String, String> {
    let (strips, queue) = sync_channel(READERS);
    let queue = Arc::new(Mutex::new(queue));
    for number in 0..READERS {
        let queue = Arc::clone(&queue);
        let reader = thread::Builder::new().name(format!("reader-{number}"));
        reader.spawn(move || read_strips(&queue)).map_err(|error| error.to_string())?;
    }
    drop(queue); // So that sending fails if every reader is gone.
    let waiting = std::collections::VecDeque::new();
    let mut desk = Desk { strips, waiting, writer: Writer::default(), typist };
    let read = scroll_through(window, &mut desk);
    // What was already seen is typed even if the scrolling ended early.
    let typed = desk.type_until(0);
    if let Err(why) = read.clone().and(typed) {
        let so_far = desk.typist.so_far();
        return Err(format!("{why} The {} window has {so_far}.", from.other().name()));
    }
    let count = desk.typist.finish()?;
    let still = if read == Ok(false) {
        " It didn't scroll, so its title and menus may be there too."
    } else {
        ""
    };
    Ok(format!(
        "I read {count} from the picture of the {} window and typed them into the {} one. Reading \
         a picture can mistake a letter, so check what matters.{still}",
        from.name(),
        from.other().name()
    ))
}

/// Whether the window scrolled. If not, it was read whole.
fn scroll_through<P: Page>(window: HWND, desk: &mut Desk<'_, P>) -> Result<bool, String> {
    let wheel = Wheel::over(window)?;
    let camera = Camera::new(window)?;
    let mut now = camera.shoot()?;
    // The first turn is one step, to learn where the text is and how far a step goes.
    wheel.turn(1)?;
    let Some(next) = camera.after(&now, now.whole())? else {
        return desk.take(Strip { picture: now, down: 0 }).map(|()| false);
    };
    let Some(area) = scrolled_area(&now, &next) else {
        return Err("I can't tell where the text in that window is.".into());
    };
    let height = area.bottom - area.top;
    let rows_now = Rows::of(&now, area);
    let mut rows = Rows::of(&next, area);
    let step = rows_now.moved_up(&rows, None).ok_or("That window doesn't scroll evenly.")?;
    let steps = (height * 3 / 4 / step).clamp(1, 40) as i32;
    let strip = |picture: &Picture, from: usize, to: usize, down: usize| Strip {
        picture: picture.crop(Area { top: area.top + from, bottom: area.top + to, ..area }),
        down,
    };
    let cut = rows_now.gap_after(step);
    desk.take(strip(&now, 0, cut, 0))?;
    // `first` is the first row that nobody has read, and `down` where the view begins.
    let (mut first, mut down) = (cut - step, step);
    now = next;
    for _ in 0..PAGES {
        if desk.typist.stopped() {
            return Err("You stopped this.".into());
        }
        let mut turned = steps;
        wheel.turn(turned)?;
        let mut after = camera.after(&now, area)?;
        if after.is_none() {
            wheel.turn(turned)?; // A busy remote screen can miss one.
            after = camera.after(&now, area)?;
        }
        let Some(mut next) = after else {
            return desk.take(strip(&now, first, height, down + first)).map(|()| true);
        };
        let mut next_rows = Rows::of(&next, area);
        let mut by = rows.moved_up(&next_rows, Some(turned as usize * step));
        while by.is_none() && turned > 1 {
            // It went too far to join up, so go part of the way back.
            let back = turned / 2;
            wheel.turn(-back)?;
            turned -= back;
            if let Some(nearer) = camera.after(&next, area)? {
                next_rows = Rows::of(&nearer, area);
                next = nearer;
            }
            by = rows.moved_up(&next_rows, Some(turned as usize * step));
        }
        let by = by.ok_or("I lost my place in that window.")?;
        let cut = rows.gap_after(by.max(first));
        desk.take(strip(&now, first, cut, down + first))?;
        (first, down) = (cut - by, down + by);
        (now, rows) = (next, next_rows);
    }
    Err("That text is too long for me to read from the screen.".into())
}
