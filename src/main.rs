#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod block_models;
mod config;
mod constants;
mod custom_block_keys;
mod export;
mod import;
mod models;
mod nbt;
mod rendering;
mod shapes;
mod textures;
mod transactions;
mod ui;
mod variants_constants;
mod viewport;
mod world;

use eframe::egui;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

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
