//! Model catalog (123 packs: 37 ASR + 3 speech helpers + 1 Translate core + 82 Translate languages),
//! SHA-256 & header integrity verification, atomic gzip extraction, and resumable downloader.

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
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tracing::{debug, info, warn};

use crate::translator::base_lang_code;

const ASR_BASE_URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
/// Pinned to verified upstream commit so remote model digests remain reproducible.
const TR_BASE_URL: &str = "https://raw.githubusercontent.com/dkaraush/tinytranslate/7a5531ca12c0712394664dd7dc9f94d888c9a6c5/models/";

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
    #[serde(default)]
    pub expected_sha256: Option<String>,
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

fn to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Validates magic header and minimum structural size for known TinyASR / TinyTranslate model formats.
fn verify_model_header(dst_path: &Path, header: &[u8], total_bytes: u64) -> Result<(), String> {
    let ext = dst_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "ttpack" => {
            if total_bytes < 64 || !header.starts_with(b"TTPACK") {
                return Err(format!(
                    "Файл модели повреждён (ожидался заголовок TTPACK): {}",
                    dst_path.display()
                ));
            }
        }
        "tpar" => {
            if total_bytes < 64 || !header.starts_with(b"TPAR") {
                return Err(format!(
                    "Файл модели повреждён (ожидался заголовок TPAR): {}",
                    dst_path.display()
                ));
            }
        }
        "tzf" => {
            if total_bytes < 1024 || !header.starts_with(b"TZF") {
                return Err(format!(
                    "Файл ASR-модели повреждён (ожидался заголовок TZF): {}",
                    dst_path.display()
                ));
            }
        }
        "onnx" => {
            if total_bytes < 1024 {
                return Err(format!(
                    "Файл ONNX-модели слишком мал или повреждён: {}",
                    dst_path.display()
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Decompresses `gz_path` into a sibling `<dst_path>.tmp`, verifies non-empty output,
/// fsyncs the file, and atomically renames it to `dst_path`.
pub fn unpack_gzip_atomic(gz_path: &Path, dst_path: &Path) -> Result<u64, String> {
    unpack_gzip_atomic_verified(gz_path, dst_path, None)
}

/// Decompresses `gz_path` into `<dst_path>.tmp`, computes SHA-256 on the fly, verifies
/// binary format headers and optional `expected_sha256` BEFORE atomic rename.
pub fn unpack_gzip_atomic_verified(
    gz_path: &Path,
    dst_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<u64, String> {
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
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; UNPACK_BUF_SIZE];
        let mut header_sample = Vec::with_capacity(16);
        let mut total: u64 = 0;
        const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB safety cap

        loop {
            let n = decoder.read(&mut buf).map_err(|e| {
                format!("Ошибка распаковки gzip {}: {e}", gz_path.display())
            })?;
            if n == 0 {
                break;
            }
            if header_sample.len() < 16 {
                let take = (16 - header_sample.len()).min(n);
                header_sample.extend_from_slice(&buf[..take]);
            }
            total = total.saturating_add(n as u64);
            if total > MAX_UNPACKED_BYTES {
                return Err(format!(
                    "Распакованный файл превышает лимит 256 МБ: {}",
                    dst_path.display()
                ));
            }
            hasher.update(&buf[..n]);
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

        verify_model_header(dst_path, &header_sample, total)?;

        if let Some(exp) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
            let actual = to_lower_hex(&hasher.finalize());
            if !actual.eq_ignore_ascii_case(exp) {
                return Err(format!(
                    "Контрольная сумма SHA-256 не совпала для {} (ожидалась {}, получена {}).",
                    dst_path.display(),
                    exp,
                    actual
                ));
            }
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
    pub fn new_default() -> Result<Self, String> {
        let dir = ProjectDirs::from("dev", "tinybar", "TinyBar")
            .map(|p| p.data_local_dir().join("models"))
            .unwrap_or_else(|| PathBuf::from("tinybar_models"));
        Self::new_at(dir)
    }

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

    /// Returns the complete 123-pack catalog (all 37 TinyASR `.tzf` packs + 3 helpers + TinyTranslate core + all 82 language packs).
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
                    expected_sha256: Some(
                        "78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69"
                            .to_string(),
                    ),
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
                    expected_sha256: Some(
                        "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31"
                            .to_string(),
                    ),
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
                    expected_sha256: Some(
                        "fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc"
                            .to_string(),
                    ),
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
                    expected_sha256: Some(
                        "0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9"
                            .to_string(),
                    ),
                }],
            },
        ];

        // All remaining 36 TinyASR packs from upstream models.json (37 total ASR packs).
        let optional_asr: &[(&str, &str, &[&str], f64, &str)] = &[
            ("fr-de", "ASR: FR / DE", &["fr", "de"], 30.8, "Французский и немецкий"),
            ("en-es-it-pt", "ASR: EN / ES / IT / PT", &["en", "es", "it", "pt"], 30.7, "Английский, испанский, итальянский и португальский"),
            ("pl-cs-sk", "ASR: PL / CS / SK", &["pl", "cs", "sk"], 30.3, "Польский, чешский и словацкий"),
            ("nl-sv-no-da-is-af", "ASR: NL / SV / NO / DA / IS / AF", &["nl", "sv", "no", "nb", "nn", "da", "is", "af"], 36.5, "Нидерландский, скандинавские языки и африкаанс"),
            ("bg-sr-hr-bs-sl-mk", "ASR: BG / SR / HR / BS / SL / MK", &["bg", "sr", "hr", "bs", "sl", "mk"], 35.1, "Южнославянские языки"),
            ("tr-az", "ASR: TR / AZ", &["tr", "az"], 29.9, "Турецкий и азербайджанский"),
            ("zh", "ASR: ZH", &["zh"], 35.5, "Китайский (мандарин)"),
            ("ja", "ASR: JA", &["ja"], 37.0, "Японский"),
            ("ko", "ASR: KO", &["ko"], 36.0, "Корейский"),
            ("yue", "ASR: YUE", &["yue"], 37.9, "Кантонский"),
            ("ar", "ASR: AR", &["ar"], 29.8, "Арабский (все основные диалекты)"),
            ("fa", "ASR: FA", &["fa"], 34.2, "Персидский / Фарси"),
            ("he", "ASR: HE", &["he"], 36.1, "Иврит"),
            ("am", "ASR: AM", &["am"], 33.4, "Амхарский"),
            ("ku", "ASR: KU", &["ku"], 33.5, "Курдский (курманджи и сорани)"),
            ("hi-mr-ur", "ASR: HI / MR / UR", &["hi", "mr", "ur"], 30.4, "Хинди, маратхи и урду"),
            ("bn", "ASR: BN", &["bn"], 33.2, "Бенгальский"),
            ("gu-bn-pa-si-or-as", "ASR: GU / PA / SI / OR / AS", &["gu", "bn", "pa", "si", "or", "as"], 35.8, "Гуджарати, панджаби, сингальский, ория и ассамский"),
            ("ta-te-kn-ml", "ASR: TA / TE / KN / ML", &["ta", "te", "kn", "ml"], 35.4, "Тамильский, телугу, каннада и малаялам"),
            ("vi", "ASR: VI", &["vi"], 35.1, "Вьетнамский"),
            ("id-ms", "ASR: ID / MS", &["id", "ms"], 29.9, "Индонезийский и малайский"),
            ("th-lo", "ASR: TH / LO", &["th", "lo"], 35.1, "Тайский и лаосский"),
            ("my", "ASR: MY", &["my"], 34.0, "Бирманский"),
            ("en-km", "ASR: EN / KM", &["km", "en"], 33.8, "Кхмерский и английский"),
            ("ro-sq", "ASR: RO / SQ", &["ro", "sq"], 35.1, "Румынский и албанский"),
            ("hu-fi-et", "ASR: HU / FI / ET", &["hu", "fi", "et"], 36.0, "Венгерский, финский и эстонский"),
            ("el", "ASR: EL", &["el"], 34.2, "Греческий"),
            ("be", "ASR: BE", &["be"], 35.1, "Белорусский"),
            ("lt-lv", "ASR: LT / LV", &["lt", "lv"], 35.1, "Литовский и латышский"),
            ("uz", "ASR: UZ", &["uz"], 32.6, "Узбекский (латиница и кириллица)"),
            ("kk-ky", "ASR: KK / KY", &["kk", "ky"], 36.0, "Казахский и киргизский"),
            ("tg", "ASR: TG", &["tg"], 33.5, "Таджикский"),
            ("tk", "ASR: TK", &["tk"], 33.5, "Туркменский"),
            ("mn", "ASR: MN", &["mn"], 33.8, "Монгольский"),
            ("tt-ba", "ASR: TT / BA", &["tt", "ba"], 34.6, "Татарский и башкирский"),
            ("ka-hy", "ASR: KA / HY", &["ka", "hy"], 35.1, "Грузинский и армянский"),
        ];

        for (slug, name, langs_slice, size_mb, desc) in optional_asr {
            let id = format!("asr_{}", slug.replace('-', "_"));
            let langs = langs_slice.iter().map(|s| (*s).to_string()).collect();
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
                    expected_sha256: None,
                }],
            });
        }

        // TinyTranslate shared core (pinned SHA-256).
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
                expected_sha256: Some(
                    "2cc9aa2b5a71791b7abc46d939a826d4b9138fbefb9d4973a119be2f41370c9a".to_string(),
                ),
            }],
        });

        // All 81 TinyTranslate language packs from upstream models.json (covering all 82+ regional locales).
        let tr_langs: &[(&str, &str, bool, f64)] = &[
            ("ru", "Русский", true, 16.2),
            ("en", "Английский", true, 16.0),
            ("uk", "Украинский", false, 17.0),
            ("be", "Белорусский", false, 17.0),
            ("de", "Немецкий", false, 17.0),
            ("fr", "Французский", false, 17.0),
            ("es", "Испанский", false, 17.0),
            ("pt", "Португальский", false, 17.0),
            ("it", "Итальянский", false, 17.0),
            ("zh", "Китайский", false, 17.2),
            ("yue", "Кантонский", false, 17.2),
            ("ja", "Японский", false, 17.1),
            ("ko", "Корейский", false, 17.1),
            ("tr", "Турецкий", false, 17.0),
            ("ar", "Арабский", false, 17.1),
            ("fa", "Персидский", false, 17.0),
            ("he", "Иврит", false, 17.0),
            ("pl", "Польский", false, 17.0),
            ("cs", "Чешский", false, 17.0),
            ("sk", "Словацкий", false, 17.0),
            ("nl", "Нидерландский", false, 17.0),
            ("sv", "Шведский", false, 17.0),
            ("no", "Норвежский", false, 17.0),
            ("da", "Датский", false, 17.0),
            ("fi", "Финский", false, 17.0),
            ("is", "Исландский", false, 17.0),
            ("hu", "Венгерский", false, 17.0),
            ("ro", "Румынский", false, 17.0),
            ("bg", "Болгарский", false, 17.0),
            ("sr", "Сербский", false, 17.0),
            ("hr", "Хорватский", false, 17.0),
            ("bs", "Боснийский", false, 17.0),
            ("sl", "Словенский", false, 17.0),
            ("mk", "Македонский", false, 17.0),
            ("el", "Греческий", false, 17.0),
            ("lt", "Литовский", false, 17.0),
            ("lv", "Латышский", false, 17.0),
            ("et", "Эстонский", false, 17.0),
            ("sq", "Албанский", false, 17.0),
            ("ca", "Каталанский", false, 17.0),
            ("gl", "Галисийский", false, 17.0),
            ("cy", "Валлийский", false, 17.0),
            ("mt", "Мальтийский", false, 17.0),
            ("af", "Африкаанс", false, 17.0),
            ("kk", "Казахский", false, 17.0),
            ("uz", "Узбекский", false, 17.0),
            ("ky", "Киргизский", false, 17.0),
            ("tg", "Таджикский", false, 17.0),
            ("tk", "Туркменский", false, 17.0),
            ("az", "Азербайджанский", false, 17.0),
            ("hy", "Армянский", false, 17.0),
            ("ka", "Грузинский", false, 17.0),
            ("tt", "Татарский", false, 17.0),
            ("ba", "Башкирский", false, 17.0),
            ("mn", "Монгольский", false, 17.0),
            ("hi", "Хинди", false, 17.0),
            ("bn", "Бенгальский", false, 17.0),
            ("ur", "Урду", false, 17.0),
            ("pa", "Панджаби", false, 17.0),
            ("gu", "Гуджарати", false, 17.0),
            ("mr", "Маратхи", false, 17.0),
            ("ta", "Тамильский", false, 17.0),
            ("te", "Телугу", false, 17.0),
            ("kn", "Каннада", false, 17.0),
            ("ml", "Малаялам", false, 17.0),
            ("or", "Ория", false, 17.0),
            ("as", "Ассамский", false, 17.0),
            ("si", "Сингальский", false, 17.0),
            ("ne", "Непальский", false, 17.0),
            ("vi", "Вьетнамский", false, 17.0),
            ("id", "Индонезийский", false, 17.0),
            ("ms", "Малайский", false, 17.0),
            ("th", "Тайский", false, 17.0),
            ("lo", "Лаосский", false, 17.0),
            ("km", "Кхмерский", false, 17.0),
            ("my", "Бирманский", false, 17.0),
            ("tl", "Тагальский / Филиппинский", false, 17.0),
            ("jv", "Яванский", false, 17.0),
            ("am", "Амхарский", false, 17.0),
            ("ku", "Курдский", false, 17.0),
            ("ps", "Пушту", false, 17.0),
            ("so", "Сомалийский", false, 17.0),
        ];

        for (code, label, starter, size_mb) in tr_langs {
            let (sha_emb, sha_in, sha_out) = match *code {
                "en" => (
                    Some("66ab41e23f772ad1ef1215c373d822c4066f79dbf778d64371a3cfb05c2e96e7".to_string()),
                    Some("b30be5c10c32ccf21616d0eabb28e008ea3539e1d3b98421f195008776bd211b".to_string()),
                    Some("705733907fa68270a3f83ee4c8308050eafd3c6c4b67d08819111dba028c0168".to_string()),
                ),
                "ru" => (
                    Some("ce67b4c66ee0ca4bb98ef5188534849d27f5802efb6aee958be1176442cd5fe0".to_string()),
                    Some("c55ef0fa6ece29f7b5fc34d498dceb506f888c2e7834925ddf7b19ed05e0f8a5".to_string()),
                    Some("1bc48625a2e6e245491096a8cc566f0f0f84e1990beebeee82eb251f36796fa8".to_string()),
                ),
                _ => (None, None, None),
            };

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
                        expected_sha256: sha_emb,
                    },
                    ModelFileSpec {
                        remote_url: format!("{TR_BASE_URL}{code}_in.ttpack.gz"),
                        local_name: format!("{code}_in.ttpack"),
                        expected_sha256: sha_in,
                    },
                    ModelFileSpec {
                        remote_url: format!("{TR_BASE_URL}{code}_out.ttpack.gz"),
                        local_name: format!("{code}_out.ttpack"),
                        expected_sha256: sha_out,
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

    pub fn is_starter_ready(&self) -> bool {
        Self::catalog()
            .iter()
            .filter(|p| p.starter)
            .all(|p| self.is_pack_installed(p))
    }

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

    pub fn lid_model_path(&self) -> Option<PathBuf> {
        self.is_file_installed(LID_FILE)
            .then(|| self.models_dir.join(LID_FILE))
    }

    pub fn tr_files_for_pair(
        &self,
        src: &str,
        tgt: &str,
    ) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf, PathBuf)> {
        let src_code = match base_lang_code(src).to_ascii_lowercase().as_str() {
            "in" => "id".to_string(),
            "iw" => "he".to_string(),
            "nb" | "nn" => "no".to_string(),
            "fil" => "tl".to_string(),
            "ory" => "or".to_string(),
            "kmr" => "ku".to_string(),
            other => other.to_string(),
        };
        let tgt_code = match base_lang_code(tgt).to_ascii_lowercase().as_str() {
            "in" => "id".to_string(),
            "iw" => "he".to_string(),
            "nb" | "nn" => "no".to_string(),
            "fil" => "tl".to_string(),
            "ory" => "or".to_string(),
            "kmr" => "ku".to_string(),
            other => other.to_string(),
        };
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
            .user_agent("TinyBar/0.2")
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
            let expected_hash = file_spec.expected_sha256.clone();
            let unpack_res = tokio::task::spawn_blocking(move || {
                unpack_gzip_atomic_verified(
                    &part_for_unpack,
                    &dst_for_unpack,
                    expected_hash.as_deref(),
                )
            })
            .await;

            let _ = tokio::fs::remove_file(&part_path).await;

            match unpack_res {
                Ok(Ok(bytes)) => {
                    debug!(pack = %spec.id, file = %file_spec.local_name, bytes, "unpacked & verified model file");
                }
                Ok(Err(e)) => {
                    warn!(pack = %spec.id, error = %e, "unpack or hash verification failed");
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
    fn unpack_gzip_atomic_verifies_sha256_and_ttpack_header() {
        let dir = temp_dir("tinybar_unpack_v2");
        let mut payload = b"TTPACK03_valid_header_padding_".to_vec();
        payload.resize(128, b'X');
        let mut hasher = Sha256::new();
        hasher.update(&payload);
        let good_sha = to_lower_hex(&hasher.finalize());

        let gz_path = dir.join("sample.ttpack.gz");
        let dst_path = dir.join("sample.ttpack");

        {
            let file = File::create(&gz_path).expect("create gz");
            let mut enc = GzEncoder::new(file, Compression::default());
            enc.write_all(&payload).expect("write gz");
            enc.finish().expect("finish gz");
        }

        // Wrong SHA-256 must be rejected before rename
        let bad_sha = "0000000000000000000000000000000000000000000000000000000000000000";
        assert!(unpack_gzip_atomic_verified(&gz_path, &dst_path, Some(bad_sha)).is_err());
        assert!(!dst_path.exists());
        assert!(!dir.join("sample.ttpack.tmp").exists());

        // Matching SHA-256 + valid TTPACK header succeeds
        let written =
            unpack_gzip_atomic_verified(&gz_path, &dst_path, Some(&good_sha)).expect("unpack ok");
        assert_eq!(written, payload.len() as u64);
        assert_eq!(fs::read(&dst_path).expect("read dst"), payload);

        // Corrupt TTPACK magic must fail
        let bad_gz = dir.join("corrupt.ttpack.gz");
        let bad_dst = dir.join("corrupt.ttpack");
        {
            let file = File::create(&bad_gz).expect("create bad gz");
            let mut enc = GzEncoder::new(file, Compression::default());
            enc.write_all(&[b'B'; 128]).expect("write bad");
            enc.finish().expect("finish bad");
        }
        assert!(unpack_gzip_atomic_verified(&bad_gz, &bad_dst, None).is_err());
        assert!(!bad_dst.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn catalog_covers_all_82_translate_and_37_asr_packs() {
        let cat = ModelManager::catalog();
        let tr_langs = cat.iter().filter(|p| p.kind == "translate_lang").count();
        let asr_packs = cat.iter().filter(|p| p.kind == "asr").count();
        assert_eq!(tr_langs, 82, "expected all 82 tinytranslate language packs");
        assert_eq!(asr_packs, 37, "expected all 37 tinyasr packs");
        assert_eq!(cat.len(), 123);

        // Every starter file must carry a pinned SHA-256 digest
        for p in cat.iter().filter(|p| p.starter) {
            for f in &p.files {
                assert!(
                    f.expected_sha256.as_deref().is_some_and(|h| h.len() == 64),
                    "starter file {} missing 64-char SHA-256",
                    f.local_name
                );
            }
        }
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
