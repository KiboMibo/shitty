//! Quick Terminal lifecycle, IPC command handling, `quickGeometry` +
//! `quickRememberFrame`, and Wayland `iced_layershell` / floating fallback.

use std::path::PathBuf;

use iced::{Size, Subscription, Task, window};
use shitty_config::quick::{
    QuickFrame, default_quick_frame_path, load_quick_frame, parse_quick_geometry, save_quick_frame,
};

use crate::app::{App, Message as AppMessage, shellexpand};
use crate::ipc;
use crate::quick_hotkey;

#[derive(Clone, Debug)]
pub enum Message {
    Toggle,
    Show,
    Hide,
    ToggleFullscreen,
}

/// Spawn a quick-terminal companion process when `quickCompanion` is configured,
/// or mark quick mode ready on the current process.
pub fn spawn(app: &mut App, force_show: bool) {
    if let Some(companion_cfg) = &app.cfg.quick_companion
        && !companion_cfg.is_empty()
        && app.quick.child.is_none()
    {
        let resolved = PathBuf::from(shellexpand(companion_cfg));
        // Self-reference guard: never re-spawn ourselves with the same config.
        let same = std::fs::canonicalize(&resolved).ok()
            == std::fs::canonicalize(&app.config_path).ok();
        if !same && let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("-config").arg(&resolved).arg("-quick");
            if let Ok(child) = cmd.spawn() {
                app.quick.child = Some(child);
                app.quick.registered = true;
            }
        }
    }
    let _ = force_show;
}

/// Handle a quick-terminal IPC command (`shitty --toggle-quick`, portal, or SIGUSR2).
pub fn command(app: &mut App, cmd: ipc::Command) -> Task<AppMessage> {
    match cmd {
        ipc::Command::Register => {
            app.quick.registered = true;
            Task::none()
        }
        ipc::Command::Toggle => update(app, Message::Toggle),
        ipc::Command::Show => update(app, Message::Show),
        ipc::Command::Hide => update(app, Message::Hide),
        ipc::Command::Fullscreen => update(app, Message::ToggleFullscreen),
        ipc::Command::Ping => Task::none(),
    }
}

pub fn update(app: &mut App, msg: Message) -> Task<AppMessage> {
    let Some((&id, win)) = app.windows.iter().next() else {
        return Task::none();
    };
    let frame_path = default_quick_frame_path(&app.config_path);
    match msg {
        Message::Toggle => {
            if win.focused {
                update(app, Message::Hide)
            } else {
                update(app, Message::Show)
            }
        }
        Message::Show => {
            let mut tasks = vec![window::gain_focus(id)];
            let target = resolve_quick_frame(app, &frame_path, Size::new(1920.0, 1080.0));
            tasks.push(window::resize(id, Size::new(target.width as f32, target.height as f32)));
            Task::batch(tasks)
        }
        Message::Hide => {
            if app.cfg.quick_remember_frame
                && let Some(path) = &frame_path
            {
                let frame = QuickFrame {
                    x: win.position.x.round() as i32,
                    y: win.position.y.round() as i32,
                    width: win.inner_size.width.round().max(320.0) as u32,
                    height: win.inner_size.height.round().max(200.0) as u32,
                };
                let _ = save_quick_frame(path, &frame);
            }
            window::minimize(id, true)
        }
        Message::ToggleFullscreen => {
            crate::app::perform(app, id, crate::action::Action::Fullscreen)
        }
    }
}

fn resolve_quick_frame(app: &App, frame_path: &Option<PathBuf>, screen: Size) -> QuickFrame {
    let monitor = (screen.width as u32, screen.height as u32);
    if app.cfg.quick_remember_frame
        && let Some(path) = frame_path
        && let Some(saved) = load_quick_frame(path)
    {
        return quick_hotkey::clamp_frame(&saved, monitor);
    }
    let geom = parse_quick_geometry(&app.cfg.quick_geometry)
        .or_else(|| parse_quick_geometry("90%x75%+5%+10%"))
        .expect("default quickGeometry");
    quick_hotkey::resolve_geometry(&geom, monitor)
}

pub fn subscription(_app: &App) -> Subscription<AppMessage> {
    Subscription::none()
}
