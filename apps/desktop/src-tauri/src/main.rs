//! The desktop shell: a window, a tray icon and a shortcut around the engine.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_core::engine::{Engine, Interpreter, Snapshot, Understood};
use jarvis_core::store::Store;
use jarvis_mind::{Mind, Online, State as OnlineState};
use jarvis_platform::{
    Awake, EscapeTwice, ThisComputer, has_free_memory, is_escape_down, secret, set_secret,
};
use jarvis_voice::{Language, Progress, Voice};
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, async_runtime};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};

const STOP_SHORTCUT: &str = "Ctrl+Alt+Backspace";
const TALK_SHORTCUT: &str = "Ctrl+Alt+Space";
const SPEECH: &str = "speech_language";
/// The name of the NVIDIA key in the system's own store.
const NVIDIA_KEY: &str = "Mohits-JARVIS NVIDIA key";
const KEEP_AWAKE: &str = "keep_awake";
/// Failed notices before the window opens instead.
const MOST_NOTICES: usize = 5;
/// Given to a second launch, it closes the running JARVIS. For updates.
const QUIT: &str = "--quit";
/// How often Escape is looked at while an action runs, and how often for an action.
const KEY_CHECK: Duration = Duration::from_millis(30);
const ACTION_CHECK: Duration = Duration::from_millis(300);
/// How long an action may take to end before JARVIS closes.
const ENDING: Duration = Duration::from_secs(3);
const REMINDER_CHECK: Duration = Duration::from_secs(5);

/// The engine, or why it could not start. The window shows the reason, because a
/// release build has no console to print it to.
type Startup = Result<Arc<Engine>, String>;
/// Present while JARVIS keeps the computer awake.
type KeptAwake = Arc<Mutex<Option<Awake>>>;
/// Set to end a download.
#[derive(Clone, Default)]
struct StopDownload(Arc<AtomicBool>);
type Shared<'a> = State<'a, Startup>;
type Reply<T> = Result<T, String>;

/// What Gemma needs while it works, in megabytes, with some to spare for other apps.
const MIND_NEEDS: u64 = 3_500;

/// The model at NVIDIA if there is a key for it, and the one on this computer whenever that
/// one can't help.
struct BothMinds {
    online: Arc<Online>,
    local: LocalMind,
}
impl Interpreter for BothMinds {
    fn command(&self, text: &str, stopped: &dyn Fn() -> bool) -> Reply<Option<String>> {
        self.online.command_or(text, stopped, || self.local.command(text, stopped))
    }
}

struct LocalMind(Arc<Mind>);
impl Interpreter for LocalMind {
    fn command(&self, text: &str, stopped: &dyn Fn() -> bool) -> Reply<Option<String>> {
        if !self.0.is_loaded() && !has_free_memory(MIND_NEEDS) {
            return if self.0.is_installed() {
                Err("There isn't enough free memory to work out freer wording. Close an app, \
                    or use a command I know."
                    .into())
            } else {
                Ok(None)
            };
        }
        self.0.command(text, stopped)
    }
}

fn told(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn now_ms() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

/// Runs work that may touch the disk or start a program away from the window's
/// thread, so the interface never freezes.
async fn away<T: Send + 'static>(
    engine: Shared<'_>,
    work: impl FnOnce(&Arc<Engine>) -> jarvis_core::store::Result<T> + Send + 'static,
) -> Reply<T> {
    let engine = engine.as_ref().map_err(Clone::clone).map(Arc::clone)?;
    async_runtime::spawn_blocking(move || work(&engine)).await.map_err(told)?.map_err(told)
}

fn stop_everything(app: &AppHandle, engine: &Engine) -> jarvis_core::store::Result<()> {
    app.state::<Arc<Voice>>().cancel();
    let _ = app.emit("stopped", ()); // The interface stops talking. Fails only while closing.
    engine.stop_all().map(drop)
}

#[tauri::command]
async fn snapshot(engine: Shared<'_>) -> Reply<Snapshot> {
    away(engine, |engine| engine.snapshot()).await
}

#[tauri::command]
async fn submit(engine: Shared<'_>, text: String) -> Reply<()> {
    away(engine, move |engine| engine.submit(&text)).await
}

#[tauri::command]
async fn stop_all(app: AppHandle, engine: Shared<'_>) -> Reply<()> {
    away(engine, move |engine| stop_everything(&app, engine)).await
}

#[tauri::command]
async fn stop(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.stop(id)).await
}

#[tauri::command]
async fn approve(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.approve(id)).await
}

/// The languages to listen for. "automatic" is all of them.
fn languages(engine: &Engine) -> jarvis_core::store::Result<(String, Vec<Language>)> {
    let choice = engine.store().setting(SPEECH)?.unwrap_or_else(|| "automatic".into());
    let languages = match choice.as_str() {
        "english" => vec![Language::English],
        "hindi" => vec![Language::Hindi],
        "telugu" => vec![Language::Telugu],
        _ => Language::ALL.to_vec(),
    };
    Ok((choice, languages))
}

#[derive(Serialize)]
struct Speech {
    language: String,
    /// What is left to download before JARVIS can listen. 0 means it is ready.
    download_mb: u64,
}

#[tauri::command]
async fn speech(engine: Shared<'_>, voice: State<'_, Arc<Voice>>) -> Reply<Speech> {
    let voice = Arc::clone(&voice);
    away(engine, move |engine| {
        let (language, languages) = languages(engine)?;
        Ok(Speech { language, download_mb: voice.megabytes(&languages) })
    })
    .await
}

#[tauri::command]
async fn set_speech_language(engine: Shared<'_>, language: String) -> Reply<()> {
    if !["automatic", "english", "hindi", "telugu"].contains(&language.as_str()) {
        return Err("That language isn't available.".into());
    }
    away(engine, move |engine| engine.store().set_setting(SPEECH, &language)).await
}

#[tauri::command]
async fn install_speech(
    app: AppHandle,
    engine: Shared<'_>,
    voice: State<'_, Arc<Voice>>,
    stop: State<'_, StopDownload>,
) -> Reply<()> {
    let voice = Arc::clone(&voice);
    let stop = Arc::clone(&stop.0);
    stop.store(false, Ordering::SeqCst);
    away(engine, move |engine| {
        let (_, languages) = languages(engine)?;
        Ok(voice.install(&languages, &stop, |percent| {
            let _ = app.emit("download", percent); // Fails only while closing.
        }))
    })
    .await?
}

/// The megabytes left to download before freer wording is understood. 0 means it is ready.
#[tauri::command]
async fn mind(mind: State<'_, Arc<Mind>>) -> Reply<u64> {
    let mind = Arc::clone(&mind);
    async_runtime::spawn_blocking(move || mind.megabytes()).await.map_err(told)
}

#[tauri::command]
async fn install_mind(
    app: AppHandle,
    mind: State<'_, Arc<Mind>>,
    stop: State<'_, StopDownload>,
) -> Reply<()> {
    let (mind, stop) = (Arc::clone(&mind), Arc::clone(&stop.0));
    stop.store(false, Ordering::SeqCst);
    let install = move || {
        mind.install(&stop, |percent| {
            let _ = app.emit("download", percent); // Fails only while closing.
        })?;
        // Prepares it now, so the first request doesn't wait for that. If it can't, that
        // request says why.
        let _ = LocalMind(mind).command("hello", &|| stop.load(Ordering::SeqCst));
        Ok(())
    };
    async_runtime::spawn_blocking(install).await.map_err(told)?
}

/// Whether requests go to NVIDIA. The key itself never goes back to the window.
#[tauri::command]
fn online(online: State<'_, Arc<Online>>) -> &'static str {
    match online.state() {
        OnlineState::NoKey => "off",
        OnlineState::Ready => "on",
        OnlineState::Resting => "resting",
        OnlineState::Refused => "refused",
    }
}

/// Keeps a new key, or removes it if it is empty.
#[tauri::command]
fn set_online_key(online: State<'_, Arc<Online>>, key: String) -> Reply<()> {
    let key = key.trim();
    if key.is_empty() {
        set_secret(NVIDIA_KEY, None)?;
        online.set_key(None);
        return Ok(());
    }
    let is_plain = key.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if !key.starts_with("nvapi-") || !is_plain || key.len() > 200 {
        return Err("That isn't an NVIDIA key. It starts with nvapi-.".into());
    }
    set_secret(NVIDIA_KEY, Some(key))?;
    online.set_key(Some(key.into()));
    Ok(())
}

#[tauri::command]
fn stop_download(stop: State<'_, StopDownload>) {
    stop.0.store(true, Ordering::SeqCst);
}

/// Listens to one request and submits it, as if it was typed. False if nobody spoke
/// or it was stopped.
#[tauri::command]
async fn listen(app: AppHandle, engine: Shared<'_>, voice: State<'_, Arc<Voice>>) -> Reply<bool> {
    // Read first, so a stop from here on ends this request.
    let ticket = voice.ticket();
    let stops = engine.as_ref().map_err(Clone::clone)?.stops();
    let shows = |window: &tauri::WebviewWindow| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
    };
    if !app.get_webview_window("main").is_some_and(|window| shows(&window)) {
        return Ok(false); // Closed just after Talk was pressed.
    }
    let voice = Arc::clone(&voice);
    away(engine, move |engine| {
        let (_, languages) = languages(engine)?;
        let progress = |progress| {
            let level = match progress {
                Progress::Listening(level) => Some(level),
                Progress::Transcribing => None,
            };
            let _ = app.emit("hearing", level); // Fails only while closing.
        };
        let score = |text: &str| match engine.understands(text) {
            Understood::No => 0,
            Understood::Partly => 1,
            Understood::Yes => 2,
        };
        Ok(match voice.listen(ticket, &languages, progress, score) {
            Ok(Some(words)) => engine.submit_since(&words, stops).map(|()| true).map_err(told),
            Ok(None) => Ok(false),
            Err(error) => Err(error),
        })
    })
    .await?
}

#[tauri::command]
fn finish_listening(voice: State<'_, Arc<Voice>>) {
    voice.finish();
}

#[tauri::command]
async fn set_owner(engine: Shared<'_>, name: String) -> Reply<()> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() {
        return Err("Enter a name.".into());
    }
    away(engine, move |engine| engine.store().set_setting("owner", &name)).await
}

#[tauri::command]
async fn forget(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.store().forget(id)).await
}

#[tauri::command]
async fn delete_reminder(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.store().delete_reminder(id)).await
}

#[tauri::command]
async fn clear_history(engine: Shared<'_>) -> Reply<()> {
    away(engine, |engine| engine.store().clear_history()).await
}

#[tauri::command]
fn starts_with_computer(app: AppHandle) -> Reply<bool> {
    app.autolaunch().is_enabled().map_err(told)
}

#[tauri::command]
fn set_starts_with_computer(app: AppHandle, enabled: bool) -> Reply<()> {
    let launch = app.autolaunch();
    if enabled { launch.enable() } else { launch.disable() }.map_err(told)
}

#[tauri::command]
fn keeps_awake(awake: State<'_, KeptAwake>) -> bool {
    awake.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

#[tauri::command]
async fn set_keeps_awake(
    engine: Shared<'_>,
    awake: State<'_, KeptAwake>,
    enabled: bool,
) -> Reply<()> {
    let request = if enabled { Some(Awake::start()?) } else { None };
    let awake = Arc::clone(&awake);
    away(engine, move |engine| {
        let value = if enabled { "on" } else { "off" };
        engine.store().set_setting(KEEP_AWAKE, value)?;
        *awake.lock().unwrap_or_else(PoisonError::into_inner) = request;
        Ok(())
    })
    .await
}

/// On unless Mohit turned it off, because they expect JARVIS to stay reachable.
fn keep_awake(engine: &Engine) -> Option<Awake> {
    let wanted = engine.store().setting(KEEP_AWAKE).map_err(told);
    match wanted {
        Ok(Some(value)) if value == "off" => None,
        Ok(_) => Awake::start().map_err(|error| eprintln!("the computer may sleep: {error}")).ok(),
        Err(error) => {
            eprintln!("the keep-awake setting could not be read: {error}");
            None
        }
    }
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Each fails only if the window is closing, when there is nothing to show.
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Reports a failure, which Tauri's own notification plugin doesn't.
fn announce(app: &AppHandle, text: &str) -> Reply<()> {
    let mut notice = notify_rust::Notification::new();
    notice.summary("Reminder from JARVIS").body(text);
    // Windows accepts only the name of an installed app here.
    #[cfg(windows)]
    if !tauri::is_dev() {
        notice.app_id(&app.config().identifier);
    }
    #[cfg(not(windows))]
    let _ = app;
    notice.show().map(drop).map_err(told)
}

fn watch_reminders(app: AppHandle, engine: Arc<Engine>, mind: Arc<Mind>) {
    thread::spawn(move || {
        let mut failures = 0;
        loop {
            let due = engine.store().take_due();
            match due {
                Ok(due) => {
                    for reminder in &due {
                        if let Err(error) = announce(&app, &reminder.text) {
                            eprintln!("a reminder could not be announced: {error}");
                            failures += 1;
                            if failures > MOST_NOTICES {
                                // The window lists it as due, so it isn't lost.
                                failures = 0;
                                show(&app);
                            } else if let Err(error) = engine.store().announce_again(reminder.id) {
                                eprintln!("and it can't be tried again: {error}");
                            }
                        } else {
                            failures = 0;
                        }
                    }
                    if !due.is_empty() {
                        let _ = app.emit("changed", ());
                    }
                }
                Err(error) => eprintln!("reminders could not be read: {error}"),
            }
            mind.rest(); // Here, so it needs no thread of its own.
            thread::sleep(REMINDER_CHECK);
        }
    });
}

/// Escape pressed twice, in any window, stops an action. The looks in between are rare, and
/// only forget what was pressed before the action.
fn watch_escape(app: AppHandle, engine: Arc<Engine>) {
    thread::spawn(move || {
        let mut keys = EscapeTwice::default();
        loop {
            let is_twice = keys.look(is_escape_down(), Instant::now());
            if !engine.is_acting() {
                thread::sleep(ACTION_CHECK);
                continue;
            }
            if is_twice && let Err(error) = stop_everything(&app, &engine) {
                eprintln!("stop: {error}");
            }
            thread::sleep(KEY_CHECK);
        }
    });
}

/// A second launch shows the window, or closes JARVIS if it says so.
fn launched_again(app: &AppHandle, words: &[String]) {
    if !words.iter().any(|word| word == QUIT) {
        show(app);
        return;
    }
    let app = app.clone();
    // A thread of its own, so that the action can still use the window while it ends.
    thread::spawn(move || {
        if let Some(Ok(engine)) = app.try_state::<Startup>().as_deref() {
            if let Err(error) = stop_everything(&app, engine) {
                eprintln!("stop: {error}");
            }
            let start = Instant::now();
            while engine.is_acting() && start.elapsed() < ENDING {
                thread::sleep(KEY_CHECK);
            }
        }
        app.exit(0);
    });
}

fn start_engine(app: &AppHandle, minds: BothMinds) -> Startup {
    let folder = app.path().app_local_data_dir().map_err(told)?;
    let store = Store::open(&folder, now_ms).map_err(told)?;
    let handle = app.clone();
    Ok(Engine::new(store, Box::new(ThisComputer), Box::new(minds), move || {
        let _ = handle.emit("changed", ()); // Fails only while the app is closing.
    }))
}

fn set_up(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|word| word == QUIT) {
        std::process::exit(0); // Nothing was running, or this launch had ended already.
    }
    let folder = app.path().app_local_data_dir().unwrap_or_default();
    let mind = Arc::new(Mind::new(folder.join("mind")));
    app.manage(Arc::clone(&mind));
    let online = Arc::new(Online::new(secret(NVIDIA_KEY)));
    app.manage(Arc::clone(&online));
    let minds = BothMinds { online, local: LocalMind(Arc::clone(&mind)) };
    let engine = start_engine(app.handle(), minds);
    app.manage(engine.clone());
    let awake = engine.as_ref().ok().and_then(|engine| keep_awake(engine));
    app.manage::<KeptAwake>(Arc::new(Mutex::new(awake)));
    let voice = Arc::new(Voice::new(folder.join("speech")));
    app.manage(voice);
    app.manage(StopDownload::default());
    let Ok(engine) = engine else {
        if let Some(window) = app.get_webview_window("main") {
            window.set_title("JARVIS could not start")?;
        }
        return Ok(());
    };
    watch_reminders(app.handle().clone(), Arc::clone(&engine), mind);

    watch_escape(app.handle().clone(), Arc::clone(&engine));
    let stopper = Arc::clone(&engine);
    let shortcut = app.global_shortcut().on_shortcut(STOP_SHORTCUT, move |app, _, event| {
        if event.state == ShortcutState::Pressed
            && let Err(error) = stop_everything(app, &stopper)
        {
            eprintln!("stop: {error}");
        }
    });
    if let Err(error) = shortcut {
        // Another app may hold the keys. The Stop button and tray still work.
        eprintln!("the stop shortcut is unavailable: {error}");
    }
    let talk = app.global_shortcut().on_shortcut(TALK_SHORTCUT, |app, _, event| {
        if event.state == ShortcutState::Pressed {
            show(app);
            let _ = app.emit("talk", ()); // The interface listens, so its state stays true.
        }
    });
    if let Err(error) = talk {
        eprintln!("the talk shortcut is unavailable: {error}");
    }
    if let Err(error) = add_tray(app, engine) {
        // The window still works, and opening JARVIS again brings it back.
        eprintln!("the tray icon is unavailable: {error}");
    }
    Ok(())
}

fn add_tray(app: &tauri::App, engine: Arc<Engine>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open JARVIS", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "Stop everything", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("Mohit's JARVIS")
        .menu(&Menu::with_items(app, &[&open, &stop, &quit])?)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => show(app),
            "stop" => {
                if let Err(error) = stop_everything(app, &engine) {
                    eprintln!("stop: {error}");
                }
            }
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn main() {
    let result = tauri::Builder::default()
        // First, so a second launch shows the open window instead of failing.
        .plugin(tauri_plugin_single_instance::init(|app, words, _| launched_again(app, &words)))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(set_up)
        // A reloaded window doesn't know that it was listening.
        .on_page_load(|webview, page| {
            if page.event() == PageLoadEvent::Started
                && let Some(voice) = webview.try_state::<Arc<Voice>>()
            {
                voice.cancel();
            }
        })
        .on_window_event(|window, event| {
            // The microphone is on only while the window can say so.
            let gone = match event {
                WindowEvent::CloseRequested { .. } => true,
                WindowEvent::Resized(_) => window.is_minimized().unwrap_or(false),
                _ => false,
            };
            if gone && let Some(voice) = window.try_state::<Arc<Voice>>() {
                voice.cancel();
                let _ = window.emit("stopped", ()); // Fails only while closing.
            }
            // Closing the window keeps reminders running; the tray menu quits.
            // Without an engine there is no tray, so closing really closes.
            let started = window.try_state::<Startup>().is_some_and(|engine| engine.is_ok());
            if let WindowEvent::CloseRequested { api, .. } = event
                && started
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, submit, stop_all, stop, approve, speech, set_speech_language, install_speech,
            mind, install_mind, online, set_online_key, stop_download, listen, finish_listening,
            set_owner, forget, delete_reminder, clear_history, starts_with_computer,
            set_starts_with_computer, keeps_awake, set_keeps_awake
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("JARVIS could not start: {error}");
        std::process::exit(1);
    }
}
