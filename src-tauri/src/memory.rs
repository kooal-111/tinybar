//! Lazy AI model cache, active-job guards, and idle RAM unloading.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use crate::asr::{load_asr_models, load_lid_model};
use crate::models::ModelManager;
use crate::translator::base_lang_code;

/// Snapshot of loaded AI models and process memory usage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RamStatus {
    pub models_loaded: bool,
    pub loaded_asr_packs: Vec<String>,
    pub loaded_tr_pairs: Vec<String>,
    pub process_ram_mb: f64,
    pub idle_seconds: u64,
}

#[derive(Default)]
struct LoadedState {
    asr: Option<(String, Arc<tinyasr::Models>)>,
    lid: Option<Arc<tinyasr::lid::Model>>,
    tr_core: Option<Arc<tinytranslate::SharedCore>>,
    translators: HashMap<(String, String), Arc<tinytranslate::Translator>>,
    last_used: Option<Instant>,
}

/// Owned RAII guard preventing idle or manual unloading while an async/threaded job is active.
pub struct OwnedJobGuard {
    runtime: Arc<AiRuntime>,
}

impl Drop for OwnedJobGuard {
    fn drop(&mut self) {
        self.runtime.active_jobs.fetch_sub(1, Ordering::AcqRel);
        self.runtime.touch();
    }
}

/// RAII guard preventing idle or manual unloading while an inference job is active.
pub struct JobGuard<'a> {
    runtime: &'a AiRuntime,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        self.runtime.active_jobs.fetch_sub(1, Ordering::AcqRel);
        self.runtime.touch();
    }
}

/// Coordinates lazy loading, caching, and RAM eviction for `tinyasr`, `tinylid`, and `tinytranslate`.
pub struct AiRuntime {
    models: Arc<ModelManager>,
    state: RwLock<LoadedState>,
    active_jobs: AtomicUsize,
}

impl AiRuntime {
    pub fn new(models: Arc<ModelManager>) -> Self {
        Self {
            models,
            state: RwLock::new(LoadedState::default()),
            active_jobs: AtomicUsize::new(0),
        }
    }

    pub fn model_manager(&self) -> &Arc<ModelManager> {
        &self.models
    }

    /// Updates the last-activity timestamp.
    pub fn touch(&self) {
        if let Ok(mut guard) = self.state.write() {
            guard.last_used = Some(Instant::now());
        }
    }

    /// Marks an inference job as active until the returned `JobGuard` is dropped.
    pub fn begin_job(&self) -> JobGuard<'_> {
        self.active_jobs.fetch_add(1, Ordering::AcqRel);
        self.touch();
        JobGuard { runtime: self }
    }

    /// Marks an inference job as active with an owned `Arc` guard suitable for worker threads / state structs.
    pub fn begin_owned_job(self: &Arc<Self>) -> OwnedJobGuard {
        self.active_jobs.fetch_add(1, Ordering::AcqRel);
        self.touch();
        OwnedJobGuard {
            runtime: Arc::clone(self),
        }
    }

    /// Returns a cached ASR model (+ optional LID model), loading them from disk if needed.
    pub fn get_or_load_asr(
        &self,
        lang: &str,
        threads: usize,
    ) -> Result<(Arc<tinyasr::Models>, Option<Arc<tinyasr::lid::Model>>), String> {
        self.touch();

        let (asr_path, vad_path, para_path) = self
            .models
            .asr_pack_for_lang(lang)
            .ok_or_else(|| {
                format!(
                    "ASR-модель для языка '{lang}' не установлена. Скачайте её в разделе «Модели»."
                )
            })?;

        let pack_key = asr_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.tzf")
            .to_string();

        let (cached_asr, cached_lid) = {
            let guard = self
                .state
                .read()
                .map_err(|_| "Состояние AI-движка повреждено (RwLock poisoned).".to_string())?;
            let asr = guard
                .asr
                .as_ref()
                .filter(|(k, _)| k == &pack_key)
                .map(|(_, m)| Arc::clone(m));
            let lid = guard.lid.as_ref().map(Arc::clone);
            (asr, lid)
        };

        let asr = match cached_asr {
            Some(m) => m,
            None => {
                info!(pack = %pack_key, threads, "loading ASR pack");
                let loaded = load_asr_models(&asr_path, &vad_path, para_path.as_deref(), threads)?;
                Arc::new(loaded)
            }
        };

        let lid = match cached_lid {
            Some(m) => Some(m),
            None => match self.models.lid_model_path() {
                Some(lid_path) => {
                    info!(path = %lid_path.display(), threads, "loading TinyLID");
                    let loaded = load_lid_model(&lid_path, &vad_path, threads)?;
                    Some(Arc::new(loaded))
                }
                None => None,
            },
        };

        {
            let mut guard = self
                .state
                .write()
                .map_err(|_| "Состояние AI-движка повреждено (RwLock poisoned).".to_string())?;
            guard.asr = Some((pack_key, Arc::clone(&asr)));
            if let Some(ref l) = lid {
                guard.lid = Some(Arc::clone(l));
            }
            guard.last_used = Some(Instant::now());
        }

        Ok((asr, lid))
    }

    /// Returns a cached directed translator (`src -> tgt`), sharing `Arc<SharedCore>` across pairs.
    pub fn get_or_load_translator(
        &self,
        src: &str,
        tgt: &str,
        threads: usize,
    ) -> Result<Arc<tinytranslate::Translator>, String> {
        self.touch();

        let src_base = base_lang_code(src).to_ascii_lowercase();
        let tgt_base = base_lang_code(tgt).to_ascii_lowercase();
        let key = (src_base.clone(), tgt_base.clone());

        let existing_core = {
            let guard = self
                .state
                .read()
                .map_err(|_| "Состояние AI-движка повреждено (RwLock poisoned).".to_string())?;
            if let Some(tr) = guard.translators.get(&key) {
                return Ok(Arc::clone(tr));
            }
            guard.tr_core.as_ref().map(Arc::clone)
        };

        let (core_path, src_emb, src_in, tgt_emb, tgt_out) = self
            .models
            .tr_files_for_pair(&src_base, &tgt_base)
            .ok_or_else(|| {
                format!(
                    "Модели перевода '{src_base} → {tgt_base}' не установлены. Скачайте их в разделе «Модели»."
                )
            })?;

        let core = match existing_core {
            Some(c) => c,
            None => {
                info!(path = %core_path.display(), "loading TinyTranslate core");
                let loaded = tinytranslate::SharedCore::from_file(&core_path)
                    .map_err(|e| format!("Не удалось загрузить core.ttpack: {e}"))?;
                Arc::new(loaded)
            }
        };

        info!(src = %src_base, tgt = %tgt_base, threads, "loading TinyTranslate pair");
        let mut tr = tinytranslate::Translator::load_with_core(
            Arc::clone(&core),
            src_emb,
            src_in,
            tgt_emb,
            tgt_out,
        )
        .map_err(|e| format!("Не удалось загрузить переводчик {src_base} → {tgt_base}: {e}"))?;
        tr.set_threads(threads.max(1));
        let tr = Arc::new(tr);

        {
            let mut guard = self
                .state
                .write()
                .map_err(|_| "Состояние AI-движка повреждено (RwLock poisoned).".to_string())?;
            if guard.tr_core.is_none() {
                guard.tr_core = Some(core);
            }
            guard.translators.insert(key, Arc::clone(&tr));
            guard.last_used = Some(Instant::now());
        }

        Ok(tr)
    }

    /// Unloads all cached models if no active jobs are running. Returns `false` if blocked by active jobs.
    pub fn unload_all(&self) -> bool {
        if self.active_jobs.load(Ordering::Acquire) > 0 {
            debug!("unload_all skipped: active jobs running");
            return false;
        }
        let Ok(mut guard) = self.state.write() else {
            return false;
        };
        if self.active_jobs.load(Ordering::Acquire) > 0 {
            return false;
        }
        guard.asr = None;
        guard.lid = None;
        guard.translators.clear();
        guard.tr_core = None;
        guard.last_used = None;
        info!("all AI models unloaded from RAM");
        true
    }

    /// Unloads cached models if `idle_minutes > 0`, no jobs are active, and idle time has elapsed.
    pub fn unload_if_idle(&self, idle_minutes: u64) -> bool {
        if idle_minutes == 0 {
            return false;
        }
        if self.active_jobs.load(Ordering::Acquire) > 0 {
            return false;
        }

        let threshold = Duration::from_secs(idle_minutes.saturating_mul(60));
        let Ok(mut guard) = self.state.write() else {
            return false;
        };
        if self.active_jobs.load(Ordering::Acquire) > 0 {
            return false;
        }

        let has_models = guard.asr.is_some()
            || guard.lid.is_some()
            || guard.tr_core.is_some()
            || !guard.translators.is_empty();
        if !has_models {
            return false;
        }

        let is_idle = guard
            .last_used
            .is_some_and(|t| t.elapsed() >= threshold);
        if !is_idle {
            return false;
        }

        guard.asr = None;
        guard.lid = None;
        guard.translators.clear();
        guard.tr_core = None;
        guard.last_used = None;
        info!(idle_minutes, "AI models unloaded after idle timeout");
        true
    }

    /// Returns the current model cache status and process working-set RAM in megabytes.
    pub fn status(&self) -> RamStatus {
        let Ok(guard) = self.state.read() else {
            return RamStatus {
                models_loaded: false,
                loaded_asr_packs: Vec::new(),
                loaded_tr_pairs: Vec::new(),
                process_ram_mb: crate::win32::current_process_ram_mb(),
                idle_seconds: 0,
            };
        };

        let loaded_asr_packs = guard
            .asr
            .as_ref()
            .map(|(k, _)| vec![k.clone()])
            .unwrap_or_default();

        let mut loaded_tr_pairs: Vec<String> = guard
            .translators
            .keys()
            .map(|(s, t)| format!("{s}->{t}"))
            .collect();
        loaded_tr_pairs.sort();

        let models_loaded = guard.asr.is_some()
            || guard.lid.is_some()
            || guard.tr_core.is_some()
            || !guard.translators.is_empty();

        let idle_seconds = guard.last_used.map_or(0, |t| t.elapsed().as_secs());

        RamStatus {
            models_loaded,
            loaded_asr_packs,
            loaded_tr_pairs,
            process_ram_mb: crate::win32::current_process_ram_mb(),
            idle_seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translator::{translate_stream_blocking, TranslateParams};
    use std::fs;
    use uuid::Uuid;

    fn temp_runtime() -> (AiRuntime, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("tinybar_mem_{}", Uuid::new_v4()));
        let mm = Arc::new(ModelManager::new_at(dir.clone()).expect("model manager"));
        (AiRuntime::new(mm), dir)
    }

    #[test]
    fn job_guard_blocks_unload_and_releases_on_drop() {
        let (rt, dir) = temp_runtime();
        let guard = rt.begin_job();
        assert!(!rt.unload_all());
        drop(guard);
        assert!(rt.unload_all());
        let st = rt.status();
        assert!(!st.models_loaded);
        assert!(st.process_ram_mb >= 0.0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn idle_unload_zero_never_unloads() {
        let (rt, dir) = temp_runtime();
        rt.touch();
        assert!(!rt.unload_if_idle(0));
        assert!(!rt.unload_if_idle(1)); // nothing loaded
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[ignore]
    async fn real_models_smoke() {
        let mm = Arc::new(ModelManager::new_default().expect("default model manager"));
        mm.download_starter_packs(|p| {
            if p.stage == "ready" || p.stage == "error" {
                println!(
                    "[{}] stage={} {:.1}% err={:?}",
                    p.pack_id, p.stage, p.percent, p.error
                );
            }
        })
        .await
        .expect("download starter packs");

        assert!(mm.is_starter_ready());

        let rt = AiRuntime::new(Arc::clone(&mm));

        let (asr_models, lid) = rt.get_or_load_asr("auto", 2).expect("load ASR + LID");
        assert!(lid.is_some());

        let mut sess_ru =
            tinyasr::Session::new(&asr_models, "ru", tinyasr::Options::default()).expect("ru session");
        sess_ru.set_context_phrases(&["TinyBar", "Tauri", "TypeScript", "Playwright"], 0.0);
        let _sess_en =
            tinyasr::Session::new(&asr_models, "en", tinyasr::Options::default()).expect("en session");

        // Verify Transcription + context biasing on real models
        let mut file_tr = tinyasr::Transcription::new(&asr_models, "ru", 2).expect("ru file transcription");
        file_tr.set_context_phrases(&["TinyBar", "Symphonia"], 0.0);
        file_tr.push(&vec![0.0_f32; 8_000]);
        file_tr.finish();
        let _ = file_tr.count();

        let tr_ru_en = rt.get_or_load_translator("ru", "en", 2).expect("load ru->en");
        let _tr_en_ru = rt.get_or_load_translator("en", "ru", 2).expect("load en->ru");

        let params = TranslateParams {
            src_lang: "ru".to_string(),
            tgt_lang: "en".to_string(),
            text: "Привет, <b>мир</b>!".to_string(),
            is_html: true,
            beam: 2,
            tone: "neutral".to_string(),
            speaker_gender: "neutral".to_string(),
            addressee_gender: "neutral".to_string(),
            plural_you: false,
        };
        let out = translate_stream_blocking(&tr_ru_en, &params.text, &params, |_| {});
        println!("ru->en html output: {out}");
        assert!(out.contains("<b>"), "missing <b> in {out:?}");
        assert!(out.contains("</b>"), "missing </b> in {out:?}");

        assert!(rt.status().models_loaded);
        assert!(rt.unload_all());
        assert!(!rt.status().models_loaded);
    }
}
