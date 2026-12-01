mod audio;
mod config;
mod hotkeys;
mod tray;

use anyhow::Result;

fn main() -> Result<()> {
    let config = config::load()?;
    let _tray_icon = tray::TrayIconHandle::create()?;
    let hotkeys = hotkeys::HotkeyManager::register(&config.songs)?;
    let mut audio = audio::AudioRuntime::start(&config)?;

    println!("Global hotkeys are active. Close this process to exit.");
    loop {
        if let Some(song_index) = hotkeys.next_song_trigger() {
            audio.trigger(song_index);
        } else {
            hotkeys.wait_for_event();
        }
    }
}
