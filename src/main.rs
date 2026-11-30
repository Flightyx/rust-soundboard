use std::error::Error;
use std::io;
use std::thread;
use std::time::Duration;

use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::{
    HeapRb,
    traits::{Consumer, Producer, Split},
};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Resampler, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Config {
    input_device: String,
    output_device: String,
    input_volume: f32,
}

fn main() -> Result<(), Box<dyn Error>> {
    let config: Config = toml::from_str(&std::fs::read_to_string("config.toml")?)?;
    if !config.input_volume.is_finite() || config.input_volume < 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input_volume must be a finite, non-negative number",
        )
        .into());
    }

    let host = cpal::default_host();

    // Select devices by case-insensitive substring matches from config.toml.
    let input_device = host
        .input_devices()?
        .find(|device| description_contains(device, &config.input_device))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no input device matching {:?} found", config.input_device),
            )
        })?;
    let input_supported = input_device.default_input_config()?;
    let input_config = input_supported.config();

    let output_device = host
        .output_devices()?
        .find(|device| description_contains(device, &config.output_device))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no output device matching {:?} found", config.output_device),
            )
        })?;
    let output_supported = output_device.default_output_config()?;
    let output_config = output_supported.config();

    // The ring buffers carry f32 samples, so both streams must match.
    if input_supported.sample_format() != SampleFormat::F32
        || output_supported.sample_format() != SampleFormat::F32
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "default input and output devices must support f32 audio",
        )
        .into());
    }

    let input_channels = input_config.channels as usize;
    let output_channels = output_config.channels as usize;
    let input_rate = input_config.sample_rate as f64;
    let output_rate = output_config.sample_rate as f64;

    // Capture mono frames, resample off the audio callbacks, then queue for playback.
    let (mut input_producer, mut input_consumer) = HeapRb::<f32>::new(32_768).split();
    let (mut output_producer, mut output_consumer) = HeapRb::<f32>::new(65_536).split();

    let input_volume = config.input_volume;
    let input_stream = input_device.build_input_stream::<f32, _, _>(
        input_config,
        move |samples: &[f32], _| {
            for frame in samples.chunks_exact(input_channels) {
                let mono = frame
                    .iter()
                    .map(|sample| sample * input_volume)
                    .sum::<f32>()
                    / input_channels as f32;
                let _ = input_producer.try_push(mono.clamp(-1.0, 1.0));
            }
        },
        |error| eprintln!("audio input stream error: {error}"),
        None,
    )?;

    let output_stream = output_device.build_output_stream::<f32, _, _>(
        output_config,
        move |samples: &mut [f32], _| {
            for frame in samples.chunks_mut(output_channels) {
                let mono = output_consumer.try_pop().unwrap_or(0.0);
                frame.fill(mono);
            }
        },
        |error| eprintln!("audio output stream error: {error}"),
        None,
    )?;

    let mut resampler = Async::<f32>::new_sinc(
        output_rate / input_rate,
        10.0,
        &SincInterpolationParameters {
            sinc_len: 64,
            f_cutoff: Some(0.95),
            interpolation: SincInterpolationType::Cubic,
            oversampling_factor: 64,
            window: WindowFunction::BlackmanHarris2,
        },
        512,
        1,
        rubato::FixedAsync::Input,
    )?;
    let mut input_block = Vec::with_capacity(512);

    thread::spawn(move || {
        loop {
            let needed = resampler.input_frames_next();
            while input_block.len() < needed {
                if let Some(sample) = input_consumer.try_pop() {
                    input_block.push(sample);
                } else {
                    thread::sleep(Duration::from_millis(1));
                }
            }

            let input = match InterleavedSlice::new(&input_block, 1, needed) {
                Ok(input) => input,
                Err(error) => {
                    eprintln!("audio resampler input error: {error}");
                    input_block.clear();
                    continue;
                }
            };
            match resampler.process(&input, None) {
                Ok(output) => {
                    for sample in output.take_data() {
                        let _ = output_producer.try_push(sample);
                    }
                }
                Err(error) => eprintln!("audio resampler error: {error}"),
            }
            input_block.clear();
        }
    });

    // Start capture and playback, then keep the streams alive.
    input_stream.play()?;
    output_stream.play()?;

    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

fn description_contains(device: &cpal::Device, needle: &str) -> bool {
    device.description().is_ok_and(|description| {
        description
            .name()
            .to_lowercase()
            .contains(&needle.to_lowercase())
    })
}
