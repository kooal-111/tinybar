//! XDG GlobalShortcuts uses a private session bus connection per registration.
//! Dropping that connection retires all pending requests and the session,
//! including when the user replaces bindings during the permission prompt.
use super::*;
use crate::{commands::AppState, tray};
use futures_util::StreamExt;
use std::sync::Weak;
use std::time::Duration;
use tauri::Emitter;
use tokio::sync::{mpsc, oneshot};
use zbus::{
    zvariant::{OwnedObjectPath, OwnedValue, Value},
    Connection, Proxy,
};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
type Properties = HashMap<String, OwnedValue>;
type Shortcuts = Vec<(String, Properties)>;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Events = mpsc::UnboundedSender<(AppHandle, String, bool)>;

pub(crate) fn enabled() -> bool {
    cfg!(all(target_os = "linux", not(feature = "ci-smoke")))
        && (std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty())
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland")))
}

// Only show confirmed desktop assignments, also after changing UI language.
pub(crate) fn tray_keys(app: &AppHandle) -> Option<HotkeyConfig> {
    if !enabled() {
        return None;
    }
    let state = app.state::<AppState>();
    let statuses = state.hotkey_statuses.lock().ok()?;
    let key = |action: &str| {
        statuses
            .iter()
            .find(|s| s.registered && s.action == action)
            .map(|s| s.shortcut.clone())
            .unwrap_or_default()
    };
    Some(HotkeyConfig {
        quick_dictate: key(ACTION_QUICK_DICTATE),
        quick_dictate_en: key(ACTION_QUICK_DICTATE_EN),
        translate_selection: key(ACTION_TRANSLATE_SELECTION),
        open_studio: key(ACTION_OPEN_STUDIO),
        ocr_capture: key(ACTION_OCR_CAPTURE),
        live_subtitles: key(ACTION_LIVE_SUBTITLES),
    })
}

// The XDG shortcuts spec uses modifier names and case-sensitive XKB keysyms.
// Omit unknown preferences: the compositor still lets users choose a key.
fn trigger(shortcut: &str) -> Option<String> {
    let mut out = String::new();
    let mut keys = shortcut.split('+').peekable();
    while let Some(part) = keys.next() {
        if keys.peek().is_some() {
            out.push_str(match part {
                "Ctrl" => "CTRL+",
                "Alt" => "ALT+",
                "Shift" => "SHIFT+",
                "Super" => "LOGO+",
                _ => return None,
            });
            continue;
        }
        let lower = part.to_ascii_lowercase();
        out.push_str(match lower.as_str() {
            "space" | "comma" | "period" | "minus" | "equal" | "slash" | "semicolon"
            | "backslash" | "bracketleft" | "bracketright" => &lower,
            "enter" => "Return",
            "backspace" => "BackSpace",
            "pageup" => "Page_Up",
            "pagedown" => "Page_Down",
            "arrowleft" | "left" => "Left",
            "arrowright" | "right" => "Right",
            "arrowup" | "up" => "Up",
            "arrowdown" | "down" => "Down",
            "escape" | "home" | "end" | "delete" | "insert" | "tab" => part,
            _ if part.len() == 1 && part.as_bytes()[0].is_ascii_alphanumeric() => &lower,
            _ if part
                .strip_prefix('F')
                .is_some_and(|f| f.parse::<u8>().is_ok_and(|n| (1..=35).contains(&n))) =>
            {
                part
            }
            _ => return None,
        });
    }
    Some(out)
}

fn update(statuses: &[HotkeyStatus], assigned: Shortcuts) -> Vec<HotkeyStatus> {
    let mut result = statuses.to_vec();
    for s in &mut result {
        if !matches!(s.conflict, Some(HotkeyConflict::Pending)) {
            continue;
        }
        let label = assigned
            .iter()
            .find(|(id, _)| id == &s.action)
            .and_then(|(_, props)| props.get("trigger_description"))
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(label) = label {
            s.shortcut = label.to_owned();
            s.registered = true;
            s.conflict = None;
        } else {
            s.conflict = Some(HotkeyConflict::Unavailable);
        }
    }
    result
}

fn publish(app: &AppHandle, owner: Weak<()>, statuses: Vec<HotkeyStatus>) {
    // serialize with setup and save_settings, both of which first install Pending.
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if owner.upgrade().is_none() {
            return;
        }
        let state = handle.state::<AppState>();
        if let Ok(mut mgr) = state.hotkeys.lock() {
            mgr.registered = statuses
                .iter()
                .filter(|s| s.registered)
                .map(|s| (s.action.clone(), s.shortcut.clone()))
                .collect();
            mgr.action_by_shortcut = mgr
                .registered
                .iter()
                .map(|(action, key)| (normalize_shortcut(key), action.clone()))
                .collect();
        }
        if let Ok(mut out) = state.hotkey_statuses.lock() {
            *out = statuses.clone();
        }
        let _ = handle.emit("hotkeys:changed", &statuses);
        if let Some(keys) = tray_keys(&handle) {
            tray::refresh_tray_hotkeys(&handle, &keys);
        }
    });
}

fn token() -> String {
    format!("tinybar_{}", uuid::Uuid::new_v4().simple())
}

async fn request<B: serde::Serialize + zbus::zvariant::Type>(
    portal: &Proxy<'_>,
    name: &str,
    token: &str,
    args: &B,
) -> Result<Properties> {
    let conn = portal.connection();
    let sender = conn
        .unique_name()
        .ok_or("missing bus name")?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("{PATH}/request/{sender}/{token}");
    // Subscribe before calling. The portal may reply immediately on denial.
    let req = Proxy::new(
        conn,
        SERVICE,
        path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await?;
    let mut responses = req.receive_signal("Response").await?;
    let actual: OwnedObjectPath = portal.call(name, args).await?;
    if actual.as_str() != path {
        return Err("unexpected portal request path".into());
    }
    let msg = responses.next().await.ok_or("portal request closed")?;
    let (code, properties): (u32, Properties) = msg.body().deserialize()?;
    if code != 0 {
        return Err(format!("{name} declined ({code})").into());
    }
    Ok(properties)
}

async fn create(portal: &Proxy<'_>) -> Result<OwnedObjectPath> {
    let handle = token();
    let args = HashMap::from([
        ("handle_token", Value::from(handle.as_str())),
        ("session_handle_token", Value::from(token())),
    ]);
    let mut response = request(portal, "CreateSession", &handle, &(args,)).await?;
    // The portal spec explicitly defines session_handle as a string.
    let path = String::try_from(response.remove("session_handle").ok_or("missing session")?)?;
    Ok(path.try_into()?)
}

async fn listen(
    app: &AppHandle,
    statuses: &[HotkeyStatus],
    owner: &Weak<()>,
    tx: &Events,
) -> Result<()> {
    let (conn, session) = tokio::time::timeout(Duration::from_secs(10), async {
        let conn = Connection::session().await?;
        let portal = Proxy::new(&conn, SERVICE, PATH, INTERFACE).await?;
        let session = create(&portal).await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((conn, session))
    })
    .await??;
    let portal = Proxy::new(&conn, SERVICE, PATH, INTERFACE).await?;
    let session_proxy =
        Proxy::new(&conn, SERVICE, &session, "org.freedesktop.portal.Session").await?;
    let mut closed = session_proxy.receive_signal("Closed").await?;
    let mut owners = portal.receive_owner_changed().await?;
    // One ordered stream for both press and release, even for very short holds.
    let mut signals = portal.receive_all_signals().await?;
    let bindings: Vec<_> = statuses
        .iter()
        .filter(|s| matches!(s.conflict, Some(HotkeyConflict::Pending)))
        .map(|s| {
            let mut props = HashMap::from([(
                "description",
                Value::from(tray::shortcut_label(app, &s.action)),
            )]);
            if let Some(key) = trigger(&s.shortcut) {
                props.insert("preferred_trigger", Value::from(key));
            }
            (s.action.as_str(), props)
        })
        .collect();
    let handle = token();
    let args = (
        &session,
        bindings,
        "",
        HashMap::from([("handle_token", Value::from(handle.as_str()))]),
    );
    let mut reply = tokio::select! {
        _ = closed.next() => return Err("session closed during permission prompt".into()),
        _ = owners.next() => return Err("portal owner changed during permission prompt".into()),
        result = tokio::time::timeout(
            Duration::from_secs(120),
            request(&portal, "BindShortcuts", &handle, &args),
        ) => result??,
    };
    let assigned = Shortcuts::try_from(reply.remove("shortcuts").ok_or("missing assignments")?)?;
    let mut active = update(statuses, assigned);
    publish(app, owner.clone(), active.clone());
    let mut held = HashSet::new();
    loop {
        let msg = tokio::select! {
            _ = closed.next() => return Err("session closed".into()),
            _ = owners.next() => return Err("portal owner changed".into()),
            msg = signals.next() => msg.ok_or("portal disconnected")?,
        };
        let header = msg.header();
        let Some(member) = header.member() else {
            continue;
        };
        match member.as_str() {
            "Activated" | "Deactivated" => {
                let (path, id, _, _): (OwnedObjectPath, String, u64, Properties) =
                    msg.body().deserialize()?;
                if path != session || !active.iter().any(|s| s.registered && s.action == id) {
                    continue;
                }
                let pressed = member.as_str() == "Activated";
                let changed = if pressed {
                    held.insert(id.clone())
                } else {
                    held.remove(&id)
                };
                if changed {
                    tx.send((app.clone(), id, pressed))?;
                }
            }
            "ShortcutsChanged" => {
                let (path, assigned): (OwnedObjectPath, Shortcuts) = msg.body().deserialize()?;
                if path != session {
                    continue;
                }
                let next = update(statuses, assigned);
                for id in held.clone() {
                    if !next.iter().any(|s| {
                        s.registered
                            && s.action == id
                            && active
                                .iter()
                                .any(|a| a.action == id && a.shortcut == s.shortcut)
                    }) {
                        held.remove(&id);
                        tx.send((app.clone(), id, false))?;
                    }
                }
                active = next;
                publish(app, owner.clone(), active.clone());
            }
            _ => {}
        }
    }
}

pub(super) fn start(
    app: AppHandle,
    statuses: Vec<HotkeyStatus>,
    owner: Weak<()>,
    tx: Events,
) -> oneshot::Sender<()> {
    let (stop, cancelled) = oneshot::channel();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = cancelled => return,
            result = listen(&app, &statuses, &owner, &tx) => {
                if let Err(err) = result { warn!("Wayland global shortcuts unavailable: {err}"); }
            }
        }
        // End a pending push-to-talk session if the portal disappears mid-hold.
        for id in [ACTION_QUICK_DICTATE, ACTION_QUICK_DICTATE_EN] {
            let _ = tx.send((app.clone(), id.to_owned(), false));
        }
        publish(&app, owner, update(&statuses, Vec::new()));
    });
    stop
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> HotkeyStatus {
        HotkeyStatus {
            action: ACTION_QUICK_DICTATE.into(),
            shortcut: "Alt+Space".into(),
            registered: false,
            conflict: Some(HotkeyConflict::Pending),
            conflict_reason: None,
        }
    }

    #[test]
    fn xdg_keysym_names() {
        let defaults = action_bindings(&HotkeyConfig::default());
        for ((_, key), preferred) in defaults.into_iter().zip([
            "ALT+space",
            "ALT+SHIFT+d",
            "ALT+t",
            "ALT+SHIFT+space",
            "ALT+SHIFT+t",
            "ALT+SHIFT+s",
        ]) {
            assert_eq!(trigger(&key).as_deref(), Some(preferred));
        }
        assert_eq!(
            trigger("Ctrl+Shift+Super+F9").as_deref(),
            Some("CTRL+SHIFT+LOGO+F9")
        );
        assert_eq!(trigger("Ctrl+Enter").as_deref(), Some("CTRL+Return"));
        assert_eq!(trigger("Ctrl+Unknown"), None);
    }

    #[test]
    fn portal_assignments_use_real_trigger_and_keep_local_conflicts() {
        let mut duplicate = pending();
        duplicate.action = ACTION_OPEN_STUDIO.into();
        duplicate.conflict = Some(HotkeyConflict::Duplicate);
        let statuses = [pending(), duplicate];
        let props = HashMap::from([("trigger_description".to_string(), Value::from("Super+Z"))]);
        let payload = vec![(ACTION_QUICK_DICTATE, props)];
        let wire = OwnedValue::try_from(Value::from(payload)).unwrap();
        let received = Shortcuts::try_from(wire).unwrap();
        let result = update(&statuses, received);
        assert_eq!(result[0].shortcut, "Super+Z");
        assert!(result[0].registered && result[0].conflict.is_none());
        assert!(matches!(
            result[1].conflict,
            Some(HotkeyConflict::Duplicate)
        ));
        for assignments in [
            vec![],
            vec![(ACTION_QUICK_DICTATE.to_string(), Properties::new())],
        ] {
            let result = update(&statuses, assignments);
            assert!(!result[0].registered);
            assert!(matches!(
                result[0].conflict,
                Some(HotkeyConflict::Unavailable)
            ));
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires an isolated session bus without activation services"]
    async fn wayland_missing_portal() -> Result<()> {
        assert_eq!(std::env::var("TINYBAR_NO_PORTAL_TEST").as_deref(), Ok("1"));
        let conn = Connection::session().await?;
        let bus = zbus::fdo::DBusProxy::new(&conn).await?;
        assert!(!bus.name_has_owner(SERVICE.try_into()?).await?);
        let portal = Proxy::new(&conn, SERVICE, PATH, INTERFACE).await?;
        let err = tokio::time::timeout(Duration::from_secs(5), create(&portal))
            .await?
            .unwrap_err();
        assert!(err.to_string().contains("ServiceUnknown"), "{err}");
        let statuses = update(&[pending()], vec![]);
        assert!(matches!(
            statuses[0].conflict,
            Some(HotkeyConflict::Unavailable)
        ));
        Ok(())
    }
}
