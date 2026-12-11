//! Headset Autoswitch: one Windows program for SteelSeries Arctis headsets.
//! A native window hosting the local UI (WebView2), a tray icon and the local server, all in this one process.
//! Closing the window hides it to the tray; "Quit" ends everything. `--background` starts in the tray only.
#![windows_subsystem = "windows"]

mod autostart;
mod autoswitch;
mod config;
mod dsp;
mod headset;
mod hid;
mod i18n;
mod server;
mod setup;
mod standalone;
mod util;
mod vout;
mod winaudio;

use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use util::{data_file, read_json, write_json};
use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

enum UserEvent {
    Show,
    Menu(MenuEvent),
    Tray(TrayIconEvent),
    Language,
    /// The page's content height (CSS px): the window follows it.
    Fit(f64),
}

fn main() {
    // Elevated setup step (scripts/autoswitch-device.ps1): name the virtual cable "Headset Autoswitch 7.1" and exit.
    if std::env::args().any(|a| a == "--name-device") {
        std::process::exit(match name_device() { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } });
    }
    let background = std::env::args().any(|a| a == "--background");

    // One instance only: a second start just brings the window up. Same names as the earlier C# shell, so the two never run
    // together; a test instance on another PORT gets its own names.
    let suffix = std::env::var("PORT").map(|p| format!("-{p}")).unwrap_or_default();
    let (_mutex, show_event) = unsafe {
        let m = CreateMutexW(None, true, &HSTRING::from(format!("Local\\HeadsetAutoswitchApp{suffix}"))).expect("mutex");
        let first = GetLastError() != ERROR_ALREADY_EXISTS;
        let ev = CreateEventW(None, false, false, &HSTRING::from(format!("Local\\HeadsetAutoswitchShow{suffix}"))).expect("event");
        if !first {
            let _ = SetEvent(ev);
            return;
        }
        (m, ev)
    };

    if let Err(e) = server::start() {
        util::log(&e);
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let p = proxy.clone();
    let ev = show_event.0 as isize;
    std::thread::spawn(move || loop {
        unsafe { WaitForSingleObject(HANDLE(ev as _), INFINITE) };
        if p.send_event(UserEvent::Show).is_err() {
            return;
        }
    });
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = p.send_event(UserEvent::Menu(e));
    })));
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = p.send_event(UserEvent::Tray(e));
    }));

    // window (size/position remembered in window.json)
    let saved = read_json(&data_file("window.json"));
    let mut wb = WindowBuilder::new()
        .with_title("Headset Autoswitch")
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_min_inner_size(LogicalSize::new(420.0, 360.0))
        .with_inner_size(LogicalSize::new(560.0, 640.0))
        .with_visible(false);
    if let Some(s) = &saved {
        // The width is the user's; the height follows the content (UserEvent::Fit).
        if let (Some(w), Some(h)) = (s["w"].as_u64(), s["h"].as_u64()) {
            wb = wb.with_inner_size(PhysicalSize::new(w as u32, h as u32));
        }
    }
    let window = wb.build(&event_loop).expect("window");
    if let Some(s) = &saved {
        if let (Some(x), Some(y)) = (s["x"].as_i64(), s["y"].as_i64()) {
            let on_screen = window.available_monitors().any(|m| {
                let (p, z) = (m.position(), m.size());
                x >= p.x as i64 - 50 && y >= p.y as i64 - 10 && x < p.x as i64 + z.width as i64 - 50 && y < p.y as i64 + z.height as i64 - 50
            });
            if on_screen {
                window.set_outer_position(PhysicalPosition::new(x as i32, y as i32));
            }
        }
    }
    dark_title_bar(HWND(window.hwnd() as _));

    let url = format!("http://{}:{}/", server::HOST, server::port());
    let mut ctx = WebContext::new(Some(data_file("webview")));
    let base = url.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_url(&url)
        .with_background_color((11, 12, 16, 255))
        .with_devtools(false)
        // the window only ever shows the local UI
        .with_navigation_handler(move |u| u.starts_with(&base) || u.starts_with("data:") || u == "about:blank")
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_initialization_script("document.addEventListener('contextmenu', e => e.preventDefault());")
        // The page reports its content height ("fit:<px>") so the window can be sized to it.
        .with_ipc_handler({
            let p = proxy.clone();
            move |req: wry::http::Request<String>| {
                if let Some(h) = req.body().strip_prefix("fit:").and_then(|v| v.parse::<f64>().ok()) {
                    let _ = p.send_event(UserEvent::Fit(h));
                }
            }
        })
        .build(&window)
        .expect("webview");

    // tray
    let menu = Menu::new();
    let open = MenuItem::new(i18n::tr("tray.open"), true, None);
    let reload = MenuItem::new(i18n::tr("tray.reload"), true, None);
    let quit = MenuItem::new(i18n::tr("tray.quit"), true, None);
    let p = proxy.clone();
    i18n::on_change(move || {
        let _ = p.send_event(UserEvent::Language);
    });
    let _ = menu.append_items(&[&open, &reload, &PredefinedMenuItem::separator(), &quit]);
    let mut tb = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Headset Autoswitch").with_menu_on_left_click(false);
    if let Ok(i) = tray_icon::Icon::from_resource(1, None) {
        tb = tb.with_icon(i);
    }
    let _tray = tb.build().expect("tray");

    if !background {
        window.set_visible(true);
        window.set_focus();
    }
    let (open_id, reload_id, quit_id) = (open.id().clone(), reload.id().clone(), quit.id().clone());

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let show = |w: &tao::window::Window| {
            w.set_visible(true);
            w.set_minimized(false);
            w.set_focus();
        };
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                save_bounds(&window);
                window.set_visible(false); // closing hides to the tray
            }
            Event::UserEvent(UserEvent::Show) => show(&window),
            Event::UserEvent(UserEvent::Fit(h)) => {
                if !window.is_maximized() {
                    let scale = window.scale_factor();
                    let cur = window.inner_size().to_logical::<f64>(scale);
                    // Never taller than the screen it is on (minus room for the taskbar).
                    let max_h = window.current_monitor().map(|m| m.size().to_logical::<f64>(m.scale_factor()).height * 0.9).unwrap_or(900.0);
                    let want = h.clamp(360.0, max_h).round();
                    if (want - cur.height).abs() > 4.0 {
                        window.set_inner_size(LogicalSize::new(cur.width, want));
                    }
                }
            }
            Event::UserEvent(UserEvent::Language) => {
                open.set_text(i18n::tr("tray.open"));
                reload.set_text(i18n::tr("tray.reload"));
                quit.set_text(i18n::tr("tray.quit"));
            }
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. })) => show(&window),
            Event::UserEvent(UserEvent::Menu(e)) => {
                if e.id == open_id {
                    show(&window);
                } else if e.id == reload_id {
                    let _ = webview.reload();
                } else if e.id == quit_id {
                    // With a sound mode on, quitting stops the processing (sound goes straight to the device): say so first.
                    if vout::ready() && vout::sound_mode() != "normal" && !confirm_quit(HWND(window.hwnd() as _)) {
                        return;
                    }
                    save_bounds(&window);
                    server::quit();
                }
            }
            _ => {}
        }
    });
}

fn save_bounds(w: &tao::window::Window) {
    if !w.is_visible() || w.is_minimized() {
        return;
    }
    let (Ok(p), s) = (w.outer_position(), w.inner_size()) else { return };
    let _ = write_json(&data_file("window.json"), &serde_json::json!({ "x": p.x, "y": p.y, "w": s.width, "h": s.height, "max": w.is_maximized() }));
}

/// Dark title bar (Windows 10 20H1+ / 11) in the UI's colours.
fn dark_title_bar(hwnd: HWND) {
    let set = |attr: i32, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attr), &v as *const u32 as _, 4);
    };
    let rgb = |r: u32, g: u32, b: u32| r | (g << 8) | (b << 16);
    set(20, 1); // immersive dark mode
    set(35, rgb(20, 22, 29)); // caption colour (Windows 11)
    set(36, rgb(236, 238, 244)); // caption text
    set(34, rgb(38, 42, 54)); // border
}

fn name_device() -> util::Res<()> {
    let eps = winaudio::endpoints()?;
    let e = vout::pick_sink(&eps, None, None).ok_or("VB-CABLE is not installed")?;
    winaudio::name_in_store(&e.id, winaudio::SURROUND_NAME)?;
    println!("Named '{}' -> '{}'", e.label, winaudio::SURROUND_NAME);
    Ok(())
}

/// Yes / No before quitting while Headset Autoswitch processes the sound.
fn confirm_quit(owner: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO};
    let text = HSTRING::from(i18n::tr("quit.confirm"));
    let title = HSTRING::from(i18n::tr("quit.title"));
    unsafe { MessageBoxW(Some(owner), &text, &title, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND) == IDYES }
}
