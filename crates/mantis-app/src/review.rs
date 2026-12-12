//! Read-only web entry points. Only the two bundled examples can be opened by URL.
use wasm_bindgen::prelude::*;

pub fn requested() -> bool {
    web_sys::window()
        .and_then(|window| window.location().hash().ok())
        .is_some_and(|hash| hash.starts_with("#review"))
}

#[wasm_bindgen]
pub fn review_font() -> Vec<u8> {
    crate::text_outline::OUTLINE_FONT.to_vec()
}

#[wasm_bindgen]
pub fn review_sample(name: &str) -> Result<Vec<u8>, String> {
    let bytes: &[u8] = match name {
        "facade" => include_bytes!("../../../examples/review/facade.mantis"),
        "lamp" => include_bytes!("../../../examples/review/lamp.mantis"),
        _ => return Err("Unknown review sample".into()),
    };
    Ok(bytes.to_vec())
}

#[wasm_bindgen]
pub fn review_compare(
    bytes: &[u8],
    from: Option<usize>,
    to: Option<usize>,
) -> Result<String, String> {
    let view = mantis_review::review(bytes, from, to)?;
    serde_json::to_string(&view).map_err(|error| error.to_string())
}
