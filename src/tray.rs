use anyhow::{Context, Result};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const ICON_SIZE: u32 = 32;

pub(crate) struct TrayIconHandle {
    _icon: TrayIcon,
}

impl TrayIconHandle {
    pub(crate) fn create() -> Result<Self> {
        let icon = Icon::from_rgba(icon_pixels(), ICON_SIZE, ICON_SIZE)
            .context("failed to create system tray icon")?;
        let tray_icon = TrayIconBuilder::new()
            .with_tooltip("Soundboard is running")
            .with_icon(icon)
            .build()
            .context("failed to create system tray icon")?;
        Ok(Self { _icon: tray_icon })
    }
}

fn icon_pixels() -> Vec<u8> {
    let mut pixels = vec![0_u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
    let center = (ICON_SIZE as i32 - 1) / 2;
    for y in 0..ICON_SIZE as i32 {
        for x in 0..ICON_SIZE as i32 {
            let offset = ((y * ICON_SIZE as i32 + x) * 4) as usize;
            let distance_squared = (x - center).pow(2) + (y - center).pow(2);
            if distance_squared <= 14_i32.pow(2) {
                pixels[offset..offset + 4].copy_from_slice(&[42, 112, 194, 255]);
            }
            if (x - center).abs() <= 2 && (y - center).abs() <= 9 {
                pixels[offset..offset + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::{ICON_SIZE, icon_pixels};

    #[test]
    fn creates_complete_rgba_icon() {
        let pixels = icon_pixels();

        assert_eq!(pixels.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] == 255));
    }
}
