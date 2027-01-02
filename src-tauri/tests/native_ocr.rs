use tinybar_lib::ocr::{
    decode_png_to_bgra, encode_bgra_to_png_data_url, recognize_region_text, CapturedScreen,
    OcrSelectionRect,
};

#[test]
#[ignore = "requires a native OCR engine and English language support"]
fn recognize_rendered_caption() {
    let (bgra, width, height) =
        decode_png_to_bgra(include_bytes!("fixtures/caption.png")).expect("decode OCR fixture");
    let screen = CapturedScreen {
        png_data_url: encode_bgra_to_png_data_url(&bgra, width, height).unwrap(),
        bgra,
        width,
        height,
        origin_x: 0,
        origin_y: 0,
        scale_factor: 1.0,
    };
    let selection = OcrSelectionRect {
        x: 0,
        y: 0,
        width,
        height,
        scale_factor: 1.0,
    };
    let text = recognize_region_text(&screen, &selection).expect("native OCR");
    println!("Recognized caption: {text}");
    let normalized = text.to_ascii_lowercase();
    assert!(normalized.contains("hello") && normalized.contains("2027"));
}
