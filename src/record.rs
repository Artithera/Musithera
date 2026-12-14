use crate::project::{Asset, Frame, RATE};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    Sample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Default)]
struct Buffer {
    frames: Vec<Frame>,
    error: Option<String>,
}
pub struct Recorder {
    stream: cpal::Stream,
    buffer: Arc<Mutex<Buffer>>,
    rate: u32,
    pub started: Instant,
    pub at: f64,
}

fn input<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    buf: Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream>
where
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let max = config.sample_rate.0 as usize * 600;
    let errors = buf.clone();
    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            if let Ok(mut b) = buf.lock() {
                for frame in data.chunks_exact(channels) {
                    if b.frames.len() >= max {
                        break;
                    }
                    b.frames.push([
                        f32::from_sample(frame[0]),
                        f32::from_sample(frame[channels.min(2) - 1]),
                    ]);
                }
            }
        },
        move |e| {
            if let Ok(mut b) = errors.lock() {
                b.error = Some(e.to_string())
            }
        },
        None,
    )?)
}
impl Recorder {
    pub fn start(at: f64) -> Result<Self> {
        let device = cpal::default_host()
            .default_input_device()
            .context("No default recording device")?;
        let spec = device.default_input_config()?;
        let config = spec.config();
        let buffer = Arc::new(Mutex::new(Buffer::default()));
        let stream = match spec.sample_format() {
            SampleFormat::F32 => input::<f32>(&device, &config, buffer.clone())?,
            SampleFormat::I16 => input::<i16>(&device, &config, buffer.clone())?,
            SampleFormat::U16 => input::<u16>(&device, &config, buffer.clone())?,
            _ => bail!("Use a 16 bit or floating point input device"),
        };
        stream.play()?;
        Ok(Self {
            stream,
            buffer,
            rate: config.sample_rate.0,
            started: Instant::now(),
            at,
        })
    }
    pub fn finish(self) -> Result<Asset> {
        drop(self.stream);
        let mut b = self
            .buffer
            .lock()
            .map_err(|_| anyhow::anyhow!("Input disconnected"))?;
        if let Some(e) = &b.error {
            bail!("Input error. {e}")
        }
        let data = std::mem::take(&mut b.frames);
        ensure!(!data.is_empty(), "No audio recorded");
        let samples = if self.rate == RATE {
            data
        } else {
            let step = self.rate as f64 / RATE as f64;
            (0..(data.len() as f64 / step) as usize)
                .map(|i| {
                    let x = i as f64 * step;
                    let f = x.fract() as f32;
                    let a = data[x as usize];
                    let z = data.get(x as usize + 1).unwrap_or(&a);
                    [a[0] + (z[0] - a[0]) * f, a[1] + (z[1] - a[1]) * f]
                })
                .collect()
        };
        Asset::from_frames("Recording".into(), samples, None)
    }
}
