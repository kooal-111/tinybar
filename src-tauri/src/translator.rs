//! Translation helpers and zero-RAM text language detection built on top of `tinytranslate`.

use serde::{Deserialize, Serialize};

/// Parameters describing a single translation request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateParams {
    pub src_lang: String,
    pub tgt_lang: String,
    pub text: String,
    pub is_html: bool,
    pub beam: usize,
    pub tone: String,
    pub speaker_gender: String,
    pub addressee_gender: String,
    pub plural_you: bool,
}

/// Extracts the base language subtag from a BCP-47 locale (e.g. `"en-GB"` -> `"en"`, `"zh-Hant"` -> `"zh"`).
pub fn base_lang_code(locale: &str) -> &str {
    let trimmed = locale.trim();
    trimmed
        .split(['-', '_'])
        .next()
        .unwrap_or(trimmed)
}

/// Fast, deterministic zero-RAM text language detector for `"auto"` source translation & OCR output.
///
/// Covers non-Latin scripts directly (Cyrillic variants, Hangul, Hiragana/Katakana, CJK, Arabic/Persian,
/// Hebrew, Greek, Georgian, Armenian, Thai, Lao, Khmer, Myanmar, Ethiopic, Indic scripts) and
/// distinguishes major Latin languages via diacritics and high-frequency function words.
pub fn detect_text_language(text: &str, fallback_src: &str, current_tgt: &str) -> String {
    let fb_raw = base_lang_code(fallback_src).to_ascii_lowercase();
    let fallback = if fb_raw.is_empty() || fb_raw == "auto" {
        "ru".to_string()
    } else {
        fb_raw
    };
    let tgt_base = base_lang_code(current_tgt).to_ascii_lowercase();

    let mut latin = 0usize;
    let mut cyrillic = 0usize;
    let mut hangul = 0usize;
    let mut kana = 0usize;
    let mut cjk = 0usize;
    let mut arabic = 0usize;
    let mut persian_extra = 0usize;
    let mut hebrew = 0usize;
    let mut greek = 0usize;
    let mut georgian = 0usize;
    let mut armenian = 0usize;
    let mut thai = 0usize;
    let mut lao = 0usize;
    let mut khmer = 0usize;
    let mut myanmar = 0usize;
    let mut ethiopic = 0usize;
    let mut devanagari = 0usize;
    let mut bengali = 0usize;
    let mut gurmukhi = 0usize;
    let mut gujarati = 0usize;
    let mut oriya = 0usize;
    let mut tamil = 0usize;
    let mut telugu = 0usize;
    let mut kannada = 0usize;
    let mut malayalam = 0usize;
    let mut sinhala = 0usize;

    // Cyrillic variant markers
    let mut uk_chars = 0usize;
    let mut be_chars = 0usize;
    let mut sr_chars = 0usize;
    let mut kk_chars = 0usize;

    // Latin variant markers
    let mut de_chars = 0usize;
    let mut tr_chars = 0usize;
    let mut pl_chars = 0usize;
    let mut cs_chars = 0usize;
    let mut ro_chars = 0usize;
    let mut vi_chars = 0usize;
    let mut es_chars = 0usize;
    let mut pt_chars = 0usize;
    let mut fr_chars = 0usize;

    for ch in text.chars() {
        if !ch.is_alphabetic() && !matches!(ch, '¿' | '¡') {
            continue;
        }
        let u = ch as u32;
        let lower = ch.to_lowercase().next().unwrap_or(ch);

        match u {
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            0x3040..=0x309F | 0x30A0..=0x30FF => kana += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => cjk += 1,
            0x0590..=0x05FF => hebrew += 1,
            0x0600..=0x06FF | 0x0750..=0x077F => {
                arabic += 1;
                if matches!(ch, 'پ' | 'چ' | 'ژ' | 'گ' | 'ک' | 'ی') {
                    persian_extra += 1;
                }
            }
            0x0370..=0x03FF => greek += 1,
            0x10A0..=0x10FF => georgian += 1,
            0x0530..=0x058F => armenian += 1,
            0x0E00..=0x0E7F => thai += 1,
            0x0E80..=0x0EFF => lao += 1,
            0x1780..=0x17FF => khmer += 1,
            0x1000..=0x109F => myanmar += 1,
            0x1200..=0x137F => ethiopic += 1,
            0x0900..=0x097F => devanagari += 1,
            0x0980..=0x09FF => bengali += 1,
            0x0A00..=0x0A7F => gurmukhi += 1,
            0x0A80..=0x0AFF => gujarati += 1,
            0x0B00..=0x0B7F => oriya += 1,
            0x0B80..=0x0BFF => tamil += 1,
            0x0C00..=0x0C7F => telugu += 1,
            0x0C80..=0x0CFF => kannada += 1,
            0x0D00..=0x0D7F => malayalam += 1,
            0x0D80..=0x0DFF => sinhala += 1,
            0x0400..=0x052F => {
                cyrillic += 1;
                match lower {
                    'і' | 'ї' | 'є' | 'ґ' => uk_chars += 1,
                    'ў' => be_chars += 1,
                    'ђ' | 'ј' | 'љ' | 'њ' | 'ћ' | 'џ' => sr_chars += 1,
                    'ә' | 'ғ' | 'қ' | 'ң' | 'ө' | 'ұ' | 'ү' | 'һ' => kk_chars += 1,
                    _ => {}
                }
            }
            _ if ch.is_ascii_alphabetic() || (0x00C0..=0x024F).contains(&u) || (0x1E00..=0x1EFF).contains(&u) || matches!(ch, '¿' | '¡') => {
                latin += 1;
                if (0x1EA0..=0x1EF9).contains(&u) || matches!(lower, 'ơ' | 'ư' | 'đ') {
                    vi_chars += 2;
                }
                match lower {
                    'ß' => de_chars += 3,
                    'ä' | 'ö' | 'ü' => de_chars += 1,
                    'ğ' | 'ı' | 'ş' => tr_chars += 2,
                    'ą' | 'ę' | 'ł' | 'ń' | 'ś' | 'ź' | 'ż' => pl_chars += 2,
                    'ř' | 'ů' | 'ě' | 'ď' | 'ť' | 'ň' => cs_chars += 2,
                    'ă' | 'ș' | 'ț' | 'ţ' => ro_chars += 2,
                    'ñ' | '¿' | '¡' => es_chars += 2,
                    'ã' | 'õ' => pt_chars += 2,
                    'œ' | 'è' | 'ê' | 'à' | 'ù' | 'ç' => fr_chars += 1,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    let total_letters = latin
        + cyrillic
        + hangul
        + kana
        + cjk
        + arabic
        + hebrew
        + greek
        + georgian
        + armenian
        + thai
        + lao
        + khmer
        + myanmar
        + ethiopic
        + devanagari
        + bengali
        + gurmukhi
        + gujarati
        + oriya
        + tamil
        + telugu
        + kannada
        + malayalam
        + sinhala;

    if total_letters == 0 {
        return fallback;
    }

    // Japanese mixes Kana + Kanji (CJK), so check Kana before pure CJK.
    if kana > 0 && (kana + cjk) * 3 >= total_letters {
        return "ja".to_string();
    }

    let non_latin_candidates = [
        (hangul, "ko"),
        (cjk, "zh"),
        (hebrew, "he"),
        (arabic, if persian_extra > 0 { "fa" } else { "ar" }),
        (greek, "el"),
        (georgian, "ka"),
        (armenian, "hy"),
        (thai, "th"),
        (lao, "lo"),
        (khmer, "km"),
        (myanmar, "my"),
        (ethiopic, "am"),
        (devanagari, "hi"),
        (bengali, "bn"),
        (gurmukhi, "pa"),
        (gujarati, "gu"),
        (oriya, "or"),
        (tamil, "ta"),
        (telugu, "te"),
        (kannada, "kn"),
        (malayalam, "ml"),
        (sinhala, "si"),
    ];

    if let Some(&(best_count, best_code)) = non_latin_candidates
        .iter()
        .max_by_key(|(cnt, _)| *cnt)
        .filter(|(cnt, _)| *cnt > 0 && *cnt >= cyrillic && *cnt >= latin)
    {
        let _ = best_count;
        return best_code.to_string();
    }

    if cyrillic > latin {
        if kk_chars > 0 {
            return "kk".to_string();
        }
        if sr_chars > 0 {
            return "sr".to_string();
        }
        if be_chars > 0 {
            return "be".to_string();
        }
        if uk_chars > 0 {
            return "uk".to_string();
        }
        return "ru".to_string();
    }

    // Latin script disambiguation: combine diacritic hints + common function words
    let mut scores: [(&str, usize); 10] = [
        ("vi", vi_chars),
        ("pl", pl_chars),
        ("cs", cs_chars),
        ("tr", tr_chars),
        ("ro", ro_chars),
        ("de", de_chars),
        ("es", es_chars),
        ("pt", pt_chars),
        ("fr", fr_chars),
        ("it", 0),
    ];
    let mut en_score = 0usize;

    for raw_word in text.split(|c: char| !c.is_alphabetic() && c != '\'') {
        if raw_word.is_empty() {
            continue;
        }
        let w = raw_word.to_lowercase();
        match w.as_str() {
            "the" | "and" | "with" | "from" | "this" | "that" | "your" | "have" | "will" | "for" => {
                en_score += 2;
            }
            "der" | "die" | "das" | "und" | "nicht" | "mit" | "für" | "auf" | "ist" => {
                scores[5].1 += 2;
            }
            "el" | "los" | "las" | "una" | "pero" | "como" | "para" | "está" | "por" => {
                scores[6].1 += 2;
            }
            "não" | "uma" | "você" | "muito" | "também" | "são" => {
                scores[7].1 += 2;
            }
            "les" | "des" | "dans" | "pour" | "avec" | "pas" | "une" | "est" | "sur" => {
                scores[8].1 += 2;
            }
            "gli" | "della" | "nella" | "sono" | "questo" | "anche" | "perché" => {
                scores[9].1 += 2;
            }
            "bir" | "için" | "olan" | "değil" | "gibi" | "daha" => {
                scores[3].1 += 2;
            }
            "jest" | "nie" | "się" | "oraz" | "tylko" => {
                scores[1].1 += 2;
            }
            _ => {}
        }
    }

    if let Some(&(code, top)) = scores.iter().max_by_key(|(_, sc)| *sc) {
        if top >= 2 && top > en_score {
            return code.to_string();
        }
    }

    // Default Latin language is English unless target is already English and fallback is another Latin language
    if en_score == 0 && tgt_base == "en" && !matches!(fallback.as_str(), "ru" | "uk" | "be" | "en") {
        return fallback;
    }

    "en".to_string()
}

/// Builds the `tinytranslate` control bitmask (`dec_ctrl_emb`) combining tone,
/// speaker/addressee gender, plural you, and regional/script locale variant bits.
pub fn build_ctrl_mask(
    tgt_locale: &str,
    tone: &str,
    speaker_gender: &str,
    addressee_gender: &str,
    plural_you: bool,
) -> u16 {
    let mut mask = tinytranslate::ctrl_mask_for_locale(tgt_locale);

    match tone.trim().to_ascii_lowercase().as_str() {
        "informal" => mask |= 1 << 1,
        "formal" => mask |= 1 << 2,
        _ => {}
    }

    match speaker_gender.trim().to_ascii_lowercase().as_str() {
        "female" | "f" => mask |= 1 << 0,
        "male" | "m" => mask |= 1 << 5,
        _ => {}
    }

    match addressee_gender.trim().to_ascii_lowercase().as_str() {
        "female" | "f" => mask |= 1 << 4,
        "male" | "m" => mask |= 1 << 6,
        _ => {}
    }

    if plural_you {
        mask |= 1 << 3;
    }

    mask
}

/// Runs a streaming translation synchronously on the current thread, invoking
/// `on_chunk` on every decoded step and returning the final translated string.
pub fn translate_stream_blocking(
    tr: &tinytranslate::Translator,
    text: &str,
    params: &TranslateParams,
    on_chunk: impl Fn(&str),
) -> String {
    if text.is_empty() {
        return String::new();
    }

    let opt = tinytranslate::TranslateOptions {
        is_html: params.is_html,
        beam: params.beam.clamp(1, 8),
        length_penalty: tinytranslate::DEFAULT_LENGTH_PENALTY,
        max_tokens_per_chunk: 0,
        ctrl_mask: build_ctrl_mask(
            &params.tgt_lang,
            &params.tone,
            &params.speaker_gender,
            &params.addressee_gender,
            params.plural_you,
        ),
    };

    let mut session = tr.start_stream(text, opt);
    let mut last = String::new();
    while let Some(step) = session.next_step() {
        on_chunk(&step);
        last = step;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_lang_code_normalizes_locales() {
        assert_eq!(base_lang_code("en-GB"), "en");
        assert_eq!(base_lang_code("zh-Hant"), "zh");
        assert_eq!(base_lang_code("zh-Hant-TW"), "zh");
        assert_eq!(base_lang_code("ru_RU"), "ru");
        assert_eq!(base_lang_code("  fr-CA  "), "fr");
        assert_eq!(base_lang_code("en"), "en");
        assert_eq!(base_lang_code(""), "");
    }

    #[test]
    fn detect_text_language_identifies_major_scripts_and_languages() {
        assert_eq!(detect_text_language("Привет, проверь сборку проекта", "en", "en"), "ru");
        assert_eq!(detect_text_language("Привіт, перевір збірку проєкту", "ru", "en"), "uk");
        assert_eq!(detect_text_language("Сәлем, жобаны тексеріңіз", "ru", "en"), "kk");
        assert_eq!(detect_text_language("Build the release binary and run tests", "ru", "ru"), "en");
        assert_eq!(detect_text_language("Bitte überprüfe die Einstellungen für das Fenster", "ru", "en"), "de");
        assert_eq!(detect_text_language("Les modèles sont déchargés de la mémoire", "ru", "en"), "fr");
        assert_eq!(detect_text_language("¿Cómo funciona la traducción offline para los usuarios?", "ru", "en"), "es");
        assert_eq!(detect_text_language("Bu özellik çevrimdışı çalışmak için tasarlandı", "ru", "en"), "tr");
        assert_eq!(detect_text_language("离线语音识别和翻译工具", "ru", "en"), "zh");
        assert_eq!(detect_text_language("オフライン音声認識と翻訳ツール", "ru", "en"), "ja");
        assert_eq!(detect_text_language("오프라인 음성 인식 및 번역 도구", "ru", "en"), "ko");
        assert_eq!(detect_text_language("أداة ترجمة فورية بدون إنترنت", "ru", "en"), "ar");
        assert_eq!(detect_text_language("ابزار تشخیص گفتار و ترجمه آفلاین", "ru", "en"), "fa");
        assert_eq!(detect_text_language("כלי תרגום וזיהוי דיבור מקומי", "ru", "en"), "he");
        assert_eq!(detect_text_language("Εργαλείο μετάφρασης εκτός σύνδεσης", "ru", "en"), "el");
        assert_eq!(detect_text_language("ऑफ़लाइन अनुवाद और आवाज़ पहचान", "ru", "en"), "hi");
        assert_eq!(detect_text_language("12345 !@#", "ru", "en"), "ru");
    }

    #[test]
    fn build_ctrl_mask_sets_all_flags_and_locale_bits() {
        assert_eq!(build_ctrl_mask("en-US", "neutral", "none", "none", false), 0);
        assert_eq!(
            build_ctrl_mask("ru", "informal", "neutral", "neutral", false),
            1 << 1
        );
        assert_eq!(
            build_ctrl_mask("ru", "formal", "neutral", "neutral", false),
            1 << 2
        );
        let combined = build_ctrl_mask("en-GB", "FORMAL", "Female", "Male", true);
        let expected_locale = tinytranslate::ctrl_mask_for_locale("en-GB");
        assert_ne!(expected_locale, 0);
        assert_eq!(
            combined,
            expected_locale | (1 << 2) | (1 << 0) | (1 << 6) | (1 << 3)
        );
    }
}
