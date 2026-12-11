#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod data;
mod desktop;
mod ui;

fn main() {
    env_logger::init();
    app::run();
}
