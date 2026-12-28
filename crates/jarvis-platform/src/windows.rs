//! Windows: apps, folders, windows and volume through documented system calls.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use jarvis_core::engine::OpenWindow;
use jarvis_core::intent::{Action, Assistant, Volume};
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IBindCtx,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, IEnumShellItems, IShellItem,
    KF_FLAG_DEFAULT, SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WM_CLOSE,
};
use windows::core::{BOOL, GUID, HSTRING, PCWSTR, PWSTR, w};

mod controls;
mod document;
mod fonts;
mod panes;
mod screen;
pub mod secrets;

use crate::names::{Target, owns_window, target};

const OPEN_WAIT: Duration = Duration::from_secs(6);
const CLOSE_WAIT: Duration = Duration::from_secs(4);

type Done = Result<String, String>;

/// Whether Escape is held down, or was pressed since the last look.
pub fn is_escape_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    // SAFETY: takes no pointers. The top bit means held down now, the lowest pressed since.
    unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) != 0 }
}

fn told(error: windows::core::Error) -> String {
    format!("Windows refused: {}", error.message())
}

/// COM for this thread, for as long as the value lives.
struct Com;

impl Com {
    fn start() -> Result<Self, String> {
        // SAFETY: paired with CoUninitialize in `drop`, on the same thread
        // because `Com` never leaves `run`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().map_err(told)?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

pub fn run(action: &Action, stop: &AtomicBool) -> Done {
    let _com = Com::start()?;
    match action {
        Action::Open(name) => open(name),
        Action::Close(name) => close(name),
        Action::Show(name) => show(name),
        Action::Press { control, app } => controls::press(control, app, stop),
        Action::Enter { text, field, app } => controls::enter(text, field, app, false, stop),
        Action::Replace { text, field, app } => controls::enter(text, field, app, true, stop),
        Action::Scroll { app, down } => controls::scroll(app, *down, stop),
        Action::Volume(change) => volume(*change),
        Action::Search(query) => search(query),
        Action::Ask { assistant, question } => ask(*assistant, question),
        Action::Remind { .. } | Action::Remember(_) | Action::Suggested(_) => {
            Err("The engine does this itself.".into())
        }
        Action::Retype(from) => panes::retype(*from, stop),
        Action::Compare(from) => panes::compare(*from, stop),
    }
}

/// The names of an app's buttons and fields.
pub fn controls_of(app: &str) -> Result<Vec<String>, String> {
    let _com = Com::start()?;
    controls::list(app)
}

/// Copies and frees a string that the shell allocated.
fn take(text: PWSTR) -> String {
    // SAFETY: the shell returned a valid, nul-terminated string that this
    // function now owns and frees once.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// In megabytes.
pub fn free_memory() -> Option<u64> {
    let mut memory =
        MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the pointer is a live local that says its own size.
    unsafe { GlobalMemoryStatusEx(&raw mut memory) }.ok()?;
    Some(memory.ullAvailPhys / 1_000_000)
}

pub fn app_called(name: &str) -> Option<String> {
    if let Some((label, _)) = known_folder(name) {
        return Some(label.into());
    }
    let _com = Com::start().ok()?;
    let names: Vec<_> = installed_apps().ok()?.into_iter().map(|app| app.name).collect();
    match target(name, &names) {
        Target::App(index) => Some(names[index].clone()),
        Target::Site(site, _) => Some(site.into()),
        Target::Several(_) | Target::None => None,
    }
}

/// Only the query goes in the address, with everything but letters and digits escaped.
fn search(query: &str) -> Done {
    let escaped: String = query
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    launch(&format!("https://www.google.com/search?q={escaped}"))?;
    Ok(format!("I searched the web for \"{query}\" in your browser."))
}

/// Hands a question over by the clipboard. The person pastes and sends it, so JARVIS
/// never operates the other app.
fn ask(assistant: Assistant, question: &str) -> Done {
    copy(question)?;
    let app = assistant.app();
    let site = match assistant {
        Assistant::ChatGpt => "https://chatgpt.com/",
        Assistant::Claude => "https://claude.ai/new",
    };
    let is_installed = installed_apps().is_ok_and(|apps| apps.iter().any(|each| each.name == app));
    let place = if is_installed {
        open(app)?;
        app.to_string()
    } else {
        launch(site)?;
        format!("{app}'s website")
    };
    Ok(format!("I opened {place} and copied your question. Press Ctrl+V there, then Enter."))
}

fn copy(text: &str) -> Result<(), String> {
    let text: Vec<u16> = text.encode_utf16().filter(|unit| *unit != 0).chain([0]).collect();
    let refused = |error| format!("I couldn't copy your question. {}", told(error));
    // SAFETY: the memory is as long as the text and is unlocked before Windows takes
    // it. If Windows doesn't take it, this frees it. The clipboard is always closed.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&text[..])).map_err(refused)?;
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err("I couldn't copy your question.".into());
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), target, text.len());
        let _ = GlobalUnlock(memory); // Reports "not locked", which is what is wanted.
        let opened = wait_until(Duration::from_secs(1), || OpenClipboard(None).is_ok());
        let result = if opened {
            let result = EmptyClipboard().and_then(|()| {
                SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))).map(drop)
            });
            let _ = CloseClipboard();
            result.map_err(refused)
        } else {
            Err("Another app is using the clipboard, so I couldn't copy your question.".into())
        };
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result
    }
}

struct App {
    name: String,
    id: String,
}

/// Everything in the Start menu, desktop and Store apps alike.
fn installed_apps() -> windows::core::Result<Vec<App>> {
    let mut apps = Vec::new();
    // SAFETY: COM is running, and every pointer is a live local or a constant.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        loop {
            let mut item = [None];
            let mut count = 0;
            items.Next(&mut item, Some(&raw mut count))?;
            let (1, [Some(item)]) = (count, item) else { return Ok(apps) };
            let text = |form: SIGDN| item.GetDisplayName(form).map(take);
            if let (Ok(name), Ok(id)) =
                (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING))
            {
                apps.push(App { name, id });
            }
        }
    }
}

fn launch(target: &str) -> Result<(), String> {
    let target = HSTRING::from(target);
    // SAFETY: both strings are nul-terminated and outlive the call.
    let code = unsafe {
        ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    // Documented: a value above 32 means success.
    if code.0 as usize > 32 { Ok(()) } else { Err("Windows couldn't open it.".into()) }
}

fn known_folder(name: &str) -> Option<(&'static str, GUID)> {
    let name = name.to_lowercase();
    let name = name.strip_suffix(" folder").unwrap_or(&name);
    Some(match name {
        "downloads" | "download" => ("Downloads", FOLDERID_Downloads),
        "documents" => ("Documents", FOLDERID_Documents),
        "desktop" => ("Desktop", FOLDERID_Desktop),
        "pictures" | "photos folder" => ("Pictures", FOLDERID_Pictures),
        "music" => ("Music", FOLDERID_Music),
        "videos" => ("Videos", FOLDERID_Videos),
        _ => return None,
    })
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn open(name: &str) -> Done {
    if let Some((label, id)) = known_folder(name) {
        // SAFETY: `id` is a live local; the returned string is freed by `take`.
        let path = unsafe { SHGetKnownFolderPath(&raw const id, KF_FLAG_DEFAULT, None) };
        launch(&take(path.map_err(told)?))?;
        let shown = wait_until(OPEN_WAIT, || {
            windows().iter().any(|w| w.program == "explorer" && w.title.starts_with(label))
        });
        return Ok(if shown {
            format!("Your {label} folder is open.")
        } else {
            format!("I asked Windows to open your {label} folder, but I can't see its window.")
        });
    }
    let apps = installed_apps().map_err(told)?;
    let names: Vec<_> = apps.iter().map(|app| app.name.clone()).collect();
    let app = match target(name, &names) {
        Target::App(index) => &apps[index],
        Target::Site(site, address) => {
            launch(address)?;
            return Ok(format!("I opened {site} in your browser."));
        }
        Target::None => return Err(format!("I can't find an app called \"{name}\".")),
        Target::Several(found) => {
            let list: Vec<_> = found.iter().take(6).map(|i| names[*i].as_str()).collect();
            return Err(format!("Which one do you mean: {}?", list.join(", ")));
        }
    };
    launch(&format!("shell:AppsFolder\\{}", app.id))?;
    let shown = wait_until(OPEN_WAIT, || !windows_of(&app.name).is_empty());
    Ok(if shown {
        format!("{} is open.", app.name)
    } else {
        format!("I started {}, but I can't see its window yet.", app.name)
    })
}

struct Window {
    handle: HWND,
    title: String,
    program: String,
}

/// The windows a person can see, without JARVIS's own.
fn windows() -> Vec<Window> {
    unsafe extern "system" fn add(handle: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector that `windows` passed in. It outlives the
        // enumeration, and nothing else uses it meanwhile.
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(handle);
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: see `add`. A failure leaves the list short, which reads as "not seen".
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)) };
    handles.into_iter().filter_map(describe).collect()
}

fn describe(handle: HWND) -> Option<Window> {
    let mut title = [0u16; 512];
    let mut process = 0;
    let mut cloaked = 0u32;
    // SAFETY: every pointer is a live local with its true size. A window that
    // has closed since makes these calls fail, not misbehave.
    unsafe {
        if !IsWindowVisible(handle).as_bool()
            || GetWindow(handle, GW_OWNER).is_ok()
            || handle == GetShellWindow()
        {
            return None;
        }
        let size = size_of::<u32>() as u32;
        let _ = DwmGetWindowAttribute(handle, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size);
        GetWindowThreadProcessId(handle, Some(&raw mut process));
        if cloaked != 0 || process == GetCurrentProcessId() {
            return None;
        }
        let length = usize::try_from(GetWindowTextW(handle, &mut title)).unwrap_or(0);
        let title = String::from_utf16_lossy(&title[..length]);
        (!title.is_empty()).then(|| Window { handle, title, program: program(process) })
    }
}

/// The program's file name without ".exe", in lower case, or "" if Windows won't say.
fn program(process: u32) -> String {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length are live locals, and the handle is
    // closed once, right after its only use.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return String::new();
        };
        let text = PWSTR(path.as_mut_ptr());
        let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, text, &raw mut length);
        let _ = CloseHandle(handle);
        if result.is_err() {
            return String::new();
        }
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn windows_of(app: &str) -> Vec<Window> {
    windows().into_iter().filter(|w| owns_window(app, &w.title, &w.program)).collect()
}

pub fn open_windows(app: Option<&str>) -> Vec<OpenWindow> {
    let all = app.map_or_else(windows, windows_of);
    // Every desktop has a few of these, and nobody means them.
    let hidden = ["textinputhost", "shellexperiencehost", "searchhost", "startmenuexperiencehost"];
    all.into_iter()
        .filter(|window| !hidden.contains(&window.program.as_str()))
        .map(|window| OpenWindow {
            // SAFETY: takes no pointers. A closed window just isn't minimized.
            is_minimized: unsafe { IsIconic(window.handle) }.as_bool(),
            title: window.title,
        })
        .collect()
}

/// Brings the app's front window forward, or opens the app if it has none.
fn show(name: &str) -> Done {
    let Some(window) = windows_of(name).into_iter().next() else { return open(name) };
    // SAFETY: neither takes pointers, and both only fail on a window that has closed.
    unsafe {
        if IsIconic(window.handle).as_bool() {
            let _ = ShowWindow(window.handle, SW_RESTORE); // Returns the earlier state.
        }
        let _ = SetForegroundWindow(window.handle); // The check below tells.
    }
    // SAFETY: takes nothing and returns a handle that is only compared.
    if wait_until(Duration::from_secs(2), || unsafe { GetForegroundWindow() } == window.handle) {
        Ok(format!("{name} is in front."))
    } else {
        Err(format!("Windows kept {name} behind. Click it on the taskbar."))
    }
}

/// Asks each window to close, as its X button does, so an app can still offer to
/// save. Nothing is ever ended by force.
fn close(name: &str) -> Done {
    let open = windows_of(name);
    if open.is_empty() {
        return Err(format!("I can't see an open window for \"{name}\"."));
    }
    // Ask every window, even if one refuses. A window that is already gone, or
    // belongs to a program running as administrator, returns an error.
    let ask = |window: &&Window| {
        // SAFETY: posting takes no pointers, and a stale handle is an error.
        unsafe { PostMessageW(Some(window.handle), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_err()
    };
    let refused = open.iter().filter(ask).count();
    if wait_until(CLOSE_WAIT, || windows_of(name).is_empty()) {
        return Ok(format!("{name} is closed."));
    }
    let left = windows_of(name).len();
    let why = if refused > 0 {
        "Windows doesn't let me close a program that runs as administrator."
    } else {
        "It may want you to save."
    };
    Ok(format!("I asked {name} to close, but {left} of its windows are still open. {why}"))
}

fn volume(change: Volume) -> Done {
    // SAFETY: COM is running, and a null event context is documented as allowed.
    let (level, muted) = unsafe {
        let set = || -> windows::core::Result<(f32, bool)> {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let none = std::ptr::null();
            let now = volume.GetMasterVolumeLevelScalar()?;
            match change {
                Volume::Mute => volume.SetMute(true, none)?,
                Volume::Unmute => volume.SetMute(false, none)?,
                Volume::Set(level) => {
                    volume.SetMasterVolumeLevelScalar(f32::from(level.min(100)) / 100.0, none)?;
                }
                Volume::Up => volume.SetMasterVolumeLevelScalar((now + 0.1).min(1.0), none)?,
                Volume::Down => volume.SetMasterVolumeLevelScalar((now - 0.1).max(0.0), none)?,
            }
            Ok((volume.GetMasterVolumeLevelScalar()?, volume.GetMute()?.as_bool()))
        };
        set().map_err(told)?
    };
    let state = if muted { ", muted" } else { "" };
    Ok(format!("The volume is at {:.0}%{state}.", level * 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::GetClipboardData;

    #[test]
    fn finds_installed_apps() {
        let _com = Com::start().expect("COM");
        let apps = installed_apps().expect("the Start menu");
        assert!(!apps.is_empty());
        assert!(apps.iter().all(|app| !app.id.is_empty()));
    }

    #[test]
    fn copies_text_in_any_script() {
        for text in ["What is recursion?", "क्रोम తెలుగు 🙂"] {
            copy(text).expect("copied");
            // SAFETY: the clipboard is open while its memory is read, then closed.
            let found = unsafe {
                OpenClipboard(None).expect("the clipboard");
                let data = GetClipboardData(u32::from(CF_UNICODETEXT.0)).expect("text");
                let found = PWSTR(GlobalLock(HGLOBAL(data.0)).cast()).to_string();
                let _ = GlobalUnlock(HGLOBAL(data.0));
                CloseClipboard().expect("closed");
                found
            };
            assert_eq!(found.expect("valid text"), text);
        }
    }

    #[test]
    fn an_unknown_app_is_an_error() {
        assert!(run(&Action::Open("no such app zzz".into()), &AtomicBool::new(false)).is_err());
        assert!(run(&Action::Show("no such app zzz".into()), &AtomicBool::new(false)).is_err());
        assert!(open_windows(Some("no such app zzz")).is_empty());
        assert!(run(&Action::Close("no such app zzz".into()), &AtomicBool::new(false)).is_err());
    }
}
