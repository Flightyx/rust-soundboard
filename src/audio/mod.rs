mod media;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, SampleFormat, Stream, StreamConfig, SupportedBufferSize};
use ringbuf::{
    HeapProd, HeapRb,
    traits::{Consumer, Producer, Split},
};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Resampler, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

use crate::config::{Config, SongConfig};

const INPUT_BUFFER_CAPACITY: usize = 32_768;
const OUTPUT_BUFFER_CAPACITY: usize = 65_536;
const TRIGGER_BUFFER_CAPACITY: usize = 128;
const RESAMPLER_CHUNK_SIZE: usize = 512;
const PREFERRED_CALLBACK_FRAMES: u32 = 2_048;
const ERROR_REPORT_INTERVAL: Duration = Duration::from_secs(5);

pub(crate) struct AudioRuntime {
    _input_stream: Stream,
    _output_stream: Stream,
    trigger_producer: HeapProd<usize>,
}

impl AudioRuntime {
    pub(crate) fn start(config: &Config) -> Result<Self> {
        let devices = AudioDevices::select(config)?;
        let songs = load_songs(&config.songs, devices.output_rate)?;
        let (input_stream, output_stream, trigger_producer) =
            build_streams(config, devices, songs)?;

        input_stream
            .play()
            .context("failed to start input stream")?;
        output_stream
            .play()
            .context("failed to start output stream")?;
        Ok(Self {
            _input_stream: input_stream,
            _output_stream: output_stream,
            trigger_producer,
        })
    }

    pub(crate) fn trigger(&mut self, song_index: usize) {
        let _ = self.trigger_producer.try_push(song_index);
    }
}

struct AudioDevices {
    input_device: Device,
    input_config: StreamConfig,
    output_device: Device,
    output_config: StreamConfig,
    input_rate: f64,
    output_rate: f64,
}

impl AudioDevices {
    fn select(config: &Config) -> Result<Self> {
        let host = cpal::default_host();
        let input_device = find_input_device(&host, &config.input_device)?;
        let input_supported = input_device
            .default_input_config()
            .context("failed to get input device default configuration")?;
        let output_device = find_output_device(&host, &config.output_device)?;
        let output_supported = output_device
            .default_output_config()
            .context("failed to get output device default configuration")?;

        if input_supported.sample_format() != SampleFormat::F32
            || output_supported.sample_format() != SampleFormat::F32
        {
            bail!("default input and output devices must support f32 audio");
        }

        let mut input_config = input_supported.config();
        let mut output_config = output_supported.config();
        request_larger_callback_buffer(&mut input_config, input_supported.buffer_size());
        request_larger_callback_buffer(&mut output_config, output_supported.buffer_size());
        Ok(Self {
            input_device,
            input_rate: input_config.sample_rate as f64,
            input_config,
            output_device,
            output_rate: output_config.sample_rate as f64,
            output_config,
        })
    }
}

fn request_larger_callback_buffer(config: &mut StreamConfig, supported: &SupportedBufferSize) {
    if let SupportedBufferSize::Range { min, max } = supported {
        config.buffer_size = BufferSize::Fixed(PREFERRED_CALLBACK_FRAMES.clamp(*min, *max));
    }
}

fn find_input_device(host: &cpal::Host, name: &str) -> Result<Device> {
    host.input_devices()
        .context("failed to enumerate input devices")?
        .find(|device| description_contains(device, name))
        .with_context(|| format!("no input device matching {name:?} found"))
}

fn find_output_device(host: &cpal::Host, name: &str) -> Result<Device> {
    host.output_devices()
        .context("failed to enumerate output devices")?
        .find(|device| description_contains(device, name))
        .with_context(|| format!("no output device matching {name:?} found"))
}

fn description_contains(device: &Device, needle: &str) -> bool {
    device.description().is_ok_and(|description| {
        description
            .name()
            .to_lowercase()
            .contains(&needle.to_lowercase())
    })
}

fn load_songs(songs: &[SongConfig], output_rate: f64) -> Result<Vec<Arc<[f32]>>> {
    songs
        .iter()
        .map(|song| {
            let samples = media::load_song(&song.file, output_rate)
                .with_context(|| format!("failed to load song {}", song.file))?;
            println!("Loaded {} on {}", song.file, song.shortcut);
            Ok(Arc::<[f32]>::from(samples))
        })
        .collect()
}

fn build_streams(
    config: &Config,
    devices: AudioDevices,
    songs: Vec<Arc<[f32]>>,
) -> Result<(Stream, Stream, HeapProd<usize>)> {
    let input_channels = devices.input_config.channels as usize;
    let output_channels = devices.output_config.channels as usize;
    let (mut input_producer, input_consumer) = HeapRb::<f32>::new(INPUT_BUFFER_CAPACITY).split();
    let (output_producer, mut output_consumer) = HeapRb::<f32>::new(OUTPUT_BUFFER_CAPACITY).split();
    let (trigger_producer, mut trigger_consumer) =
        HeapRb::<usize>::new(TRIGGER_BUFFER_CAPACITY).split();

    let input_volume = config.input_volume;
    let input_errors = Arc::new(StreamErrorReporter::new("input"));
    let input_error_reporter = Arc::clone(&input_errors);
    let input_stream = devices.input_device.build_input_stream::<f32, _, _>(
        devices.input_config,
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
        move |error| input_error_reporter.report(error),
        None,
    )?;

    let mut music_positions = vec![usize::MAX; songs.len()];
    let output_errors = Arc::new(StreamErrorReporter::new("output"));
    let output_error_reporter = Arc::clone(&output_errors);
    let output_stream = devices.output_device.build_output_stream::<f32, _, _>(
        devices.output_config,
        move |samples: &mut [f32], _| {
            while let Some(song_index) = trigger_consumer.try_pop() {
                if let Some(position) = music_positions.get_mut(song_index) {
                    *position = 0;
                }
            }
            for frame in samples.chunks_mut(output_channels) {
                let mut mixed = output_consumer.try_pop().unwrap_or(0.0);
                for (song, position) in songs.iter().zip(&mut music_positions) {
                    if let Some(sample) = song.get(*position) {
                        mixed += sample;
                        *position += 1;
                    }
                }
                frame.fill(mixed.clamp(-1.0, 1.0));
            }
        },
        move |error| output_error_reporter.report(error),
        None,
    )?;

    spawn_input_resampler(
        input_consumer,
        output_producer,
        devices.input_rate,
        devices.output_rate,
    )?;
    Ok((input_stream, output_stream, trigger_producer))
}

struct StreamErrorReporter {
    stream_name: &'static str,
    last_report_millis: AtomicU64,
}

impl StreamErrorReporter {
    fn new(stream_name: &'static str) -> Self {
        Self {
            stream_name,
            last_report_millis: AtomicU64::new(0),
        }
    }

    fn report(&self, error: impl std::fmt::Display) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis() as u64);
        let previous = self.last_report_millis.load(Ordering::Relaxed);
        if now.saturating_sub(previous) < ERROR_REPORT_INTERVAL.as_millis() as u64 {
            return;
        }
        if self
            .last_report_millis
            .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            eprintln!("audio {} stream error: {error}", self.stream_name);
        }
    }
}

fn spawn_input_resampler(
    mut input_consumer: ringbuf::HeapCons<f32>,
    mut output_producer: HeapProd<f32>,
    input_rate: f64,
    output_rate: f64,
) -> Result<()> {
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
        RESAMPLER_CHUNK_SIZE,
        1,
        rubato::FixedAsync::Input,
    )
    .context("failed to create input sample-rate converter")?;
    thread::spawn(move || {
        let mut input_block = Vec::with_capacity(RESAMPLER_CHUNK_SIZE);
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
    Ok(())
}
