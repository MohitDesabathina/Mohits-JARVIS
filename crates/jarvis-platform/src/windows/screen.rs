//! Reads a window that offers only a picture of its text, such as a remote desktop.
//!
//! It turns the mouse wheel over the window, finds how far the text moved, and has
//! Windows' own text recognition read the new rows. Pictures stay in memory, on this
//! computer. A window that keeps its picture from other programs is left alone.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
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
    GetLastInputInfo, INPUT, INPUT_0, INPUT_MOUSE, LASTINPUTINFO, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowDisplayAffinity,
    GetWindowRect, PW_RENDERFULLCONTENT, SetCursorPos, SetForegroundWindow, WDA_NONE,
    WindowFromPoint,
};
use windows::core::h;

use super::fonts::Sheet;
use super::told;
use crate::follow::{Differences, Follower, Goal};
use crate::letters::Letters;
use crate::picture::{self, End, NO_PLACE, Picture, Strip, View, Word, Writer};
use crate::retype::{self, Mark, Page, Spot, Typist};

/// Longer than recognising one page can take.
const READING: Duration = Duration::from_secs(30);
const READERS: usize = 3;
/// A browser may go to another page while it is read.
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// Pages that wait to be read, corrected or typed. More would only fill the memory.
const WAITING: usize = LEARNING + 14;
/// Pages that were read and are typed only after more were, because later pages can
/// correct what earlier ones taught about a letter.
const LEARNING: usize = 12;
const LARGER: usize = 2;
/// To check, letters are read in another size, so that both readings don't make all the
/// same mistakes.
const LARGER_TO_CHECK: usize = 3;
const BORDER: usize = 24;
const WHEEL_STEP: i32 = 120;

const NO_PICTURE: &str = "Windows couldn't take a picture of the window.";
const COVERED: &str = "Something covers the window that I was reading.";
const HIDDEN: &str = "That window keeps its picture from other programs, so I can't read it.";

const ASSISTANT: &str =
    "I can't tell that this window doesn't show ChatGPT or Claude, which I don't read.";
const STOPPED: &str = "You stopped this.";

/// Nobody may have used the mouse or keyboard for this long before scrolling goes on.
const HANDS_OFF: Duration = Duration::from_secs(3);
/// How long one run may wait for that in all.
const PAUSE: Duration = Duration::from_secs(600);
/// How long one run may wait in all for Windows to be unlocked, or for a question of its own
/// such as whether to allow a change to be answered.
const AWAY: Duration = Duration::from_secs(3600);
/// How long the window may stay covered when nobody uses the computer.
const COVER: Duration = Duration::from_secs(60);
/// What a window shows under the mouse may take this long to look as before.
const SETTLE: Duration = Duration::from_secs(3);
/// The same after Windows was locked. A remote desktop may have to connect again.
const SETTLE_AFTER_AWAY: Duration = Duration::from_secs(60);
/// How far the mouse may drift.
const DRIFT: i32 = 3;
/// How many lines may come before the ones that were typed.
const ABOVE: usize = 1_000_000;
/// The same for a text that JARVIS may not have typed, so that this ends soon.
const ABOVE_OTHER: usize = 3_000;
/// The same to go on typing, where the place should be in view.
const ABOVE_TO_GO_ON: usize = 300;

/// Refuses a window that keeps its picture from other programs.
fn check_open(window: HWND) -> Result<(), String> {
    let mut hidden = WDA_NONE.0;
    // SAFETY: the pointer is a live local.
    unsafe { GetWindowDisplayAffinity(window, &raw mut hidden) }.map_err(told)?;
    if hidden == WDA_NONE.0 { Ok(()) } else { Err(HIDDEN.into()) }
}

/// Whether Windows shows its lock screen or a question of its own instead of the desktop. No
/// program may use the mouse then, or see what the windows show.
fn is_away() -> bool {
    let mut now = POINT::default();
    // SAFETY: the pointer is a live local.
    unsafe { GetCursorPos(&raw mut now) }.is_err()
}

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
        check_open(window)?;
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
            return Err(NO_PICTURE.into());
        }
        check_open(self.window)?; // Or this may show what is behind it.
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

fn middle(window: HWND) -> Result<POINT, String> {
    let mut place = RECT::default();
    // SAFETY: the pointer is a live local.
    unsafe { GetWindowRect(window, &raw mut place) }.map_err(told)?;
    Ok(POINT {
        x: i32::midpoint(place.left, place.right),
        y: i32::midpoint(place.top, place.bottom),
    })
}

/// The mouse, held over the window. It goes back afterwards.
struct Wheel {
    window: HWND,
    at: POINT,
    before: POINT,
    /// Whether all of the window must be seen, and not only the place of the mouse.
    whole: bool,
    /// How long this has waited for the person so far.
    waited: Duration,
    /// How long it has waited for Windows to show the desktop.
    away: Duration,
    /// Whether the person has used the computer since it last showed the desktop again.
    used: bool,
    /// Whether each step is an event of its own. One event for all is faster, but some
    /// apps take it as one step.
    step_by_step: bool,
}

impl Wheel {
    fn over(window: HWND) -> Result<Self, String> {
        let (at, mut before) = (middle(window)?, POINT::default());
        // SAFETY: the pointer is a live local.
        unsafe {
            GetCursorPos(&raw mut before).map_err(told)?;
            // A remote desktop takes the wheel only in front. If Windows refuses, the
            // wheel still reaches most windows.
            let _ = SetForegroundWindow(window);
        }
        let wheel = Self {
            window,
            at,
            before,
            whole: false,
            waited: Duration::ZERO,
            away: Duration::ZERO,
            used: false,
            step_by_step: false,
        };
        // SAFETY: takes no pointers.
        unsafe { SetCursorPos(at.x, at.y) }.map_err(told)?;
        Ok(wheel)
    }

    /// Whether the mouse is where this put it.
    fn is_held(&self) -> bool {
        let mut now = POINT::default();
        // SAFETY: the pointer is a live local.
        unsafe { GetCursorPos(&raw mut now) }.is_ok()
            && (now.x - self.at.x).abs() <= DRIFT
            && (now.y - self.at.y).abs() <= DRIFT
    }

    /// Whether the window can be seen where that matters.
    fn is_clear(&self) -> bool {
        let mut place = RECT::default();
        // SAFETY: the pointer is a live local.
        unsafe {
            GetAncestor(WindowFromPoint(self.at), GA_ROOT) == self.window
                && (!self.whole
                    || GetWindowRect(self.window, &raw mut place).is_ok()
                        && super::panes::is_in_front(self.window, place))
        }
    }

    /// Puts the mouse back once nobody has used the computer for a moment. It leaves the
    /// window in front that the person chose, so nothing they type goes elsewhere.
    fn wait_for_hands_off(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let last_input = || {
            let mut info =
                LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
            // SAFETY: the pointer is a live local with its true size.
            unsafe { GetLastInputInfo(&raw mut info) }.as_bool().then_some(info.dwTime)
        };
        let (mut last, mut since) = (last_input(), Instant::now());
        let mut before = Instant::now();
        // If the person doesn't move the mouse, its place from before still counts.
        let mut held = true;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            let (away, passed) = (is_away(), before.elapsed());
            before += passed;
            if away {
                self.away += passed;
                self.used = false;
                since = Instant::now();
            } else {
                self.waited += passed;
            }
            if self.away > AWAY {
                return Err("Windows was locked for an hour, so I stopped.".into());
            }
            if self.waited > PAUSE {
                return Err("You used the computer for 10 minutes, so I stopped.".into());
            }
            let now = last_input();
            if now != last {
                (last, since) = (now, Instant::now());
                self.used = !away;
            }
            held &= away || self.is_held();
            if since.elapsed() >= HANDS_OFF {
                self.at = middle(self.window)?; // It may have been put elsewhere.
                if self.is_clear() {
                    let mut now = POINT::default();
                    // SAFETY: the pointer is a live local.
                    unsafe {
                        if !held && GetCursorPos(&raw mut now).is_ok() {
                            self.before = now;
                        }
                        if SetCursorPos(self.at.x, self.at.y).is_ok() {
                            return Ok(());
                        }
                    }
                } else if since.elapsed() >= COVER {
                    return Err(COVERED.into());
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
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
                return Err(ASSISTANT.into());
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
        // A mouse that the person has moved stays where it is.
        if self.is_held() {
            // SAFETY: takes no pointers. Fails only if Windows is locked.
            let _ = unsafe { SetCursorPos(self.before.x, self.before.y) };
        }
    }
}

/// The window as [`picture::read`] uses it.
struct Watched<'a> {
    camera: Camera,
    wheel: Wheel,
    started: Instant,
    stop: &'a AtomicBool,
    /// When a browser was last asked which page it shows.
    asked: Option<Rc<Cell<Instant>>>,
    /// What was last seen.
    seen: Option<Picture>,
}

impl<'a> Watched<'a> {
    fn new(window: HWND, is_browser: bool, stop: &'a AtomicBool) -> Result<Self, String> {
        let mut wheel = Wheel::over(window)?;
        // It may take a moment to come to the front.
        let started = Instant::now();
        while !wheel.is_clear() {
            if started.elapsed() > Duration::from_secs(1) {
                return Err(format!("{COVERED} Move that away, then ask again."));
            }
            thread::sleep(Duration::from_millis(20));
        }
        let camera = Camera::new(window)?;
        wheel.whole = camera.from_screen;
        let asked = is_browser.then(|| Rc::new(Cell::new(Instant::now())));
        Ok(Self { camera, wheel, started: Instant::now(), stop, asked, seen: None })
    }

    /// `scrolls` is whether the window did so before. `false` if nothing moved.
    fn go_to_beginning(&mut self, scrolls: bool) -> Result<bool, String> {
        // Some apps take many steps at once as one. And where the window was left doesn't
        // matter any more.
        (self.wheel.step_by_step, self.seen) = (true, None);
        let moved = picture::to_beginning(self)?;
        self.wheel.step_by_step = false;
        if scrolls && !moved { Err(picture::NOT_ANSWERING.into()) } else { Ok(moved) }
    }

    /// A window that is busy may not draw itself, so this tries for a moment.
    fn shoot(&self) -> Result<Picture, String> {
        let asked = Instant::now();
        loop {
            let picture = self.camera.shoot();
            let again = picture.as_ref().is_err_and(|why| why == NO_PICTURE)
                && asked.elapsed() < SETTLE
                && !self.stop.load(Ordering::Relaxed);
            if !again {
                return picture;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Lets the person use the computer, then goes on if the window still shows the same.
    fn pause(&mut self) -> Result<(), String> {
        let away = self.wheel.away;
        self.wheel.wait_for_hands_off(self.stop)?;
        let Some(before) = self.seen.take() else { return Ok(()) };
        let mut back = Instant::now();
        while back.elapsed() < if self.wheel.away > away { SETTLE_AFTER_AWAY } else { SETTLE } {
            if self.stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            match self.shoot() {
                Err(why) if why == COVERED || is_away() => {
                    self.wheel.wait_for_hands_off(self.stop)?;
                    back = Instant::now();
                }
                now => {
                    if !picture::moved(&before, &now?, before.whole()) {
                        return Ok(());
                    }
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        if self.wheel.away > away && !self.wheel.used {
            return Err(format!("{}: it changed while Windows was locked.", picture::LOST));
        }
        // It may show something else now, where turning the wheel could change things.
        Err("The window that I was reading changed while you used the computer, so I stopped."
            .into())
    }
}

impl View for Watched<'_> {
    fn look(&mut self) -> Result<Picture, String> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        if let Some(asked) = self.asked.as_ref().filter(|asked| asked.get().elapsed() > ASK_AGAIN) {
            if super::document::may_show_assistant(self.camera.window) {
                return Err(ASSISTANT.into());
            }
            asked.set(Instant::now());
        }
        let picture = match self.shoot() {
            Err(why) if why == COVERED => {
                self.pause()?;
                self.shoot()?
            }
            // What a window draws behind the lock screen may be old or empty.
            _ if is_away() => {
                self.pause()?;
                self.shoot()?
            }
            picture => picture?,
        };
        self.seen = Some(picture.clone());
        Ok(picture)
    }
    fn turn(&mut self, steps: i32) -> Result<(), String> {
        if !self.wheel.is_held() || !self.wheel.is_clear() {
            self.pause()?;
        }
        match self.wheel.turn(steps) {
            // Then nothing was turned.
            Err(_) if is_away() => {
                self.pause()?;
                self.wheel.turn(steps)?;
            }
            done => done?,
        }
        // What comes next looks different, and the reader finds out how far it moved.
        self.seen = None;
        Ok(())
    }
    fn turn_step_by_step(&mut self) {
        self.wheel.step_by_step = true;
    }
    fn wait(&mut self, time: Duration) {
        thread::sleep(time);
    }
    fn now(&self) -> Duration {
        // Waiting for the person isn't the window being slow.
        self.started.elapsed().saturating_sub(self.wheel.waited + self.wheel.away)
    }
}

type Read<T = Vec<Word>> = Result<T, String>;

fn recognise(engine: &OcrEngine, strip: &Strip, larger: usize) -> windows::core::Result<Vec<Word>> {
    let most = OcrEngine::MaxImageDimension()? as usize;
    let fits = strip.picture.width.max(strip.picture.height) * larger + BORDER * 2 <= most;
    let larger = if fits { larger } else { LARGER };
    let large = strip.picture.enlarged(larger, BORDER);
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
            let real = |large: f32| (large - BORDER as f32) / larger as f32;
            let (along, down) = (strip.left as f32, strip.down as f32);
            words.push(Word {
                text: word.Text()?.to_string(),
                left: real(place.X) + along,
                right: real(place.X + place.Width) + along,
                top: real(place.Y) + down,
                bottom: real(place.Y + place.Height) + down,
                space: None,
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
fn read_strips(strips: &Mutex<Receiver<(Strip, SyncSender<Read>)>>, larger: usize) {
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
                Ok(engine) => recognise(engine, &strip, larger).map_err(told),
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

/// Corrects what was read, page by page and in order, and sends one text for each.
fn correct_strips(strips: &Receiver<(Strip, Receiver<Read>)>, texts: &SyncSender<Read<String>>) {
    let mut letters = match Sheet::new() {
        Ok(sheet) => Letters::new(sheet),
        Err(why) => {
            let _ = texts.send(Err(why));
            return;
        }
    };
    let mut writer = Writer::default();
    let mut learned = VecDeque::new();
    // Sending fails once nobody waits any more, as after a stop.
    while let Ok((strip, read)) = strips.recv() {
        let stopped = |_| Err("Windows' text recognition stopped answering.".into());
        match read.recv_timeout(READING).unwrap_or_else(stopped) {
            Ok(words) => learned.push_back(letters.learn(&strip, words)),
            Err(why) => {
                let _ = texts.send(Err(why));
                return;
            }
        }
        if learned.len() > LEARNING {
            let text = learned.pop_front().map(|page| writer.write(letters.correct(page)));
            if texts.send(Ok(text.unwrap_or_default())).is_err() {
                return;
            }
        }
    }
    for page in learned {
        if texts.send(Ok(writer.write(letters.correct(page)))).is_err() {
            return;
        }
    }
}

/// Strips of a browser's page, until the browser has said again which page it shows.
struct Held<T>(VecDeque<(Instant, T)>);

impl<T> Held<T> {
    fn next_before(&mut self, checked: Instant) -> Option<T> {
        let was_checked = self.0.front().is_some_and(|(taken, _)| *taken <= checked);
        if was_checked { self.0.pop_front().map(|(_, strip)| strip) } else { None }
    }
}

/// Where the text goes that was read.
enum Use<'a, P: Page> {
    /// All of it is typed.
    Type(Typist<'a, P>),
    /// What comes after the text that was typed before is.
    GoOn(Box<Follower>, Typist<'a, P>),
    /// It is compared.
    Check(Box<Follower>),
}

impl<P: Page> Use<'_, P> {
    fn add(&mut self, text: &str) -> Result<(), String> {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        match self {
            Self::Type(typist) => typist.add(&units(text)),
            Self::GoOn(follower, typist) => {
                let rest = follower.add(text).map_err(no_place)?;
                type_rest(follower, typist, &units(&rest))
            }
            Self::Check(follower) => follower.add(text).map(drop),
        }
    }

    /// Nothing more comes.
    fn end(&mut self) -> Result<(), String> {
        match self {
            Self::Type(_) => Ok(()),
            Self::GoOn(follower, typist) => {
                let rest = follower.finish().map_err(no_place)?;
                type_rest(follower, typist, &rest.encode_utf16().collect::<Vec<_>>())?;
                if follower.reached_end() || follower.has_all() {
                    Ok(())
                } else {
                    Err(no_place(String::new()))
                }
            }
            Self::Check(follower) => follower.finish().map(drop),
        }
    }

    /// The place with what was typed, if nothing else changed there.
    fn held(&self) -> Result<Spot, String> {
        match self {
            Self::Type(typist) | Self::GoOn(_, typist) => typist.held(),
            Self::Check(_) => Err("Nothing was to be typed.".into()),
        }
    }

    fn so_far(&self) -> Option<String> {
        match self {
            Self::Type(typist) | Self::GoOn(_, typist) => Some(typist.so_far()),
            Self::Check(_) => None,
        }
    }
}

/// Types only if it is sure that this comes right after what is there.
fn type_rest<P: Page>(
    follower: &Follower,
    typist: &mut Typist<'_, P>,
    rest: &[u16],
) -> Result<(), String> {
    if rest.is_empty() {
        return Ok(());
    }
    if !follower.reached_end() {
        return Err(no_place(String::new()));
    }
    typist.add(rest)
}

fn no_place(why: String) -> String {
    let why = if why.is_empty() { why } else { format!("{why} ") };
    format!("{why}{NO_PLACE}, so I typed nothing after it.")
}

/// Uses strips in their order while others are still being read.
struct Desk<'a, P: Page> {
    readers: SyncSender<(Strip, SyncSender<Read>)>,
    /// `None` once there are no more.
    corrector: Option<SyncSender<(Strip, Receiver<Read>)>>,
    texts: Receiver<Read<String>>,
    /// How many texts are still to come.
    coming: usize,
    /// How many strips there were. A window that doesn't scroll gives one.
    taken: usize,
    text: Use<'a, P>,
    stop: &'a AtomicBool,
}

impl<'a, P: Page> Desk<'a, P> {
    fn new(text: Use<'a, P>, larger: usize, stop: &'a AtomicBool) -> Result<Self, String> {
        // Room for all that may wait, so that handing one over never blocks.
        let (readers, queue) = sync_channel(WAITING);
        let queue = Arc::new(Mutex::new(queue));
        for number in 0..READERS {
            let queue = Arc::clone(&queue);
            let reader = thread::Builder::new().name(format!("reader-{number}"));
            reader.spawn(move || read_strips(&queue, larger)).map_err(|error| error.to_string())?;
        }
        drop(queue); // So that sending fails if every reader is gone.
        let (corrector, strips) = sync_channel(WAITING);
        let (texts, ready) = sync_channel(WAITING);
        let correct = thread::Builder::new().name("corrector".into());
        correct
            .spawn(move || correct_strips(&strips, &texts))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            readers,
            corrector: Some(corrector),
            texts: ready,
            coming: 0,
            taken: 0,
            text,
            stop,
        })
    }

    fn take(&mut self, strip: Strip) -> Result<(), String> {
        let (answer, read) = sync_channel(1);
        self.type_until(WAITING - 1)?;
        let handed = self.readers.send((strip.clone(), answer)).is_ok()
            && self.corrector.as_ref().is_some_and(|next| next.send((strip, read)).is_ok());
        if !handed {
            // The corrector may have said why it stopped. Without more strips it ends.
            self.corrector = None;
            self.type_until(0)?;
            let why = self.texts.recv_timeout(READING).ok().and_then(Result::err);
            return Err(why.unwrap_or("Windows' text recognition didn't start.".into()));
        }
        self.coming += 1;
        self.taken += 1;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        self.corrector = None;
        self.type_until(0)?;
        self.text.end()
    }

    /// Types what is ready, and waits until no more than this are still to come.
    fn type_until(&mut self, coming: usize) -> Result<(), String> {
        let mut since = Instant::now();
        while self.coming > 0 {
            if self.stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            let wait = if self.coming > coming { 100 } else { 0 };
            match self.texts.recv_timeout(Duration::from_millis(wait)) {
                Ok(text) => {
                    self.text.add(&text?)?;
                    self.coming -= 1;
                    since = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) if wait == 0 => break,
                Err(RecvTimeoutError::Timeout) if since.elapsed() < READING * 2 => {}
                Err(_) => return Err("Windows' text recognition stopped answering.".into()),
            }
        }
        Ok(())
    }
}

/// Reads everything from here on and gives it to the desk.  `scrolls` is whether the
/// window did so before.
fn read_all<P: Page>(
    view: &mut Watched<'_>,
    desk: &mut Desk<'_, P>,
    scrolls: bool,
) -> Result<End, String> {
    // What was seen before the scrolling ended early is typed. After trouble with typing
    // or recognising, no more is, because that would leave a hole.
    match scroll_through(view, desk, scrolls) {
        Ok(end) => desk.finish().map(|()| end),
        Err(Trouble::Desk(why)) => Err(why),
        Err(Trouble::Window(why)) if why == STOPPED => Err(why),
        Err(Trouble::Window(why)) => {
            // SAFETY: takes no pointers.
            let in_front = unsafe { GetForegroundWindow() } == view.camera.window;
            let why = if why.contains(picture::NOT_ANSWERING) && !in_front {
                format!("{why} It may only scroll in front, so click it before you ask again.")
            } else {
                why
            };
            Err(picture::ended(why, desk.finish().err()))
        }
    }
}

/// Where typing begins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Begin {
    /// After what was typed before. The place should be in view.
    InView,
    /// The same, reading from the beginning.
    FromStart,
    /// At the cursor, because the target is empty or has other text.
    AtCursor,
}

/// Types what the window shows, after what an earlier run typed or else at the cursor.
pub fn type_what_shows<P: Page>(
    window: HWND,
    target: &P,
    from: Side,
    is_browser: bool,
    stop: &AtomicBool,
) -> Result<String, String> {
    let to = from.other();
    let before = target.length()?;
    let earlier = Spot::to_go_on(target)?;
    let known = String::from_utf16_lossy(&earlier.typed);
    let has_lines = !Follower::new(&known, Goal::GoOn, 0).is_empty();
    // It also serves for the check, so the mouse is taken only once.
    let mut view = Watched::new(window, is_browser, stop)?;
    let mut begin = if has_lines { Begin::InView } else { Begin::AtCursor };
    let mut searches = 0;
    let (desk, end) = loop {
        let follow = |goal, above| Box::new(Follower::new(&known, goal, above));
        let go_on = || Typist::new(target, earlier.clone(), to, stop);
        let text = match begin {
            Begin::InView => Use::GoOn(follow(Goal::GoOn, ABOVE_TO_GO_ON), go_on()?),
            Begin::FromStart => {
                let above = if earlier.is_ours { ABOVE } else { ABOVE_OTHER };
                Use::GoOn(follow(Goal::GoOnFromStart, above), go_on()?)
            }
            Begin::AtCursor => Use::Type(Typist::new(target, Spot::at_cursor(target)?, to, stop)?),
        };
        let mut desk = Desk::new(text, LARGER, stop)?;
        let go = |view: &mut Watched<'_>, again: bool| {
            if again {
                let spot = desk.text.held()?;
                let known = String::from_utf16_lossy(&spot.typed);
                let follower = Box::new(Follower::new(&known, Goal::GoOn, ABOVE_TO_GO_ON));
                let typist = Typist::new(target, spot, to, stop)?;
                desk = Desk::new(Use::GoOn(follower, typist), LARGER, stop)?;
                searches += 1;
            }
            read_all(view, &mut desk, again)
        };
        // Only what was typed helps to find a place again, not other text around it.
        let other = if begin == Begin::AtCursor { before } else { 0 };
        let length = || target.length().map(|now| now.saturating_sub(other));
        let end = picture::read_on(&mut view, go, length);
        // The place may be out of view: a stop leaves what was seen but not typed yet. If
        // nothing was typed, the text can be followed from its beginning. And if it isn't
        // there either, the target has other text.
        let lost = end.as_ref().is_err_and(|why| why.contains(NO_PLACE));
        if !lost || begin == Begin::AtCursor || target.length()? != before {
            break (desk, end);
        }
        // If nothing moves up, there is no more to see than before.
        begin = match view.go_to_beginning(desk.taken > 1) {
            Ok(true) if begin == Begin::InView => Begin::FromStart,
            Ok(_) => Begin::AtCursor,
            Err(also) => break (desk, end.map_err(|why| format!("{why} {also}"))),
        };
    };
    let goes_on = begin != Begin::AtCursor;
    let (source, target_name) = (from.name(), to.name());
    let end = end.map_err(|why| {
        let so_far = desk.text.so_far().unwrap_or_default();
        let grew = target.length().is_ok_and(|now| now > before);
        if why.contains(&so_far) {
            return retype::stopped(&why, grew); // The typist says so itself.
        }
        retype::stopped(&format!("{why} The {target_name} window has {so_far}."), grew)
    })?;
    let went_back = matches!(&desk.text, Use::GoOn(follower, _) if follower.went_back);
    let (Use::Type(typist) | Use::GoOn(_, typist)) = desk.text else {
        return Err("Nothing was to be typed.".into());
    };
    let spot = typist.held()?;
    let count = typist.finish()?;
    let grew = target.length()? > before;
    let how = match end {
        End::Still => {
            " It didn't scroll, so this is only what was in view, and its title and menus may be \
             there too."
        }
        End::Scrolled => "",
    };
    let done = if goes_on && !grew {
        format!("The {target_name} window has all of it already.")
    } else if went_back {
        format!(
            "The {target_name} window's text ended with other lines than the {source} window's, \
             so I went on after those, and a line may be there twice. The {target_name} window \
             now has {count}."
        )
    } else if goes_on {
        format!("I went on where the text ended. The {target_name} window now has {count}.")
    } else {
        format!(
            "I read {count} from the picture of the {source} window and typed them into the \
             {target_name} one{place}.{how}",
            place = spot.said()
        )
    };
    let done = match searches {
        0 => done,
        1 => format!("{done} On the way I lost my place once and found it again."),
        _ => format!("{done} On the way I lost my place and found it again."),
    };
    let went_on = searches > 0 || goes_on && grew;
    let found = check(&mut view, &spot.typed, end == End::Scrolled, stop);
    let found = found.map(|found| found.moved(spot.above()));
    retype::checked(&done, went_on, from, found)
}

/// Reads the window from its beginning and compares that with what was typed.
pub fn check_what_shows(
    window: HWND,
    typed: &[u16],
    from: Side,
    is_browser: bool,
    stop: &AtomicBool,
) -> Result<String, String> {
    let mut view = Watched::new(window, is_browser, stop)?;
    check(&mut view, typed, false, stop).map(|found| retype::compared(&found, from))
}

/// `scrolls` is whether the window did so before.
fn check(
    view: &mut Watched<'_>,
    typed: &[u16],
    scrolls: bool,
    stop: &AtomicBool,
) -> Result<Differences, String> {
    let follower = Follower::new(&String::from_utf16_lossy(typed), Goal::Check, ABOVE);
    if follower.is_empty() {
        return Err("There are only empty lines to check.".into());
    }
    let mut desk: Desk<'_, NoPage> =
        Desk::new(Use::Check(Box::new(follower)), LARGER_TO_CHECK, stop)?;
    view.go_to_beginning(scrolls)?;
    read_all(view, &mut desk, scrolls)?;
    let Use::Check(follower) = desk.text else { return Err("Nothing was compared.".into()) };
    Ok(follower.differences)
}

/// For a desk that types nothing.
enum NoPage {}

impl Page for NoPage {
    fn length(&self) -> Result<usize, String> {
        match *self {}
    }
    fn read(&self) -> Result<Vec<u16>, String> {
        match *self {}
    }
    fn insert(&self, _: &[u16], _: usize) -> Result<(), String> {
        match *self {}
    }
    fn cursor(&self, _: &[u16]) -> Result<Option<(usize, usize)>, String> {
        match *self {}
    }
    fn remember(&self, _: Mark) {
        match *self {}
    }
    fn remembered(&self) -> Option<Mark> {
        match *self {}
    }
}

enum Trouble {
    Window(String),
    Desk(String),
}

fn scroll_through<P: Page>(
    view: &mut Watched<'_>,
    desk: &mut Desk<'_, P>,
    scrolls: bool,
) -> Result<End, Trouble> {
    let (window, asked) = (view.camera.window, view.asked.clone());
    let mut held = Held(VecDeque::new());
    let mut trouble = None;
    let end = picture::read(view, scrolls, |strip| {
        held.0.push_back((Instant::now(), strip));
        let checked = asked.as_ref().map_or_else(Instant::now, |asked| asked.get());
        while let Some(strip) = held.next_before(checked) {
            desk.take(strip).inspect_err(|why| trouble = Some(why.clone()))?;
        }
        Ok(())
    });
    if let Some(why) = trouble {
        return Err(Trouble::Desk(why));
    }
    if end.as_ref().is_err_and(|why| why == ASSISTANT || why == STOPPED) {
        return end.map_err(Trouble::Window);
    }
    if asked.is_some() && super::document::may_show_assistant(window) {
        return Err(Trouble::Window(ASSISTANT.into()));
    }
    for (_, strip) in held.0 {
        desk.take(strip).map_err(Trouble::Desk)?;
    }
    end.map_err(Trouble::Window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_seen_after_the_last_check_is_held_back() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut held = Held([(after(10), 'a'), (after(20), 'b'), (after(40), 'c')].into());
        assert_eq!(held.next_before(after(5)), None);
        assert_eq!(held.next_before(after(30)), Some('a'));
        assert_eq!(held.next_before(after(30)), Some('b'));
        assert_eq!(held.next_before(after(30)), None);
        assert_eq!(held.0.len(), 1);
    }
}
