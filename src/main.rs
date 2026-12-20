#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod block_models;
mod cache_bundle;
mod config;
mod constants;
mod current_block;
mod custom_block_keys;
mod custom_export_keys;
mod export;
mod import;
mod modals;
mod models;
mod nbt;
mod rendering;
mod resource_id;
mod shapes;
mod textures;
mod transactions;
mod ui;
mod user_settings;
mod variants_constants;
mod viewport;
mod world;

use eframe::egui;

fn main() -> eframe::Result {
    let mut logger =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    // With `Config::LOG_TO_FILE` on, the log, slow frames included, goes to
    // a file beside the caches, started afresh on each run. With it off the
    // log goes to the console, which a release build does not have.
    if config::Config::LOG_TO_FILE {
        match std::fs::File::create(constants::LOG_FILE) {
            Ok(file) => {
                logger.target(env_logger::Target::Pipe(Box::new(file)));
            }
            Err(err) => eprintln!("could not create {}: {err}", constants::LOG_FILE),
        }
    }
    logger.init();

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        depth_buffer: 32,
        viewport: egui::ViewportBuilder::default()
            .with_title("Minecraft NBT Editor")
            .with_inner_size([1440.0, 900.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Minecraft NBT Editor",
        native_options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
