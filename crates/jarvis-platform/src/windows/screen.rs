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
    GA_ROOT, GetAncestor, GetCursorPos, GetWindowDisplayAffinity, GetWindowRect,
    PW_RENDERFULLCONTENT, SetCursorPos, SetForegroundWindow, WDA_NONE, WindowFromPoint,
};
use windows::core::h;

use super::told;
use crate::picture::{self, End, Picture, Strip, View, Word, Writer};
use crate::retype::{Page, Typist};

/// Longer than recognising one page can take.
const READING: Duration = Duration::from_secs(30);
const READERS: usize = 3;
/// Pages that wait to be read or typed. More would only fill the memory.
const WAITING: usize = 12;
const BORDER: usize = 24;
const WHEEL_STEP: i32 = 120;

const COVERED: &str = "Something covers the window that I was reading.";
const HIDDEN: &str = "That window keeps its picture from other programs, so I can't read it.";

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
        let mut hidden = WDA_NONE.0;
        // SAFETY: the pointers are live locals.
        unsafe {
            GetWindowDisplayAffinity(window, &raw mut hidden).map_err(told)?;
            GetWindowRect(window, &raw mut place).map_err(told)?;
        }
        if hidden != WDA_NONE.0 {
            return Err(HIDDEN.into());
        }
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
                return Err(HIDDEN.into());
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
                if !super::panes::is_in_front(self.window, place) {
                    return Err(COVERED.into());
                }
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
    /// Whether each step is an event of its own. One event for all is faster, but some
    /// apps take it as one step.
    step_by_step: bool,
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
        let wheel = Self { window, at, before, step_by_step: false };
        // SAFETY: takes no pointers.
        unsafe { SetCursorPos(at.x, at.y) }.map_err(told)?;
        Ok(wheel)
    }

    /// Turns only while the mouse is where this put it and nothing covers the window, so
    /// it never scrolls something else and the person can take over.
    fn turn(&self, steps: i32) -> Result<(), String> {
        let mut now = POINT::default();
        let (events, size) = if self.step_by_step {
            (steps.unsigned_abs() as usize, steps.signum())
        } else {
            (1, steps)
        };
        let one = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: (-WHEEL_STEP * size) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    ..Default::default()
                },
            },
        };
        let all = vec![one; events];
        // SAFETY: the pointers are live locals with their true size.
        unsafe {
            GetCursorPos(&raw mut now).map_err(told)?;
            if super::panes::is_an_assistant(self.window) {
                return Err("That window now shows ChatGPT or Claude, which I don't read.".into());
            }
            if (now.x - self.at.x).abs() > 3 || (now.y - self.at.y).abs() > 3 {
                return Err("You moved the mouse, so I stopped.".into());
            }
            if GetAncestor(WindowFromPoint(now), GA_ROOT) != self.window {
                return Err(COVERED.into());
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

/// The window as [`picture::read`] uses it.
struct Watched {
    camera: Camera,
    wheel: Wheel,
    started: Instant,
}

static LOOKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LOOKT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static OCRT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static OCRN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
impl View for Watched {
    fn look(&mut self) -> Result<Picture, String> {
        let t = Instant::now();
        let r = self.camera.shoot();
        LOOKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LOOKT.fetch_add(t.elapsed().as_micros() as usize, std::sync::atomic::Ordering::Relaxed);
        r
    }
    fn turn(&mut self, steps: i32) -> Result<(), String> {
        self.wheel.turn(steps)
    }
    fn turn_step_by_step(&mut self) {
        self.wheel.step_by_step = true;
    }
    fn wait(&mut self, time: Duration) {
        thread::sleep(time);
    }
    fn now(&self) -> Duration {
        self.started.elapsed()
    }
}

type Read = Result<Vec<Word>, String>;

fn recognise(engine: &OcrEngine, strip: &Strip, LARGER: usize) -> windows::core::Result<Vec<Word>> {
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
            let (along, down) = (strip.left as f32, strip.down as f32);
            words.push(Word {
                text: word.Text()?.to_string(),
                left: real(place.X) + along,
                right: real(place.X + place.Width) + along,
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
                Ok(engine) => {
                    let t = Instant::now();
                    let r = recognise(engine, &strip, 2).map_err(told);
                    dump(&strip, &r, 2);
                    for x in [0usize; 0] {
                        dump(&strip, &recognise(engine, &strip, x).map_err(told), x)
                    }
                    OCRN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    OCRT.fetch_add(
                        t.elapsed().as_micros() as usize,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    r
                }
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
        if self.typist.stopped() {
            return Err("You stopped this.".into());
        }
        self.strips.send((strip, answer)).map_err(nobody)?;
        self.waiting.push_back(read);
        self.type_until(WAITING)
    }

    fn type_until(&mut self, waiting: usize) -> Result<(), String> {
        while self.waiting.len() > waiting {
            let Some(read) = self.waiting.pop_front() else { break };
            let words = read
                .recv_timeout(READING)
                .map_err(|_| "Windows' text recognition stopped answering.")??;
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
    println!("TRACE looks {LOOKS:?} {LOOKT:?}us ocr {OCRN:?} {OCRT:?}us from_screen?");
    // What was seen before the scrolling ended early is typed. After trouble with typing
    // or recognising, no more is, because that would leave a hole.
    let end = match read {
        Ok(end) => desk.type_until(0).map(|()| end),
        Err(Trouble::Desk(why)) => Err(why),
        Err(Trouble::Window(why)) => {
            Err(desk.type_until(0).err().map_or(why.clone(), |other| format!("{why} {other}")))
        }
    };
    let (source, target) = (from.name(), from.other().name());
    let end = end.map_err(|why| {
        let so_far = desk.typist.so_far();
        format!("{why} I had typed {so_far} into the {target} window.")
    })?;
    let count = desk.typist.finish()?;
    let how = match end {
        End::Still => "It didn't scroll, so its title and menus may be there too.",
        End::Scrolled => "I began at what was in view and went on until it scrolled no further.",
    };
    Ok(format!(
        "I read {count} from the picture of the {source} window and typed them into the {target} \
         one. {how} Reading a picture can mistake a letter, so check what matters."
    ))
}

enum Trouble {
    Window(String),
    Desk(String),
}

fn scroll_through<P: Page>(window: HWND, desk: &mut Desk<'_, P>) -> Result<End, Trouble> {
    let wheel = Wheel::over(window).map_err(Trouble::Window)?;
    let camera = Camera::new(window).map_err(Trouble::Window)?;
    let mut view = Watched { camera, wheel, started: Instant::now() };
    let mut in_desk = false;
    let end = picture::read(&mut view, |strip| desk.take(strip).inspect_err(|_| in_desk = true));
    end.map_err(|why| if in_desk { Trouble::Desk(why) } else { Trouble::Window(why) })
}

fn dump(strip: &Strip, words: &Read, scale: usize) {
    use std::io::Write as _;
    static RUN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let Ok(folder) = std::env::var("JARVIS_DUMP") else { return };
    RUN.get_or_init(|| {
        let _ = std::fs::create_dir_all(&folder);
        let mut out = std::fs::File::create(format!("{folder}/fonts.bin")).expect("f");
        let sheet = super::letters::Sheet::new().expect("sheet");
        let texts: Vec<String> = (33u8..127).map(|c| char::from(c).to_string()).collect();
        for font in [
            "Consolas", "Courier New", "Lucida Console", "Cascadia Mono", "Segoe UI", "Calibri",
            "Arial", "Times New Roman", "Verdana", "Tahoma", "Cambria",
        ] {
            for (size, quality) in [
                (128, 4u8),
                (13, 4),
                (14, 4),
                (15, 4),
                (13, 5),
                (14, 5),
                (15, 5),
                (13, 6),
                (14, 6),
                (15, 6),
            ] {
                let widths = sheet.widths(font, size, &texts);
                for ((text, p), w) in texts
                    .iter()
                    .zip(sheet.draw(
                        font,
                        size,
                        &texts,
                        windows::Win32::Graphics::Gdi::FONT_QUALITY(quality),
                    ))
                    .zip(widths)
                {
                    write!(out, "{font}\t{size}\t{quality}\t{text}\t{w}\n").expect("w");
                    out.write_all(&p.pixels).expect("w");
                }
            }
        }
        String::new()
    });
    let folder = format!("{folder}/{}", std::env::var("JARVIS_RUN").unwrap_or_default());
    let _ = std::fs::create_dir_all(&folder);
    let name = format!("{folder}/{:07}", strip.down);
    let mut file = std::fs::File::create(format!("{name}.pgm")).expect("file");
    write!(file, "P5\n# {}\n{} {}\n255\n", strip.left, strip.picture.width, strip.picture.height)
        .expect("w");
    file.write_all(&strip.picture.pixels).expect("w");
    let mut text = String::new();
    for w in words.as_ref().map_or(&[][..], |w| &w[..]) {
        text += &format!("{}\t{}\t{}\t{}\t{}\n", w.left, w.top, w.right, w.bottom, w.text);
    }
    std::fs::write(format!("{name}.{scale}.tsv"), text).expect("w");
}
