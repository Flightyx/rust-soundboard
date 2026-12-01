use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Resampler, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub(crate) fn load_song(file: &str, output_rate: f64) -> Result<Vec<f32>> {
    let path = root_mp3_path(file)?;
    let source_rate_and_samples = decode_mp3(&path)?;
    resample_mono(
        &source_rate_and_samples.1,
        source_rate_and_samples.0,
        output_rate,
    )
}

fn root_mp3_path(file: &str) -> Result<PathBuf> {
    let path = Path::new(file);
    let is_root_file = path.file_name().and_then(|name| name.to_str()) == Some(file);
    let is_mp3 = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"));
    if !is_root_file || !is_mp3 {
        bail!("song file must be an MP3 filename in the project root: {file:?}");
    }
    if !path.is_file() {
        bail!("configured MP3 file does not exist: {file}");
    }
    Ok(path.to_path_buf())
}

fn decode_mp3(path: &Path) -> Result<(f64, Vec<f32>)> {
    let source = std::fs::File::open(path)
        .with_context(|| format!("failed to open MP3 file {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .with_context(|| format!("failed to read MP3 file {}", path.display()))?;
    let (track_id, codec_params) = {
        let track = format
            .default_track(TrackType::Audio)
            .context("MP3 has no audio track")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .context("MP3 codec parameters are missing")?;
        (track.id, params.clone())
    };
    let source_rate = codec_params
        .sample_rate
        .context("MP3 sample rate is unknown")? as f64;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
        .context("failed to create MP3 decoder")?;
    let mut mono = Vec::new();

    while let Some(packet) = format.next_packet().context("failed to read MP3 packet")? {
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => continue,
            Err(error) => return Err(error).context("failed to decode MP3 packet"),
        };
        let channels = decoded.spec().channels().count();
        let mut interleaved = vec![0.0_f32; decoded.samples_interleaved()];
        decoded.copy_to_slice_interleaved(&mut interleaved);
        mono.extend(
            interleaved
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
    }

    if mono.is_empty() {
        bail!("MP3 contains no audio samples");
    }
    Ok((source_rate, mono))
}

fn resample_mono(samples: &[f32], input_rate: f64, output_rate: f64) -> Result<Vec<f32>> {
    if (input_rate - output_rate).abs() < f64::EPSILON {
        return Ok(samples.to_vec());
    }

    let ratio = output_rate / input_rate;
    let mut resampler = Async::<f32>::new_sinc(
        ratio,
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
    )
    .context("failed to create MP3 sample-rate converter")?;
    let input_frames = resampler.input_frames_next();
    let output_frames = (samples.len() as f64 * ratio).round() as usize;
    let padded_len = samples.len().div_ceil(input_frames) * input_frames;
    let mut padded = Vec::with_capacity(padded_len);
    padded.extend_from_slice(samples);
    padded.resize(padded_len, 0.0);

    let mut converted = Vec::with_capacity(output_frames);
    for block in padded.chunks_exact(input_frames) {
        let input = InterleavedSlice::new(block, 1, input_frames)
            .context("failed to create MP3 resampler input")?;
        converted.extend(
            resampler
                .process(&input, None)
                .context("failed to resample MP3 audio")?
                .take_data(),
        );
    }
    converted.truncate(output_frames);
    Ok(converted)
}
