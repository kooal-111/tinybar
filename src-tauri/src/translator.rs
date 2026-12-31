//! Translation helpers built on top of `tinytranslate`.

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

/// Builds the `tinytranslate` control bitmask (`dec_ctrl_emb`) combining tone,
/// speaker/addressee gender, plural you, and regional/script locale variant bits.
///
/// Bit layout:
/// - bit 0: speaker_female
/// - bit 1: informal
/// - bit 2: formal
/// - bit 3: plural_you
/// - bit 4: addressee_female
/// - bit 5: speaker_male
/// - bit 6: addressee_male
/// - bits 7..9: regional/script variant from `tinytranslate::ctrl_mask_for_locale`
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
        assert_eq!(
            build_ctrl_mask("ru", "neutral", "female", "neutral", false),
            1 << 0
        );
        assert_eq!(
            build_ctrl_mask("ru", "neutral", "male", "neutral", false),
            1 << 5
        );
        assert_eq!(
            build_ctrl_mask("ru", "neutral", "neutral", "female", false),
            1 << 4
        );
        assert_eq!(
            build_ctrl_mask("ru", "neutral", "neutral", "male", false),
            1 << 6
        );
        assert_eq!(
            build_ctrl_mask("ru", "neutral", "neutral", "neutral", true),
            1 << 3
        );

        let combined = build_ctrl_mask("en-GB", "FORMAL", "Female", "Male", true);
        let expected_locale = tinytranslate::ctrl_mask_for_locale("en-GB");
        assert_ne!(expected_locale, 0);
        assert_eq!(
            combined,
            expected_locale | (1 << 2) | (1 << 0) | (1 << 6) | (1 << 3)
        );

        let pt_pt = build_ctrl_mask("pt-PT", "informal", "male", "female", false);
        assert_eq!(
            pt_pt,
            tinytranslate::ctrl_mask_for_locale("pt-PT") | (1 << 1) | (1 << 5) | (1 << 4)
        );

        let sr_latn = build_ctrl_mask("sr-Latn", "neutral", "f", "m", true);
        assert_eq!(
            sr_latn,
            tinytranslate::ctrl_mask_for_locale("sr-Latn") | (1 << 0) | (1 << 6) | (1 << 3)
        );
    }
}
