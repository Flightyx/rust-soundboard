use std::collections::HashMap;
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::config::SongConfig;

pub(crate) struct HotkeyManager {
    _manager: GlobalHotKeyManager,
    song_by_hotkey: HashMap<u32, usize>,
}

impl HotkeyManager {
    pub(crate) fn register(songs: &[SongConfig]) -> Result<Self> {
        let manager =
            GlobalHotKeyManager::new().context("failed to create global hotkey manager")?;
        let mut song_by_hotkey = HashMap::with_capacity(songs.len());

        for (song_index, song) in songs.iter().enumerate() {
            let hotkey = HotKey::from_str(&song.shortcut).with_context(|| {
                format!("invalid shortcut {:?} for {}", song.shortcut, song.file)
            })?;
            if song_by_hotkey.insert(hotkey.id(), song_index).is_some() {
                bail!("shortcut {:?} is configured more than once", song.shortcut);
            }
            manager
                .register(hotkey)
                .with_context(|| format!("failed to register shortcut {:?}", song.shortcut))?;
        }

        Ok(Self {
            _manager: manager,
            song_by_hotkey,
        })
    }

    pub(crate) fn next_song_trigger(&self) -> Option<usize> {
        pump_platform_events();
        let event = GlobalHotKeyEvent::receiver().try_recv().ok()?;
        if event.state != HotKeyState::Pressed {
            return None;
        }
        self.song_by_hotkey.get(&event.id).copied()
    }

    pub(crate) fn wait_for_event(&self) {
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "windows")]
fn pump_platform_events() {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };

    // SAFETY: MSG is a plain Win32 output structure; PeekMessageW initializes it before use.
    let mut message = unsafe { std::mem::zeroed::<MSG>() };
    while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
        // SAFETY: `message` was filled by PeekMessageW and remains valid for these calls.
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn pump_platform_events() {}
