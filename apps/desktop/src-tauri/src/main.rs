//! The desktop shell: a window, a tray icon and a shortcut around the engine.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jarvis_core::engine::{Engine, Snapshot};
use jarvis_core::intent::Route;
use jarvis_core::provider::{Claude, Codex};
use jarvis_core::store::Store;
use jarvis_platform::{Awake, ThisComputer};
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, async_runtime};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};
use tauri_plugin_notification::NotificationExt as _;

const STOP_SHORTCUT: &str = "Ctrl+Alt+Backspace";
const KEEP_AWAKE: &str = "keep_awake";
const REMINDER_CHECK: Duration = Duration::from_secs(5);

/// The engine, or why it could not start. The window shows the reason, because a
/// release build has no console to print it to.
type Startup = Result<Arc<Engine>, String>;
/// Present while JARVIS keeps the computer awake.
type KeptAwake = Arc<Mutex<Option<Awake>>>;
type Shared<'a> = State<'a, Startup>;
type Reply<T> = Result<T, String>;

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

#[tauri::command]
async fn snapshot(engine: Shared<'_>) -> Reply<Snapshot> {
    away(engine, |engine| engine.snapshot()).await
}

#[tauri::command]
async fn submit(engine: Shared<'_>, text: String) -> Reply<()> {
    away(engine, move |engine| engine.submit(&text)).await
}

#[tauri::command]
async fn stop_all(engine: Shared<'_>) -> Reply<()> {
    away(engine, |engine| engine.stop_all().map(drop)).await
}

#[tauri::command]
async fn stop(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.stop(id)).await
}

#[tauri::command]
async fn approve(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.approve(id)).await
}

#[tauri::command]
async fn resume(engine: Shared<'_>, id: i64) -> Reply<()> {
    away(engine, move |engine| engine.resume(id)).await
}

#[tauri::command]
async fn set_route(engine: Shared<'_>, route: Route) -> Reply<()> {
    away(engine, move |engine| engine.set_route(route)).await
}

#[tauri::command]
async fn set_provider(
    engine: Shared<'_>,
    name: String,
    allowed: bool,
    daily_calls: i64,
) -> Reply<()> {
    away(engine, move |engine| engine.store().set_provider(&name, allowed, daily_calls)).await
}

#[derive(Serialize)]
struct SignIn {
    name: String,
    /// `None` when the sign-in is good.
    problem: Option<String>,
}

#[tauri::command]
async fn check_sign_ins(engine: Shared<'_>) -> Reply<Vec<SignIn>> {
    away(engine, |engine| {
        let results = engine.check_sign_ins().into_iter();
        Ok(results.map(|(name, result)| SignIn { name, problem: result.err() }).collect())
    })
    .await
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

fn watch_reminders(app: AppHandle, engine: Arc<Engine>) {
    thread::spawn(move || {
        loop {
            let due = engine.store().take_due();
            match due {
                Ok(due) => {
                    for reminder in &due {
                        let notice = app.notification().builder();
                        let notice = notice.title("Reminder from JARVIS").body(&reminder.text);
                        if let Err(error) = notice.show() {
                            eprintln!("a reminder could not be announced: {error}");
                        }
                    }
                    if !due.is_empty() {
                        let _ = app.emit("changed", ());
                    }
                }
                Err(error) => eprintln!("reminders could not be read: {error}"),
            }
            thread::sleep(REMINDER_CHECK);
        }
    });
}

fn start_engine(app: &AppHandle) -> Startup {
    let folder = app.path().app_local_data_dir().map_err(told)?;
    let store = Store::open(&folder, now_ms).map_err(told)?;
    let handle = app.clone();
    Ok(Engine::new(
        store,
        vec![Box::new(Claude), Box::new(Codex)],
        Box::new(ThisComputer),
        Duration::from_secs(1),
        move || {
            let _ = handle.emit("changed", ()); // Fails only while the app is closing.
        },
    ))
}

fn set_up(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let engine = start_engine(app.handle());
    app.manage(engine.clone());
    let awake = engine.as_ref().ok().and_then(|engine| keep_awake(engine));
    app.manage::<KeptAwake>(Arc::new(Mutex::new(awake)));
    let Ok(engine) = engine else {
        if let Some(window) = app.get_webview_window("main") {
            window.set_title("JARVIS could not start")?;
        }
        return Ok(());
    };
    watch_reminders(app.handle().clone(), Arc::clone(&engine));

    let stopper = Arc::clone(&engine);
    let shortcut = app.global_shortcut().on_shortcut(STOP_SHORTCUT, move |_, _, event| {
        if event.state == ShortcutState::Pressed
            && let Err(error) = stopper.stop_all()
        {
            eprintln!("stop: {error}");
        }
    });
    if let Err(error) = shortcut {
        // Another app may hold the keys. The Stop button and tray still work.
        eprintln!("the stop shortcut is unavailable: {error}");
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
                if let Err(error) = engine.stop_all() {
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
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(set_up)
        .on_window_event(|window, event| {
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
            snapshot,
            submit,
            stop_all,
            stop,
            approve,
            resume,
            set_route,
            set_provider,
            check_sign_ins,
            set_owner,
            forget,
            delete_reminder,
            clear_history,
            starts_with_computer,
            set_starts_with_computer,
            keeps_awake,
            set_keeps_awake
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("JARVIS could not start: {error}");
        std::process::exit(1);
    }
}
