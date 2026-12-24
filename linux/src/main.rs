mod ai_playlist;
mod accent;
mod theme;
mod api;
mod art;
mod buffer;
mod config;
mod daily_genres;
mod discover;
mod genre_clean;
mod genre_knowledge;
mod genre_map;
mod listen;
mod lyrics;
mod lyrics_api;
mod mixes;
mod order;
mod player;
mod plays;
mod quality;
mod radio_api;
mod requests;
mod replaygain;
mod rt;
mod settings_logic;
mod stats_api;
mod stats_model;
mod sync;
mod ui;
mod update;

use adw::prelude::*;
use gtk::gio;

pub const APP_ID: &str = "dev.dickey.Stereo";

fn main() -> gtk::glib::ExitCode {
    gst::init().expect("GStreamer failed to initialise");
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::default())
        .build();
    app.connect_startup(|_| { let c = config::load_config(); ui::setup_style(c.accent.as_deref(), c.theme.as_deref()) });
    app.connect_activate(ui::activate);
    app.run()
}
