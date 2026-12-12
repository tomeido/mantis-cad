//! MantisCAD GUI — native and wasm entry points.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(not(target_arch = "wasm32"))]
mod cad_io;
mod chain_panel;
mod commands;
mod design_panel;
mod dimension_series;
#[cfg(not(target_arch = "wasm32"))]
mod grasshopper;
mod key_backup;
mod node_editor;
#[cfg(target_arch = "wasm32")]
mod review;
mod state;
mod sync;
mod text_outline;
mod util;
mod viewport;
mod workspace;
mod workspace_file;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("MantisCAD")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../packaging/mantis-cad.png"
                ))
                .expect("the bundled MantisCAD icon is a valid PNG"),
            ),
        // Avoid a 4x multisampled framebuffer: it increases GPU memory and
        // prevents startup on some software/remote OpenGL implementations.
        multisampling: 0,
        depth_buffer: 24,
        ..Default::default()
    };
    eframe::run_native(
        "MantisCAD",
        options,
        Box::new(|cc| Ok(Box::new(app::MantisApp::new(cc)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast as _;

    // A review must never initialize editor persistence, a signing identity or sync.
    if review::requested() {
        return;
    }
    let web_options = eframe::WebOptions {
        depth_buffer: 24,
        ..Default::default()
    };
    wasm_bindgen_futures::spawn_local(async move {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("no browser document");
        let canvas = document
            .get_element_by_id("mantis_canvas")
            .expect("no element with id mantis_canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("mantis_canvas is not a <canvas>");
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(app::MantisApp::new(cc)))),
            )
            .await;
        // Swap the loading indicator out once the app is up (or show the error).
        if let Some(loading) = document.get_element_by_id("loading") {
            match &result {
                Ok(()) => loading.remove(),
                Err(e) => {
                    loading.set_text_content(Some(&format!("MantisCAD failed to start: {e:?}")))
                }
            }
        }
    });
}
