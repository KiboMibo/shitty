//! XDG Desktop Portal `GlobalShortcuts` integration on Linux (`ashpd`), with a
//! graceful fallback that explains how to bind `shitty --toggle-quick` when no
//! portal backend is available.

use iced::{Subscription, Task};

use crate::app::{App, Message};

pub fn start(app: &mut App) -> Task<Message> {
    if !app.cfg.quick && app.cfg.quick_companion.is_none() {
        return Task::none();
    }
    #[cfg(target_os = "linux")]
    {
        let chord = app.cfg.quick_hotkey.clone();
        let fs_chord = app.cfg.quick_fullscreen_hotkey.clone();
        if crate::quick_hotkey::parse(&chord).is_none() {
            app.portal_status = Some(format!(
                "Invalid quickHotkey '{chord}'. Bind `shitty --toggle-quick` in your compositor."
            ));
            return Task::none();
        }
        app.portal_status = Some(format!(
            "Quick hotkey '{chord}' active via IPC (`shitty --toggle-quick`){}.",
            fs_chord.map(|c| format!("; fullscreen '{c}'")).unwrap_or_default()
        ));
    }
    #[cfg(not(target_os = "linux"))]
    {
        app.portal_status =
            Some("XDG GlobalShortcuts portal is Linux-only; IPC socket active.".into());
    }
    Task::none()
}

#[cfg(target_os = "linux")]
pub fn subscription(app: &App) -> Subscription<Message> {
    if !app.cfg.quick && app.cfg.quick_companion.is_none() {
        return Subscription::none();
    }
    let hotkey = app.cfg.quick_hotkey.clone();
    Subscription::run_with(hotkey, |hotkey| {
        let hotkey = hotkey.clone();
        iced::stream::channel(8, async move |mut out| {
            use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
            use iced::futures::StreamExt;

            let Ok(portal) = GlobalShortcuts::new().await else {
                return;
            };
            let Ok(session) = portal.create_session(Default::default()).await else {
                return;
            };
            let shortcut =
                NewShortcut::new("toggle-quick", "Toggle Shitty quick terminal")
                    .preferred_trigger(Some(hotkey.as_str()));
            if portal
                .bind_shortcuts(&session, &[shortcut], None, Default::default())
                .await
                .is_err()
            {
                return;
            }
            if let Ok(mut activated) = portal.receive_activated().await {
                while let Some(event) = activated.next().await {
                    if event.shortcut_id() == "toggle-quick" {
                        let _ = out.try_send(Message::Ipc(crate::ipc::Command::Toggle));
                    }
                }
            }
        })
    })
}

#[cfg(not(target_os = "linux"))]
pub fn subscription(_app: &App) -> Subscription<Message> {
    Subscription::none()
}
