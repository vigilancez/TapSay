//! Microphone capture (cpal) → 16 kHz mono i16 PCM chunks.
//!
//! cpal streams are !Send, so each capture runs on its own thread and is stopped by
//! dropping the returned handle. Opening the device happens asynchronously on that
//! thread so starting a session never blocks the engine event loop.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SampleRate, SizedSample};
use std::f64::consts::PI;
use std::sync::mpsc as std_mpsc;
use tokio::sync::mpsc::UnboundedSender;

pub const TARGET_RATE: u32 = 16_000;

/// Half-width of the Hann-windowed sinc kernel (16 taps total; ~0.16 ms at 48 kHz).
const SINC_HALF: usize = 8;

/// Audio frames delivered to consumers: 16 kHz mono PCM, an RMS level 0..1 for UI,
/// or a startup/device error reported asynchronously.
pub enum AudioMsg {
    Pcm(Vec<i16>),
    Level(f32),
    Error(String),
}

pub struct Capture {
    stop_tx: Option<std_mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Streaming anti-aliasing resampler + downmixer.
///
/// Uses direct passthrough when the device already runs at 16 kHz, and a Hann-windowed
/// sinc low-pass resampler otherwise so high-frequency noise does not alias into speech.
struct Resampler {
    in_rate: u32,
    channels: usize,
    pos: f64,
    pending: Vec<f32>,
}

impl Resampler {
    fn new(in_rate: u32, channels: usize) -> Self {
        let cap = ((in_rate as usize) / 20).max(512);
        let mut pending = Vec::with_capacity(cap + SINC_HALF);
        let pos = if in_rate == TARGET_RATE {
            0.0
        } else {
            // Prime with leading zeros so the first real sample can be emitted immediately.
            pending.resize(SINC_HALF, 0.0);
            SINC_HALF as f64
        };
        Self {
            in_rate,
            channels: channels.max(1),
            pos,
            pending,
        }
    }

    fn push_downmixed<T>(&mut self, interleaved: &[T])
    where
        T: SizedSample + cpal::Sample,
        f32: FromSample<T>,
    {
        if self.channels == 1 {
            self.pending
                .extend(interleaved.iter().map(|&s| f32::from_sample_(s)));
        } else {
            let inv = 1.0 / self.channels as f32;
            for frame in interleaved.chunks(self.channels) {
                let sum: f32 = frame.iter().map(|&s| f32::from_sample_(s)).sum();
                let scale = if frame.len() == self.channels {
                    inv
                } else {
                    1.0 / frame.len() as f32
                };
                self.pending.push(sum * scale);
            }
        }
    }

    fn process<T>(&mut self, interleaved: &[T]) -> Vec<i16>
    where
        T: SizedSample + cpal::Sample,
        f32: FromSample<T>,
    {
        self.push_downmixed(interleaved);

        if self.in_rate == TARGET_RATE {
            let out: Vec<i16> = self
                .pending
                .drain(..)
                .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .collect();
            return out;
        }

        let step = self.in_rate as f64 / TARGET_RATE as f64;
        // Cutoff slightly below target Nyquist (0.45 * TARGET_RATE) for anti-aliasing.
        let cutoff = (TARGET_RATE as f64 / self.in_rate as f64).min(1.0) * 0.90;
        let half = SINC_HALF as isize;
        let half_f = SINC_HALF as f64;

        let usable = self.pending.len().saturating_sub(SINC_HALF);
        let mut out = Vec::with_capacity(((usable as f64 - self.pos).max(0.0) / step) as usize + 1);

        while self.pos + half_f < self.pending.len() as f64 {
            let center = self.pos.floor() as isize;
            let frac = self.pos - center as f64;
            let mut sum = 0.0f64;
            let mut w_sum = 0.0f64;

            for k in -(half - 1)..=half {
                let x = k as f64 - frac;
                let sinc = if x.abs() < 1e-9 {
                    1.0
                } else {
                    let arg = PI * cutoff * x;
                    arg.sin() / arg
                };
                let win = 0.5 * (1.0 + (PI * x / half_f).cos());
                let w = sinc * win;
                let idx = (center + k) as usize;
                sum += self.pending[idx] as f64 * w;
                w_sum += w;
            }

            let sample = if w_sum.abs() > 1e-12 {
                (sum / w_sum) as f32
            } else {
                0.0
            };
            out.push((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            self.pos += step;
        }

        let drop_count = (self.pos.floor() as usize).saturating_sub(SINC_HALF);
        if drop_count > 0 {
            self.pending.drain(..drop_count);
            self.pos -= drop_count as f64;
        }
        out
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: UnboundedSender<AudioMsg>,
) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + cpal::Sample,
    f32: FromSample<T>,
{
    let mut rs = Resampler::new(config.sample_rate.0, config.channels as usize);
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let pcm = rs.process(data);
            if !pcm.is_empty() {
                let rms = (pcm.iter().map(|&s| (s as f32 / 32768.0).powi(2)).sum::<f32>()
                    / pcm.len() as f32)
                    .sqrt();
                let _ = tx.send(AudioMsg::Level(rms));
                let _ = tx.send(AudioMsg::Pcm(pcm));
            }
        },
        |e| crate::log::error(&format!("audio stream error: {e}")),
        None,
    )?;
    Ok(stream)
}

fn build_stream_for_format(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    tx: UnboundedSender<AudioMsg>,
) -> anyhow::Result<cpal::Stream> {
    match format {
        SampleFormat::F32 => build_stream::<f32>(device, config, tx),
        SampleFormat::I16 => build_stream::<i16>(device, config, tx),
        SampleFormat::U16 => build_stream::<u16>(device, config, tx),
        SampleFormat::I32 => build_stream::<i32>(device, config, tx),
        other => anyhow::bail!("unsupported sample format {other:?}"),
    }
}

/// Looks for a native 16 kHz input configuration (preferring mono + F32/I16) so we can
/// skip software resampling entirely when the audio driver supports it.
fn native_16k_config(device: &cpal::Device) -> Option<(cpal::StreamConfig, SampleFormat)> {
    let target = SampleRate(TARGET_RATE);
    let mut best: Option<(u8, cpal::StreamConfig, SampleFormat)> = None;
    let ranges = device.supported_input_configs().ok()?;
    for range in ranges {
        if range.min_sample_rate() > target || range.max_sample_rate() < target {
            continue;
        }
        let format = range.sample_format();
        if !matches!(
            format,
            SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32
        ) {
            continue;
        }
        let channels = range.channels();
        let rank = (if channels == 1 { 0 } else { 4 })
            + match format {
                SampleFormat::I16 => 0,
                SampleFormat::F32 => 1,
                SampleFormat::I32 => 2,
                _ => 3,
            };
        let cfg: cpal::StreamConfig = range.with_sample_rate(target).into();
        if best.as_ref().map(|(r, _, _)| rank < *r).unwrap_or(true) {
            best = Some((rank, cfg, format));
        }
    }
    best.map(|(_, cfg, fmt)| (cfg, fmt))
}

fn open_stream(
    device_name: &str,
    tx: &UnboundedSender<AudioMsg>,
) -> anyhow::Result<cpal::Stream> {
    let host = cpal::default_host();
    let device = if device_name.is_empty() {
        None
    } else {
        host.input_devices()?
            .find(|d| d.name().map(|n| n == device_name).unwrap_or(false))
    };
    let device = match device {
        Some(d) => d,
        None => host
            .default_input_device()
            .ok_or_else(|| anyhow::anyhow!("没有找到麦克风"))?,
    };
    let dev_name = device.name().unwrap_or_default();

    // Prefer native 16 kHz if the driver accepts it; otherwise fall back to device default.
    if let Some((cfg, fmt)) = native_16k_config(&device) {
        if let Ok(stream) = build_stream_for_format(&device, &cfg, fmt, tx.clone()) {
            crate::log::info(&format!(
                "mic: {dev_name} {}Hz {}ch {:?} (native 16k)",
                cfg.sample_rate.0, cfg.channels, fmt
            ));
            return Ok(stream);
        }
    }

    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    crate::log::info(&format!(
        "mic: {dev_name} {}Hz {}ch {:?}",
        config.sample_rate.0, config.channels, format
    ));
    build_stream_for_format(&device, &config, format, tx.clone())
}

/// Starts capturing asynchronously on a dedicated thread.
///
/// Returns immediately so the caller is never blocked by WASAPI device enumeration or
/// stream initialisation. Startup errors are reported via `AudioMsg::Error`.
pub fn start(device_name: &str, tx: UnboundedSender<AudioMsg>) -> anyhow::Result<Capture> {
    let device_name = device_name.to_string();
    let (stop_tx, stop_rx) = std_mpsc::channel::<()>();

    let thread = std::thread::Builder::new()
        .name("audio-capture".into())
        .spawn(move || match open_stream(&device_name, &tx) {
            Ok(stream) => {
                // If the session was already stopped/cancelled while opening, exit cleanly.
                if stop_rx.try_recv().is_ok() {
                    drop(stream);
                    return;
                }
                if let Err(e) = stream.play() {
                    let _ = tx.send(AudioMsg::Error(format!("{e}")));
                    drop(stream);
                    return;
                }
                let _ = stop_rx.recv();
                drop(stream);
            }
            Err(e) => {
                let _ = tx.send(AudioMsg::Error(format!("{e:#}")));
            }
        })?;

    Ok(Capture {
        stop_tx: Some(stop_tx),
        thread: Some(thread),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[i16]) -> f64 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum: f64 = samples
            .iter()
            .map(|&s| {
                let f = s as f64 / i16::MAX as f64;
                f * f
            })
            .sum();
        (sum / samples.len() as f64).sqrt()
    }

    #[test]
    fn passthrough_at_16khz() {
        let mut rs = Resampler::new(16_000, 1);
        let input: Vec<f32> = (0..160).map(|i| (i as f32 / 160.0) * 0.5).collect();
        let out = rs.process(&input);
        assert_eq!(out.len(), 160);
        assert!((out[80] as f32 / i16::MAX as f32 - 0.25).abs() < 0.001);
    }

    #[test]
    fn preserves_in_band_1khz_sine_from_48khz() {
        let mut rs = Resampler::new(48_000, 1);
        let input: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / 48_000.0).sin() as f32 * 0.8)
            .collect();
        let out = rs.process(&input);
        // Expected RMS of 0.8-amplitude sine is 0.8 / sqrt(2) ≈ 0.5657.
        let steady = &out[32..out.len() - 32];
        let expected = 0.8 / 2.0f64.sqrt();
        let actual = rms(steady);
        assert!(
            (actual - expected).abs() < 0.03,
            "1kHz passband RMS {actual:.4} drifted from {expected:.4}"
        );
    }

    #[test]
    fn attenuates_aliasing_15khz_sine_from_48khz() {
        let mut rs = Resampler::new(48_000, 1);
        // 15 kHz at 48 kHz aliases directly to 1 kHz under naive linear decimation.
        let input: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 15_000.0 * i as f64 / 48_000.0).sin() as f32 * 0.8)
            .collect();
        let out = rs.process(&input);
        let steady = &out[32..out.len() - 32];
        let actual = rms(steady);
        // Must be attenuated by > 25 dB (RMS < 0.03).
        assert!(
            actual < 0.03,
            "15kHz stopband tone was not sufficiently attenuated: RMS={actual:.4}"
        );
    }
}
