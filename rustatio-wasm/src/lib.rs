mod grid;
mod instances;
mod state;

#[cfg(target_arch = "wasm32")]
pub use rustatio_core::logger::set_log_callback;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn init() {
    console_error_panic_hook::set_once();
}
