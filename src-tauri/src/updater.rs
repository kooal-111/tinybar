//! In-app update checking and installation built on `tauri-plugin-updater`.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tracing::{info, warn};

/// Summary returned to the frontend when checking for a new GitHub Release update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub available: bool,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub status_message: String,
}

/// Progress event emitted during update download and installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProgressPayload {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub stage: String,
    pub error: Option<String>,
}

/// Checks the configured GitHub Releases `latest.json` endpoint for an available update.
///
/// If no `latest.json` manifest is published on the latest GitHub Release yet (e.g. `v0.1.0`),
/// gracefully returns `available: false` with a clear Russian message rather than failing loudly.
pub async fn check_for_update(app: &AppHandle) -> Result<AppUpdateInfo, String> {
    let current_version = app.package_info().version.to_string();

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use tauri_plugin_updater::UpdaterExt;

        let updater = match app.updater_builder().build() {
            Ok(u) => u,
            Err(err) => {
                warn!("updater initialization skipped: {err}");
                return Ok(AppUpdateInfo {
                    current_version: current_version.clone(),
                    available: false,
                    latest_version: None,
                    notes: None,
                    pub_date: None,
                    status_message: format!(
                        "Установлена версия v{current_version} (канал автообновлений не активен)."
                    ),
                });
            }
        };

        match updater.check().await {
            Ok(Some(update)) => {
                let latest = update.version.clone();
                let pub_date = update.date.map(|d| d.to_string());
                info!(current = %current_version, latest = %latest, "update available");
                Ok(AppUpdateInfo {
                    current_version,
                    available: true,
                    latest_version: Some(latest.clone()),
                    notes: update.body.clone(),
                    pub_date,
                    status_message: format!("Доступно обновление TinyBar v{latest}."),
                })
            }
            Ok(None) => Ok(AppUpdateInfo {
                current_version: current_version.clone(),
                available: false,
                latest_version: Some(current_version.clone()),
                notes: None,
                pub_date: None,
                status_message: format!("У вас установлена актуальная версия TinyBar v{current_version}."),
            }),
            Err(err) => {
                let raw = err.to_string();
                let lower = raw.to_ascii_lowercase();
                // Graceful handling when the current GitHub Release doesn't host latest.json yet or offline
                if lower.contains("404")
                    || lower.contains("not found")
                    || lower.contains("release")
                    || lower.contains("json")
                {
                    info!("latest.json not yet published on remote release ({raw}); reporting up-to-date");
                    Ok(AppUpdateInfo {
                        current_version: current_version.clone(),
                        available: false,
                        latest_version: Some(current_version.clone()),
                        notes: None,
                        pub_date: None,
                        status_message: format!(
                            "У вас установлена актуальная версия TinyBar v{current_version}."
                        ),
                    })
                } else {
                    Err(format!("Не удалось проверить обновления: {raw}"))
                }
            }
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        Ok(AppUpdateInfo {
            current_version: current_version.clone(),
            available: false,
            latest_version: None,
            notes: None,
            pub_date: None,
            status_message: format!("Установлена версия v{current_version}."),
        })
    }
}

/// Downloads, cryptographically verifies, and installs the pending update, emitting `updater:progress`.
pub async fn download_and_install_update(app: &AppHandle) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use tauri_plugin_updater::UpdaterExt;

        let _ = app.emit(
            "updater:progress",
            UpdateProgressPayload {
                downloaded_bytes: 0,
                total_bytes: 0,
                percent: 0.0,
                stage: "checking".to_string(),
                error: None,
            },
        );

        let updater = app
            .updater_builder()
            .build()
            .map_err(|e| format!("Не удалось инициализировать модуль обновлений: {e}"))?;

        let Some(update) = updater
            .check()
            .await
            .map_err(|e| format!("Ошибка поиска обновления: {e}"))?
        else {
            return Err("Новых обновлений не найдено.".to_string());
        };

        let mut downloaded: u64 = 0;
        let app_dl = app.clone();
        let app_fin = app.clone();

        update
            .download_and_install(
                move |chunk_len, content_len| {
                    downloaded = downloaded.saturating_add(chunk_len as u64);
                    let total = content_len.unwrap_or(0);
                    let pct = if total > 0 {
                        ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
                    } else {
                        50.0
                    };
                    let _ = app_dl.emit(
                        "updater:progress",
                        UpdateProgressPayload {
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                            percent: pct,
                            stage: "downloading".to_string(),
                            error: None,
                        },
                    );
                },
                move || {
                    let _ = app_fin.emit(
                        "updater:progress",
                        UpdateProgressPayload {
                            downloaded_bytes: 0,
                            total_bytes: 0,
                            percent: 100.0,
                            stage: "installing".to_string(),
                            error: None,
                        },
                    );
                },
            )
            .await
            .map_err(|e| {
                let msg = format!("Не удалось установить обновление: {e}");
                let _ = app.emit(
                    "updater:progress",
                    UpdateProgressPayload {
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(msg.clone()),
                    },
                );
                msg
            })?;

        let _ = app.emit(
            "updater:progress",
            UpdateProgressPayload {
                downloaded_bytes: 0,
                total_bytes: 0,
                percent: 100.0,
                stage: "done".to_string(),
                error: None,
            },
        );

        app.restart();
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = app;
        Err("Автообновление поддерживается только на настольных ОС.".to_string())
    }
}
