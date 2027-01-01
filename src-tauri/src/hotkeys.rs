use crate::storage::HotkeyConfig;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tracing::{info, warn};

pub const ACTION_QUICK_DICTATE: &str = "quick_dictate";
pub const ACTION_QUICK_DICTATE_EN: &str = "quick_dictate_en";
pub const ACTION_TRANSLATE_SELECTION: &str = "translate_selection";
pub const ACTION_OPEN_STUDIO: &str = "open_studio";
pub const ACTION_OCR_CAPTURE: &str = "ocr_capture";
pub const ACTION_LIVE_SUBTITLES: &str = "live_subtitles";

/// Registration status reported for each configured global shortcut.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyStatus {
    pub action: String,
    pub shortcut: String,
    pub registered: bool,
    pub conflict_reason: Option<String>,
}

/// Tracks active global shortcuts and their action mappings, plus scoped ephemeral modal keys (`Escape`/`Enter`).
#[derive(Default)]
pub struct HotkeyManager {
    registered: Vec<(String, String)>, // (action, normalized_shortcut)
    action_by_shortcut: HashMap<String, String>,
    ephemeral_registered: Vec<String>,
}

impl HotkeyManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `(action, shortcut)` pairs that are currently registered.
    pub fn registered_shortcuts(&self) -> Vec<(String, String)> {
        self.registered.clone()
    }

    /// Looks up the action bound to a normalized shortcut string.
    pub fn action_for_shortcut(&self, shortcut: &str) -> Option<&str> {
        let normalized = normalize_shortcut(shortcut);
        self.action_by_shortcut.get(&normalized).map(String::as_str)
    }

    /// Unregisters only scoped ephemeral modal shortcuts (`Escape` / `Enter`), leaving permanent hotkeys intact.
    pub fn clear_ephemeral_modal_keys(&mut self, app: &AppHandle) {
        if self.ephemeral_registered.is_empty() {
            return;
        }
        let gs = app.global_shortcut();
        for sc_str in self.ephemeral_registered.drain(..) {
            if let Ok(parsed) = sc_str.parse::<Shortcut>() {
                let _ = gs.unregister(parsed);
            }
        }
    }

    /// Registers scoped ephemeral `Escape` and/or `Enter` global shortcuts while a modal surface
    /// (floating dictation capsule or fullscreen OCR overlay) is active so the user can finish or
    /// cancel hands-free without stealing focus from the target application.
    pub fn set_ephemeral_modal_keys<F>(
        &mut self,
        app: &AppHandle,
        capture_escape: bool,
        capture_enter: bool,
        on_key: F,
    ) where
        F: Fn(&AppHandle, &'static str) + Send + Sync + 'static,
    {
        self.clear_ephemeral_modal_keys(app);
        if !capture_escape && !capture_enter {
            return;
        }

        let gs = app.global_shortcut();
        let cb = Arc::new(on_key);

        let candidates: [(bool, &'static str); 2] =
            [(capture_escape, "Escape"), (capture_enter, "Enter")];

        for (enabled, key_name) in candidates {
            if !enabled {
                continue;
            }
            let normalized = normalize_shortcut(key_name);
            if self.action_by_shortcut.contains_key(&normalized) {
                continue;
            }
            let Ok(parsed) = normalized.parse::<Shortcut>() else {
                continue;
            };
            let cb_key = Arc::clone(&cb);
            if let Err(err) = gs.on_shortcut(parsed, move |app_handle, _sc, event| {
                if event.state() == ShortcutState::Pressed {
                    cb_key(app_handle, key_name);
                }
            }) {
                warn!(
                    shortcut = %normalized,
                    "Не удалось временно перехватить модальную клавишу {key_name}: {err}"
                );
            } else {
                self.ephemeral_registered.push(normalized);
            }
        }
    }

    /// Unregisters all shortcuts previously registered by this manager (including ephemeral modal keys).
    pub fn unregister_all(&mut self, app: &AppHandle) {
        self.clear_ephemeral_modal_keys(app);
        let gs = app.global_shortcut();
        for (_action, sc_str) in self.registered.drain(..) {
            if let Ok(parsed) = sc_str.parse::<Shortcut>() {
                let _ = gs.unregister(parsed);
            }
        }
        self.action_by_shortcut.clear();
    }

    /// Replaces active global shortcuts with `cfg`, registering each shortcut independently
    /// so a conflict (e.g., PowerToys owning `Alt+Space`) never blocks the remaining ones.
    pub fn register_all<F>(
        &mut self,
        app: &AppHandle,
        cfg: &HotkeyConfig,
        on_action: F,
    ) -> Vec<HotkeyStatus>
    where
        F: Fn(&AppHandle, String, bool) + Send + Sync + 'static,
    {
        self.unregister_all(app);

        let gs = app.global_shortcut();
        let callback = Arc::new(on_action);
        let bindings = action_bindings(cfg);
        let mut seen_shortcuts: HashSet<String> = HashSet::new();
        let mut statuses = Vec::with_capacity(bindings.len());

        for (action, raw_shortcut) in bindings {
            let normalized = normalize_shortcut(&raw_shortcut);
            if normalized.is_empty() {
                statuses.push(HotkeyStatus {
                    action: action.to_string(),
                    shortcut: raw_shortcut,
                    registered: false,
                    conflict_reason: Some("Сочетание клавиш не задано.".to_string()),
                });
                continue;
            }

            if !seen_shortcuts.insert(normalized.clone()) {
                statuses.push(HotkeyStatus {
                    action: action.to_string(),
                    shortcut: normalized,
                    registered: false,
                    conflict_reason: Some(
                        "Дублирует другое сочетание клавиш в настройках TinyBar.".to_string(),
                    ),
                });
                continue;
            }

            let parsed = match normalized.parse::<Shortcut>() {
                Ok(sc) => sc,
                Err(err) => {
                    warn!(action, shortcut = %normalized, "Некорректное сочетание клавиш: {err}");
                    statuses.push(HotkeyStatus {
                        action: action.to_string(),
                        shortcut: normalized,
                        registered: false,
                        conflict_reason: Some(format!("Некорректный формат сочетания: {err}")),
                    });
                    continue;
                }
            };

            let cb = Arc::clone(&callback);
            let action_owned = action.to_string();
            match gs.on_shortcut(parsed, move |app_handle, _sc, event| {
                let is_pressed = event.state() == ShortcutState::Pressed;
                cb(app_handle, action_owned.clone(), is_pressed);
            }) {
                Ok(()) => {
                    info!(action, shortcut = %normalized, "Глобальное сочетание зарегистрировано");
                    self.registered.push((action.to_string(), normalized.clone()));
                    self.action_by_shortcut
                        .insert(normalized.clone(), action.to_string());
                    statuses.push(HotkeyStatus {
                        action: action.to_string(),
                        shortcut: normalized,
                        registered: true,
                        conflict_reason: None,
                    });
                }
                Err(err) => {
                    let reason = format_conflict_reason(&normalized, &err.to_string());
                    warn!(action, shortcut = %normalized, "{reason}");
                    statuses.push(HotkeyStatus {
                        action: action.to_string(),
                        shortcut: normalized,
                        registered: false,
                        conflict_reason: Some(reason),
                    });
                }
            }
        }

        statuses
    }
}

/// Maps `HotkeyConfig` fields into `(action_id, shortcut_string)` pairs.
pub fn action_bindings(cfg: &HotkeyConfig) -> Vec<(&'static str, String)> {
    vec![
        (ACTION_QUICK_DICTATE, cfg.quick_dictate.clone()),
        (ACTION_QUICK_DICTATE_EN, cfg.quick_dictate_en.clone()),
        (ACTION_TRANSLATE_SELECTION, cfg.translate_selection.clone()),
        (ACTION_OPEN_STUDIO, cfg.open_studio.clone()),
        (ACTION_OCR_CAPTURE, cfg.ocr_capture.clone()),
        (ACTION_LIVE_SUBTITLES, cfg.live_subtitles.clone()),
    ]
}

/// Normalizes a shortcut string into canonical `Ctrl+Alt+Shift+Super+<Key>` order.
pub fn normalize_shortcut(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_super = false;
    let mut key: Option<String> = None;

    for part in trimmed.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => has_ctrl = true,
            "alt" | "option" => has_alt = true,
            "shift" => has_shift = true,
            "super" | "win" | "windows" | "meta" | "cmd" | "command" => has_super = true,
            "space" => key = Some("Space".to_string()),
            "esc" | "escape" => key = Some("Escape".to_string()),
            "enter" | "return" => key = Some("Enter".to_string()),
            other => {
                if other.len() == 1 {
                    key = Some(other.to_ascii_uppercase());
                } else if let Some(rest) = other.strip_prefix('f') {
                    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                        key = Some(format!("F{rest}"));
                    } else {
                        key = Some(capitalize_first(part));
                    }
                } else {
                    key = Some(capitalize_first(part));
                }
            }
        }
    }

    let mut parts = Vec::with_capacity(5);
    if has_ctrl {
        parts.push("Ctrl".to_string());
    }
    if has_alt {
        parts.push("Alt".to_string());
    }
    if has_shift {
        parts.push("Shift".to_string());
    }
    if has_super {
        parts.push("Super".to_string());
    }
    if let Some(k) = key {
        parts.push(k);
    }

    parts.join("+")
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn format_conflict_reason(shortcut: &str, raw_err: &str) -> String {
    if shortcut.eq_ignore_ascii_case("Alt+Space") {
        format!(
            "Сочетание Alt+Space занято другим приложением (например, PowerToys Run). Выберите другое сочетание в настройках ({raw_err})."
        )
    } else {
        format!(
            "Не удалось зарегистрировать {shortcut}: возможно, сочетание занято другим приложением ({raw_err})."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_shortcut_canonical_order_and_aliases() {
        assert_eq!(normalize_shortcut("alt + space"), "Alt+Space");
        assert_eq!(normalize_shortcut("shift+control+d"), "Ctrl+Shift+D");
        assert_eq!(normalize_shortcut("win+alt+t"), "Alt+Super+T");
        assert_eq!(normalize_shortcut("  CTRL + alt + f9 "), "Ctrl+Alt+F9");
        assert_eq!(normalize_shortcut("esc"), "Escape");
        assert_eq!(normalize_shortcut("RETURN"), "Enter");
        assert_eq!(normalize_shortcut("   "), "");
    }

    #[test]
    fn action_bindings_cover_all_config_fields() {
        let cfg = HotkeyConfig::default();
        let bindings = action_bindings(&cfg);
        assert_eq!(bindings.len(), 6);
        assert_eq!(bindings[0], (ACTION_QUICK_DICTATE, "Alt+Space".to_string()));
        assert_eq!(
            bindings[1],
            (ACTION_QUICK_DICTATE_EN, "Alt+Shift+D".to_string())
        );
        assert_eq!(
            bindings[2],
            (ACTION_TRANSLATE_SELECTION, "Alt+T".to_string())
        );
        assert_eq!(
            bindings[3],
            (ACTION_OPEN_STUDIO, "Alt+Shift+Space".to_string())
        );
        assert_eq!(bindings[4], (ACTION_OCR_CAPTURE, "Alt+Shift+T".to_string()));
        assert_eq!(
            bindings[5],
            (ACTION_LIVE_SUBTITLES, "Alt+Shift+S".to_string())
        );
    }

    #[test]
    fn conflict_reason_mentions_powertoys_for_alt_space() {
        let reason = format_conflict_reason("Alt+Space", "already registered");
        assert!(reason.contains("PowerToys"));
        assert!(reason.contains("already registered"));

        let other = format_conflict_reason("Alt+T", "busy");
        assert!(other.contains("Alt+T"));
        assert!(other.contains("busy"));
    }
}
