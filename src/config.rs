use std::fs::{self, OpenOptions};
use std::io::{self, Write};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const CONFIG_PATH: &str = "config.toml";
const CONFIG_TEMPLATE: &str = include_str!("../templates/config.toml");

#[derive(Debug, Deserialize)]
pub(crate) struct Config {
    pub(crate) input_device: String,
    pub(crate) output_device: String,
    pub(crate) input_volume: f32,
    pub(crate) songs: Vec<SongConfig>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SongConfig {
    pub(crate) file: String,
    pub(crate) shortcut: String,
}

pub(crate) fn load() -> Result<Config> {
    ensure_file_exists()?;
    let config =
        toml::from_str(&fs::read_to_string(CONFIG_PATH).context("failed to read config.toml")?)
            .context("failed to parse config.toml")?;
    validate(&config)?;
    Ok(config)
}

fn ensure_file_exists() -> io::Result<()> {
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(CONFIG_PATH)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error),
    };

    file.write_all(
        CONFIG_TEMPLATE
            .replace("{{OUTPUT_DEVICE}}", platform_output_device())
            .as_bytes(),
    )?;
    println!("Created config.toml from the template; review its device names and settings.");
    Ok(())
}

fn platform_output_device() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "CABLE Input"
    }
    #[cfg(target_os = "macos")]
    {
        "BlackHole"
    }
    #[cfg(target_os = "linux")]
    {
        "PipeWire"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        ""
    }
}

fn validate(config: &Config) -> Result<()> {
    if !config.input_volume.is_finite() || config.input_volume < 0.0 {
        bail!("input_volume must be a finite, non-negative number");
    }
    if config.songs.is_empty() {
        bail!("configure at least one [[songs]] entry in config.toml");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Config, SongConfig, validate};

    fn config(input_volume: f32, songs: Vec<SongConfig>) -> Config {
        Config {
            input_device: "input".to_owned(),
            output_device: "output".to_owned(),
            input_volume,
            songs,
        }
    }

    #[test]
    fn rejects_negative_input_volume() {
        let config = config(
            -0.1,
            vec![SongConfig {
                file: "a.mp3".to_owned(),
                shortcut: "CTRL+O".to_owned(),
            }],
        );

        assert!(validate(&config).is_err());
    }

    #[test]
    fn accepts_configured_song() {
        let config = config(
            1.0,
            vec![SongConfig {
                file: "a.mp3".to_owned(),
                shortcut: "CTRL+O".to_owned(),
            }],
        );

        assert!(validate(&config).is_ok());
    }
}
