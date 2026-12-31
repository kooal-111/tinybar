//! Model catalog, atomic gzip extraction, validation, and resumable downloader.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use directories::ProjectDirs;
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tracing::{debug, info, warn};

use crate::translator::base_lang_code;

const ASR_BASE_URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
const TR_BASE_URL: &str = "https://raw.githubusercontent.com/dkaraush/tinytranslate/main/models/";

const STARTER_ASR_FILE: &str = "en-ru-uk.tzf";
const VAD_FILE: &str = "silero_vad.onnx";
const LID_FILE: &str = "tinylid.bin";
const PARA_FILE: &str = "tinypar.tpar";
const TR_CORE_FILE: &str = "core.ttpack";

const UNPACK_BUF_SIZE: usize = 64 * 1024;
const CONNECT_TIMEOUT_SECS: u64 = 30;
const READ_TIMEOUT_SECS: u64 = 90;

/// Single remote file mapping to a local uncompressed filename inside the models directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelFileSpec {
    pub remote_url: String,
    pub local_name: String,
}

/// Full catalog specification for a downloadable model pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPackSpec {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub lang_code: Option<String>,
    pub langs: Vec<String>,
    pub size_mb: f64,
    pub starter: bool,
    pub description: String,
    pub files: Vec<ModelFileSpec>,
}

/// UI-facing summary of a model pack and its installation state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPackInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub lang_code: Option<String>,
    pub size_mb: f64,
    pub installed: bool,
    pub starter: bool,
    pub description: String,
}

/// Progress event emitted while downloading and unpacking a model pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub pack_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub stage: String,
    pub error: Option<String>,
}

/// Validates that `name` is a safe single path component (no traversal, separators, drive prefixes, or NULs).
pub fn validate_local_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim().is_empty() {
        return Err("Имя файла модели не может быть пустым.".to_string());
    }
    if name != name.trim() {
        return Err(format!("Имя файла модели содержит лишние пробелы: '{name}'"));
    }
    if name.contains('\0') {
        return Err(format!("Имя файла модели содержит нулевой байт: '{name}'"));
    }
    if name.contains("..") || name.contains('/') || name.contains('\\') || name.contains(':') {
        return Err(format!("Недопустимое имя файла модели: '{name}'"));
    }
    if name == "." {
        return Err("Имя файла модели не может быть '.'.".to_string());
    }

    let path = Path::new(name);
    if path.is_absolute() {
        return Err(format!("Абсолютный путь недопустим для файла модели: '{name}'"));
    }

    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(format!("Имя файла модели должно быть одним сегментом: '{name}'")),
    }
}

/// Decompresses `gz_path` into a sibling `<dst_path>.tmp`, verifies non-empty output,
/// fsyncs the file, and atomically renames it to `dst_path`.
pub fn unpack_gzip_atomic(gz_path: &Path, dst_path: &Path) -> Result<u64, String> {
    if let Some(parent) = dst_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("Не удалось создать каталог {}: {e}", parent.display())
            })?;
        }
    }

    let mut tmp_name = OsString::from(dst_path.as_os_str());
    tmp_name.push(".tmp");
    let tmp_path = PathBuf::from(tmp_name);

    let result = (|| -> Result<u64, String> {
        let gz_file = File::open(gz_path).map_err(|e| {
            format!("Не удалось открыть архив {}: {e}", gz_path.display())
        })?;
        let mut decoder = GzDecoder::new(gz_file);

        let out_file = File::create(&tmp_path).map_err(|e| {
            format!("Не удалось создать временный файл {}: {e}", tmp_path.display())
        })?;
        let mut writer = BufWriter::with_capacity(UNPACK_BUF_SIZE, out_file);
        let mut buf = vec![0u8; UNPACK_BUF_SIZE];
        let mut total: u64 = 0;
        const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB safety cap

        loop {
            let n = decoder.read(&mut buf).map_err(|e| {
                format!("Ошибка распаковки gzip {}: {e}", gz_path.display())
            })?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > MAX_UNPACKED_BYTES {
                return Err(format!(
                    "Распакованный файл превышает лимит 256 МБ: {}",
                    dst_path.display()
                ));
            }
            writer.write_all(&buf[..n]).map_err(|e| {
                format!("Ошибка записи {}: {e}", tmp_path.display())
            })?;
        }

        if total == 0 {
            return Err(format!(
                "Распакованный файл пуст: {}",
                dst_path.display()
            ));
        }

        writer
            .flush()
            .map_err(|e| format!("Ошибка сброса буфера {}: {e}", tmp_path.display()))?;
        let file = writer
            .into_inner()
            .map_err(|e| format!("Ошибка финализации записи {}: {e}", tmp_path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Ошибка sync_all {}: {e}", tmp_path.display()))?;
        drop(file);

        fs::rename(&tmp_path, dst_path).map_err(|e| {
            format!(
                "Не удалось переименовать {} -> {}: {e}",
                tmp_path.display(),
                dst_path.display()
            )
        })?;
        Ok(total)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// Manages the local model directory, catalog metadata, installation checks, and downloads.
pub struct ModelManager {
    models_dir: PathBuf,
    cancel_flag: Arc<AtomicBool>,
}

impl ModelManager {
    /// Opens the default per-user models directory (`%LOCALAPPDATA%\TinyBar\models` on Windows),
    /// falling back to `./tinybar_models`.
    pub fn new_default() -> Result<Self, String> {
        let dir = ProjectDirs::from("dev", "tinybar", "TinyBar")
            .map(|p| p.data_local_dir().join("models"))
            .unwrap_or_else(|| PathBuf::from("tinybar_models"));
        Self::new_at(dir)
    }

    /// Opens a model manager rooted at `dir`, creating the directory if needed.
    pub fn new_at(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|e| {
            format!("Не удалось создать папку моделей {}: {e}", dir.display())
        })?;
        Ok(Self {
            models_dir: dir,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    /// Returns the complete catalog of starter and optional ASR & translation packs.
    pub fn catalog() -> Vec<ModelPackSpec> {
        let mut packs = vec![
            ModelPackSpec {
                id: "asr_en_ru_uk".to_string(),
                name: "ASR: EN / RU / UK".to_string(),
                kind: "asr".to_string(),
                lang_code: Some("en-ru-uk".to_string()),
                langs: vec!["en".to_string(), "ru".to_string(), "uk".to_string()],
                size_mb: 31.9,
                starter: true,
                description: "Распознавание речи для английского, русского и украинского языков."
                    .to_string(),
                files: vec![ModelFileSpec {
                    remote_url: format!("{ASR_BASE_URL}en-ru-uk.tzf.gz"),
                    local_name: STARTER_ASR_FILE.to_string(),
                }],
            },
            ModelPackSpec {
                id: "asr_vad".to_string(),
                name: "Silero VAD".to_string(),
                kind: "vad".to_string(),
                lang_code: None,
                langs: Vec::new(),
                size_mb: 1.85,
                starter: true,
                description: "Детектор речи для определения пауз и конца фразы.".to_string(),
                files: vec![ModelFileSpec {
                    remote_url: format!("{ASR_BASE_URL}silero_vad.onnx.gz"),
                    local_name: VAD_FILE.to_string(),
                }],
            },
            ModelPackSpec {
                id: "asr_lid".to_string(),
                name: "TinyLID".to_string(),
                kind: "lid".to_string(),
                lang_code: None,
                langs: Vec::new(),
                size_mb: 3.7,
                starter: true,
                description: "Автоматическое определение языка речи.".to_string(),
                files: vec![ModelFileSpec {
                    remote_url: format!("{ASR_BASE_URL}tinylid.bin.gz"),
                    local_name: LID_FILE.to_string(),
                }],
            },
            ModelPackSpec {
                id: "asr_para".to_string(),
                name: "TinyPar".to_string(),
                kind: "para".to_string(),
                lang_code: None,
                langs: Vec::new(),
                size_mb: 0.68,
                starter: true,
                description: "Расстановка абзацев и переносов строк после записи.".to_string(),
                files: vec![ModelFileSpec {
                    remote_url: format!("{ASR_BASE_URL}tinypar.tpar.gz"),
                    local_name: PARA_FILE.to_string(),
                }],
            },
        ];

        // Additional verified TinyASR packs.
        let optional_asr: &[(&str, &str, f64, &str)] = &[
            ("fr-de", "ASR: FR / DE", 30.8, "Французский и немецкий"),
            ("en-es-it-pt", "ASR: EN / ES / IT / PT", 30.7, "Английский, испанский, итальянский и португальский"),
            ("pl-cs-sk", "ASR: PL / CS / SK", 30.3, "Польский, чешский и словацкий"),
            ("nl-sv-no-da-is-af", "ASR: NL / SV / NO / DA / IS / AF", 36.5, "Нидерландский и скандинавские языки"),
            ("bg-sr-hr-bs-sl-mk", "ASR: BG / SR / HR / BS / SL / MK", 35.1, "Южнославянские языки"),
            ("tr-az", "ASR: TR / AZ", 29.9, "Турецкий и азербайджанский"),
            ("zh", "ASR: ZH", 35.5, "Китайский (мандарин)"),
            ("ja", "ASR: JA", 37.0, "Японский"),
            ("ko", "ASR: KO", 36.0, "Корейский"),
            ("ar", "ASR: AR", 29.8, "Арабский"),
            ("he", "ASR: HE", 36.1, "Иврит"),
            ("hi-mr-ur", "ASR: HI / MR / UR", 30.4, "Хинди, маратхи и урду"),
            ("vi", "ASR: VI", 35.1, "Вьетнамский"),
            ("id-ms", "ASR: ID / MS", 29.9, "Индонезийский и малайский"),
            ("ro-sq", "ASR: RO / SQ", 35.1, "Румынский и албанский"),
            ("hu-fi-et", "ASR: HU / FI / ET", 36.0, "Венгерский, финский и эстонский"),
            ("kk-ky", "ASR: KK / KY", 36.0, "Казахский и кыргызский"),
            ("uz", "ASR: UZ", 32.6, "Узбекский"),
            ("be", "ASR: BE", 35.1, "Белорусский"),
            ("el", "ASR: EL", 34.2, "Греческий"),
            ("fa", "ASR: FA", 34.2, "Персидский"),
            ("ka-hy", "ASR: KA / HY", 35.1, "Грузинский и армянский"),
            ("lt-lv", "ASR: LT / LV", 35.1, "Литовский и латышский"),
            ("th-lo", "ASR: TH / LO", 35.1, "Тайский и лаосский"),
            ("yue", "ASR: YUE", 37.9, "Кантонский"),
        ];

        for (slug, name, size_mb, desc) in optional_asr {
            let id = format!("asr_{}", slug.replace('-', "_"));
            let langs = slug.split('-').map(|s| s.to_string()).collect();
            packs.push(ModelPackSpec {
                id,
                name: (*name).to_string(),
                kind: "asr".to_string(),
                lang_code: Some((*slug).to_string()),
                langs,
                size_mb: *size_mb,
                starter: false,
                description: format!("Распознавание речи: {desc}."),
                files: vec![ModelFileSpec {
                    remote_url: format!("{ASR_BASE_URL}{slug}.tzf.gz"),
                    local_name: format!("{slug}.tzf"),
                }],
            });
        }

        // TinyTranslate shared core.
        packs.push(ModelPackSpec {
            id: "tr_core".to_string(),
            name: "Переводчик: ядро".to_string(),
            kind: "translate_core".to_string(),
            lang_code: None,
            langs: Vec::new(),
            size_mb: 24.0,
            starter: true,
            description: "Общее ядро нейронного переводчика TinyTranslate.".to_string(),
            files: vec![ModelFileSpec {
                remote_url: format!("{TR_BASE_URL}core.ttpack.gz"),
                local_name: TR_CORE_FILE.to_string(),
            }],
        });

        // Starter + optional TinyTranslate language packs.
        let tr_langs: &[(&str, &str, bool, f64)] = &[
            ("ru", "Русский", true, 10.0),
            ("en", "Английский", true, 10.0),
            ("uk", "Украинский", false, 10.0),
            ("de", "Немецкий", false, 10.0),
            ("fr", "Французский", false, 10.0),
            ("es", "Испанский", false, 10.0),
            ("it", "Итальянский", false, 10.0),
            ("pt", "Португальский", false, 10.0),
            ("pl", "Польский", false, 10.0),
            ("cs", "Чешский", false, 10.0),
            ("nl", "Нидерландский", false, 10.0),
            ("tr", "Турецкий", false, 10.0),
            ("zh", "Китайский", false, 10.0),
            ("ja", "Японский", false, 10.0),
            ("ko", "Корейский", false, 10.0),
            ("ar", "Арабский", false, 10.0),
            ("he", "Иврит", false, 10.0),
            ("vi", "Вьетнамский", false, 10.0),
            ("id", "Индонезийский", false, 10.0),
            ("fa", "Персидский", false, 10.0),
            ("ro", "Румынский", false, 10.0),
            ("sr", "Сербский", false, 10.0),
            ("uz", "Узбекский", false, 10.0),
        ];

        for (code, label, starter, size_mb) in tr_langs {
            packs.push(ModelPackSpec {
                id: format!("tr_{code}"),
                name: format!("Перевод: {} ({})", label, code.to_ascii_uppercase()),
                kind: "translate_lang".to_string(),
                lang_code: Some((*code).to_string()),
                langs: vec![(*code).to_string()],
                size_mb: *size_mb,
                starter: *starter,
                description: format!("Языковой пакет перевода: {label}."),
                files: vec![
                    ModelFileSpec {
                        remote_url: format!("{TR_BASE_URL}{code}.ttpack.gz"),
                        local_name: format!("{code}.ttpack"),
                    },
                    ModelFileSpec {
                        remote_url: format!("{TR_BASE_URL}{code}_in.ttpack.gz"),
                        local_name: format!("{code}_in.ttpack"),
                    },
                    ModelFileSpec {
                        remote_url: format!("{TR_BASE_URL}{code}_out.ttpack.gz"),
                        local_name: format!("{code}_out.ttpack"),
                    },
                ],
            });
        }

        packs
    }

    fn is_file_installed(&self, local_name: &str) -> bool {
        if validate_local_filename(local_name).is_err() {
            return false;
        }
        let path = self.models_dir.join(local_name);
        fs::metadata(path).map(|m| m.is_file() && m.len() > 0).unwrap_or(false)
    }

    fn is_pack_installed(&self, spec: &ModelPackSpec) -> bool {
        !spec.files.is_empty() && spec.files.iter().all(|f| self.is_file_installed(&f.local_name))
    }

    /// Returns all catalog packs annotated with current installation state.
    pub fn list_packs(&self) -> Vec<ModelPackInfo> {
        Self::catalog()
            .into_iter()
            .map(|spec| {
                let installed = self.is_pack_installed(&spec);
                ModelPackInfo {
                    id: spec.id,
                    name: spec.name,
                    kind: spec.kind,
                    lang_code: spec.lang_code,
                    size_mb: spec.size_mb,
                    installed,
                    starter: spec.starter,
                    description: spec.description,
                }
            })
            .collect()
    }

    /// Returns `true` when every starter pack (`asr_en_ru_uk`, VAD, LID, Para, `tr_core`, `tr_ru`, `tr_en`) is installed.
    pub fn is_starter_ready(&self) -> bool {
        Self::catalog()
            .iter()
            .filter(|p| p.starter)
            .all(|p| self.is_pack_installed(p))
    }

    /// Resolves `(asr_tzf, vad_onnx, opt_tinypar)` for `lang`, preferring `en-ru-uk.tzf` when matching.
    pub fn asr_pack_for_lang(&self, lang: &str) -> Option<(PathBuf, PathBuf, Option<PathBuf>)> {
        if !self.is_file_installed(VAD_FILE) {
            return None;
        }
        let vad_path = self.models_dir.join(VAD_FILE);
        let para_path = self
            .is_file_installed(PARA_FILE)
            .then(|| self.models_dir.join(PARA_FILE));

        let req = base_lang_code(lang).to_ascii_lowercase();
        let asr_packs: Vec<ModelPackSpec> = Self::catalog()
            .into_iter()
            .filter(|p| p.kind == "asr" && self.is_pack_installed(p))
            .collect();

        if asr_packs.is_empty() {
            return None;
        }

        let is_auto = req.is_empty() || req == "auto";
        let chosen = if is_auto {
            asr_packs
                .iter()
                .find(|p| p.id == "asr_en_ru_uk")
                .or_else(|| asr_packs.first())
        } else {
            asr_packs
                .iter()
                .find(|p| p.id == "asr_en_ru_uk" && p.langs.iter().any(|l| l == &req))
                .or_else(|| asr_packs.iter().find(|p| p.langs.iter().any(|l| l == &req)))
        }?;

        let file = chosen.files.first()?;
        Some((self.models_dir.join(&file.local_name), vad_path, para_path))
    }

    /// Returns the path to `tinylid.bin` if installed and non-empty.
    pub fn lid_model_path(&self) -> Option<PathBuf> {
        self.is_file_installed(LID_FILE)
            .then(|| self.models_dir.join(LID_FILE))
    }

    /// Resolves `(core, src_emb, src_in, tgt_emb, tgt_out)` for a translation pair,
    /// normalizing BCP-47 locales (e.g. `"en-GB"` -> `"en"`).
    pub fn tr_files_for_pair(
        &self,
        src: &str,
        tgt: &str,
    ) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf, PathBuf)> {
        let src_code = base_lang_code(src).to_ascii_lowercase();
        let tgt_code = base_lang_code(tgt).to_ascii_lowercase();
        if src_code.is_empty() || tgt_code.is_empty() {
            return None;
        }

        let src_emb_name = format!("{src_code}.ttpack");
        let src_in_name = format!("{src_code}_in.ttpack");
        let tgt_emb_name = format!("{tgt_code}.ttpack");
        let tgt_out_name = format!("{tgt_code}_out.ttpack");

        if !self.is_file_installed(TR_CORE_FILE)
            || !self.is_file_installed(&src_emb_name)
            || !self.is_file_installed(&src_in_name)
            || !self.is_file_installed(&tgt_emb_name)
            || !self.is_file_installed(&tgt_out_name)
        {
            return None;
        }

        Some((
            self.models_dir.join(TR_CORE_FILE),
            self.models_dir.join(src_emb_name),
            self.models_dir.join(src_in_name),
            self.models_dir.join(tgt_emb_name),
            self.models_dir.join(tgt_out_name),
        ))
    }

    pub fn cancel_download(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn reset_cancel(&self) {
        self.cancel_flag.store(false, Ordering::SeqCst);
    }

    /// Downloads and atomically unpacks all missing files belonging to `pack_id`.
    pub async fn download_pack(
        &self,
        pack_id: &str,
        progress_cb: impl Fn(DownloadProgress) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let spec = Self::catalog()
            .into_iter()
            .find(|p| p.id == pack_id)
            .ok_or_else(|| format!("Неизвестный пакет моделей: {pack_id}"))?;

        self.download_spec(&spec, &progress_cb).await
    }

    /// Downloads all missing starter packs in catalog order.
    pub async fn download_starter_packs(
        &self,
        progress_cb: impl Fn(DownloadProgress) + Send + Sync + 'static,
    ) -> Result<(), String> {
        self.reset_cancel();
        let starters: Vec<ModelPackSpec> = Self::catalog()
            .into_iter()
            .filter(|p| p.starter)
            .collect();

        for spec in &starters {
            if self.cancel_flag.load(Ordering::Relaxed) {
                let msg = "Загрузка отменена пользователем.".to_string();
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    percent: 0.0,
                    stage: "cancelled".to_string(),
                    error: Some(msg.clone()),
                });
                return Err(msg);
            }
            self.download_spec(spec, &progress_cb).await?;
        }
        Ok(())
    }

    async fn download_spec(
        &self,
        spec: &ModelPackSpec,
        progress_cb: &(impl Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), String> {
        let estimated_total = ((spec.size_mb.max(0.1)) * 1_048_576.0) as u64;

        if self.is_pack_installed(spec) {
            progress_cb(DownloadProgress {
                pack_id: spec.id.clone(),
                downloaded_bytes: estimated_total,
                total_bytes: estimated_total,
                percent: 100.0,
                stage: "ready".to_string(),
                error: None,
            });
            return Ok(());
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .read_timeout(Duration::from_secs(READ_TIMEOUT_SECS))
            .user_agent("TinyBar/0.1")
            .build()
            .map_err(|e| format!("Не удалось создать HTTP-клиент: {e}"))?;

        let files_count = spec.files.len().max(1) as u64;
        let mut completed_files: u64 = 0;

        for file_spec in &spec.files {
            validate_local_filename(&file_spec.local_name)?;

            if self.is_file_installed(&file_spec.local_name) {
                completed_files += 1;
                let pct = (completed_files as f64 / files_count as f64) * 100.0;
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: (estimated_total * completed_files) / files_count,
                    total_bytes: estimated_total,
                    percent: pct.clamp(0.0, 100.0),
                    stage: "downloading".to_string(),
                    error: None,
                });
                continue;
            }

            if self.cancel_flag.load(Ordering::Relaxed) {
                let msg = "Загрузка отменена пользователем.".to_string();
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: 0,
                    total_bytes: estimated_total,
                    percent: (completed_files as f64 / files_count as f64) * 100.0,
                    stage: "cancelled".to_string(),
                    error: Some(msg.clone()),
                });
                return Err(msg);
            }

            let dst_path = self.models_dir.join(&file_spec.local_name);
            let part_name = format!("{}.gz.part", file_spec.local_name);
            validate_local_filename(&part_name)?;
            let part_path = self.models_dir.join(&part_name);

            info!(pack = %spec.id, url = %file_spec.remote_url, dst = %dst_path.display(), "downloading model file");

            let resp = match client.get(&file_spec.remote_url).send().await {
                Ok(r) => r,
                Err(e) => {
                    let msg = format!("Ошибка сети при загрузке {}: {e}", file_spec.local_name);
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: 0,
                        total_bytes: estimated_total,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(msg.clone()),
                    });
                    return Err(msg);
                }
            };

            if !resp.status().is_success() {
                let msg = format!(
                    "Сервер вернул HTTP {} для {}",
                    resp.status(),
                    file_spec.remote_url
                );
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: 0,
                    total_bytes: estimated_total,
                    percent: 0.0,
                    stage: "error".to_string(),
                    error: Some(msg.clone()),
                });
                return Err(msg);
            }

            let file_total = resp
                .content_length()
                .unwrap_or((estimated_total / files_count).max(1));

            let mut out = match tokio::fs::File::create(&part_path).await {
                Ok(f) => f,
                Err(e) => {
                    let msg = format!("Не удалось создать {}: {e}", part_path.display());
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: 0,
                        total_bytes: file_total,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(msg.clone()),
                    });
                    return Err(msg);
                }
            };

            let mut stream = resp.bytes_stream();
            let mut file_downloaded: u64 = 0;
            let mut last_reported_bytes: u64 = 0;

            while let Some(item) = stream.next().await {
                if self.cancel_flag.load(Ordering::Relaxed) {
                    drop(out);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    let msg = "Загрузка отменена пользователем.".to_string();
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: file_downloaded,
                        total_bytes: file_total,
                        percent: 0.0,
                        stage: "cancelled".to_string(),
                        error: Some(msg.clone()),
                    });
                    return Err(msg);
                }

                let chunk = match item {
                    Ok(c) => c,
                    Err(e) => {
                        drop(out);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        let msg = format!("Обрыв загрузки {}: {e}", file_spec.local_name);
                        progress_cb(DownloadProgress {
                            pack_id: spec.id.clone(),
                            downloaded_bytes: file_downloaded,
                            total_bytes: file_total,
                            percent: 0.0,
                            stage: "error".to_string(),
                            error: Some(msg.clone()),
                        });
                        return Err(msg);
                    }
                };

                if let Err(e) = out.write_all(&chunk).await {
                    drop(out);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    let msg = format!("Ошибка записи {}: {e}", part_path.display());
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: file_downloaded,
                        total_bytes: file_total,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(msg.clone()),
                    });
                    return Err(msg);
                }

                file_downloaded = file_downloaded.saturating_add(chunk.len() as u64);
                // Throttle UI progress callbacks (~256 KiB).
                if file_downloaded.saturating_sub(last_reported_bytes) >= 262_144
                    || file_downloaded >= file_total
                {
                    last_reported_bytes = file_downloaded;
                    let file_frac = (file_downloaded as f64 / file_total as f64).clamp(0.0, 1.0);
                    let total_frac = (completed_files as f64 + file_frac) / files_count as f64;
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: file_downloaded,
                        total_bytes: file_total,
                        percent: (total_frac * 95.0).clamp(0.0, 95.0),
                        stage: "downloading".to_string(),
                        error: None,
                    });
                }
            }

            if let Err(e) = out.flush().await {
                drop(out);
                let _ = tokio::fs::remove_file(&part_path).await;
                let msg = format!("Ошибка сброса буфера {}: {e}", part_path.display());
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: file_downloaded,
                    total_bytes: file_total,
                    percent: 0.0,
                    stage: "error".to_string(),
                    error: Some(msg.clone()),
                });
                return Err(msg);
            }
            drop(out);

            if file_downloaded == 0 {
                let _ = tokio::fs::remove_file(&part_path).await;
                let msg = format!("Загружен пустой файл: {}", file_spec.local_name);
                progress_cb(DownloadProgress {
                    pack_id: spec.id.clone(),
                    downloaded_bytes: 0,
                    total_bytes: file_total,
                    percent: 0.0,
                    stage: "error".to_string(),
                    error: Some(msg.clone()),
                });
                return Err(msg);
            }

            progress_cb(DownloadProgress {
                pack_id: spec.id.clone(),
                downloaded_bytes: file_downloaded,
                total_bytes: file_total,
                percent: ((completed_files as f64 + 0.95) / files_count as f64 * 100.0)
                    .clamp(0.0, 99.0),
                stage: "unpacking".to_string(),
                error: None,
            });

            let part_for_unpack = part_path.clone();
            let dst_for_unpack = dst_path.clone();
            let unpack_res = tokio::task::spawn_blocking(move || {
                unpack_gzip_atomic(&part_for_unpack, &dst_for_unpack)
            })
            .await;

            let _ = tokio::fs::remove_file(&part_path).await;

            match unpack_res {
                Ok(Ok(bytes)) => {
                    debug!(pack = %spec.id, file = %file_spec.local_name, bytes, "unpacked model file");
                }
                Ok(Err(e)) => {
                    warn!(pack = %spec.id, error = %e, "unpack failed");
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: file_downloaded,
                        total_bytes: file_total,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(e.clone()),
                    });
                    return Err(e);
                }
                Err(e) => {
                    let msg = format!("Сбой задачи распаковки {}: {e}", file_spec.local_name);
                    progress_cb(DownloadProgress {
                        pack_id: spec.id.clone(),
                        downloaded_bytes: file_downloaded,
                        total_bytes: file_total,
                        percent: 0.0,
                        stage: "error".to_string(),
                        error: Some(msg.clone()),
                    });
                    return Err(msg);
                }
            }

            completed_files += 1;
        }

        progress_cb(DownloadProgress {
            pack_id: spec.id.clone(),
            downloaded_bytes: estimated_total,
            total_bytes: estimated_total,
            percent: 100.0,
            stage: "ready".to_string(),
            error: None,
        });
        Ok(())
    }

    /// Removes all local files (plus any leftover `.part`/`.tmp` files) belonging to `pack_id`.
    pub fn delete_pack(&self, pack_id: &str) -> Result<(), String> {
        let spec = Self::catalog()
            .into_iter()
            .find(|p| p.id == pack_id)
            .ok_or_else(|| format!("Неизвестный пакет моделей: {pack_id}"))?;

        for f in &spec.files {
            validate_local_filename(&f.local_name)?;
            let target = self.models_dir.join(&f.local_name);
            if target.exists() {
                fs::remove_file(&target).map_err(|e| {
                    format!("Не удалось удалить {}: {e}", target.display())
                })?;
            }
            let part = self.models_dir.join(format!("{}.gz.part", f.local_name));
            if part.exists() {
                let _ = fs::remove_file(&part);
            }
            let tmp = self.models_dir.join(format!("{}.tmp", f.local_name));
            if tmp.exists() {
                let _ = fs::remove_file(&tmp);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use uuid::Uuid;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn validate_local_filename_rejects_traversal_and_unsafe_paths() {
        assert!(validate_local_filename("en-ru-uk.tzf").is_ok());
        assert!(validate_local_filename("silero_vad.onnx").is_ok());
        assert!(validate_local_filename("ru_in.ttpack").is_ok());

        for bad in [
            "",
            "   ",
            ".",
            "..",
            "../evil",
            "..\\evil",
            "a/b",
            "a\\b",
            "C:\\foo",
            "/etc/passwd",
            "file\0name",
            " leadingspace",
        ] {
            assert!(
                validate_local_filename(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn unpack_gzip_atomic_roundtrip_and_rejects_empty() {
        let dir = temp_dir("tinybar_unpack");
        let payload = b"TinyBar atomic gzip payload 12345";
        let gz_path = dir.join("sample.bin.gz");
        let dst_path = dir.join("sample.bin");

        {
            let file = File::create(&gz_path).expect("create gz");
            let mut enc = GzEncoder::new(file, Compression::default());
            enc.write_all(payload).expect("write gz");
            enc.finish().expect("finish gz");
        }

        let written = unpack_gzip_atomic(&gz_path, &dst_path).expect("unpack valid gz");
        assert_eq!(written, payload.len() as u64);
        assert_eq!(fs::read(&dst_path).expect("read dst"), payload);
        assert!(!dir.join("sample.bin.tmp").exists());

        // Empty gzip payload must fail cleanly and leave no temp file behind.
        let empty_gz = dir.join("empty.bin.gz");
        let empty_dst = dir.join("empty.bin");
        {
            let file = File::create(&empty_gz).expect("create empty gz");
            let enc = GzEncoder::new(file, Compression::default());
            enc.finish().expect("finish empty gz");
        }
        assert!(unpack_gzip_atomic(&empty_gz, &empty_dst).is_err());
        assert!(!empty_dst.exists());
        assert!(!dir.join("empty.bin.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_lang_code_normalization_works_for_model_lookup() {
        assert_eq!(base_lang_code("en-GB"), "en");
        assert_eq!(base_lang_code("zh-Hant"), "zh");
        assert_eq!(base_lang_code("uk_UA"), "uk");
    }

    #[test]
    fn catalog_contains_starters_and_lookup_works() {
        let dir = temp_dir("tinybar_catalog");
        let mm = ModelManager::new_at(dir.clone()).expect("model manager");
        assert!(!mm.is_starter_ready());

        for name in [
            STARTER_ASR_FILE,
            VAD_FILE,
            LID_FILE,
            PARA_FILE,
            TR_CORE_FILE,
            "ru.ttpack",
            "ru_in.ttpack",
            "ru_out.ttpack",
            "en.ttpack",
            "en_in.ttpack",
            "en_out.ttpack",
        ] {
            fs::write(dir.join(name), b"stub").expect("write stub");
        }

        assert!(mm.is_starter_ready());
        assert!(mm.asr_pack_for_lang("ru-RU").is_some());
        assert!(mm.lid_model_path().is_some());
        assert!(mm.tr_files_for_pair("en-GB", "ru").is_some());
        assert!(mm.tr_files_for_pair("de", "ru").is_none());

        mm.delete_pack("tr_en").expect("delete pack");
        assert!(!mm.is_starter_ready());
        assert!(mm.tr_files_for_pair("en", "ru").is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
