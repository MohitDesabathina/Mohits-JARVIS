//! The default microphone, as one channel at the rate asked for.

use std::sync::mpsc::{Receiver, Sender, channel};

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use sherpa_onnx::LinearResampler;

pub const BLOCKED: &str = "The microphone is silent. Check that it isn't muted, and that desktop \
                           apps may use it in your computer's privacy settings.";

type Sound = Result<Vec<f32>, String>;

pub struct Microphone {
    pub sound: Receiver<Sound>,
    _stream: Stream, // Dropping it turns the microphone off.
}

fn told(error: &cpal::Error) -> String {
    match error.kind() {
        ErrorKind::PermissionDenied => "JARVIS isn't allowed to use the microphone. Allow desktop \
                                        apps to use it in your computer's privacy settings."
            .into(),
        ErrorKind::DeviceBusy => "Another app is using the microphone.".into(),
        ErrorKind::DeviceNotAvailable => "The microphone was disconnected.".into(),
        _ => format!("The microphone failed: {error}"),
    }
}

pub fn open(rate: u32) -> Result<Microphone, String> {
    let device = cpal::default_host().default_input_device();
    let device = device.ok_or("I can't find a microphone.")?;
    let supported = device.default_input_config().map_err(|e| told(&e))?;
    let (sender, sound) = channel();
    let config: StreamConfig = supported.config();
    let build = match supported.sample_format() {
        SampleFormat::F32 => stream::<f32>,
        SampleFormat::I16 => stream::<i16>,
        SampleFormat::I32 => stream::<i32>,
        SampleFormat::U8 => stream::<u8>,
        other => return Err(format!("This microphone's format, {other}, isn't supported.")),
    };
    let stream = build(&device, config, rate, sender)?;
    stream.play().map_err(|e| told(&e))?;
    Ok(Microphone { sound, _stream: stream })
}

fn stream<T>(
    device: &Device,
    config: StreamConfig,
    rate: u32,
    sender: Sender<Sound>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let resampler = LinearResampler::create(config.sample_rate as i32, rate as i32)
        .ok_or("This microphone's sample rate isn't supported.")?;
    let errors = sender.clone();
    let heard = move |data: &[T], _: &_| {
        let mono: Vec<f32> = data
            .chunks_exact(channels)
            .map(|frame| frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32)
            .collect();
        let _ = sender.send(Ok(resampler.resample(&mono, false))); // Fails once nobody listens.
    };
    let failed = move |error: cpal::Error| {
        // These lose a moment of sound at most.
        if !matches!(error.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
            let _ = errors.send(Err(told(&error)));
        }
    };
    device.build_input_stream(config, heard, failed, None).map_err(|e| told(&e))
}
