//! Windows: Media Foundation reads the camera (decoding MJPEG to NV12 when the
//! camera sends that), and the H.264 encoder that comes with Windows encodes.
//!
//! Every Media Foundation object lives on the camera's own thread.

use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface, PWSTR};

use super::{Encoded, Settings, Sink, UsbDevice, has_sps};

/// Media Foundation (and COM) started on this thread; stopped when dropped.
struct Mf;

impl Mf {
    fn start() -> Result<Mf, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| format!("Media Foundation didn't start: {e}"))?;
        }
        Ok(Mf)
    }
}

impl Drop for Mf {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {}", e.message())
}

/// The video capture devices, as activation objects.
fn sources() -> Result<Vec<IMFActivate>, String> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).map_err(err("Couldn't list cameras"))?;
        let attrs = attrs.ok_or("Couldn't list cameras")?;
        attrs
            .SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)
            .map_err(err("Couldn't list cameras"))?;
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attrs, &mut list, &mut count).map_err(err("Couldn't list cameras"))?;
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            if let Some(a) = std::ptr::read(list.add(i)) {
                out.push(a);
            }
        }
        if !list.is_null() {
            CoTaskMemFree(Some(list as *const _));
        }
        Ok(out)
    }
}

fn string(a: &IMFActivate, key: &GUID) -> Option<String> {
    unsafe {
        let mut p = PWSTR::null();
        let mut n = 0u32;
        a.GetAllocatedString(key, &mut p, &mut n).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub fn devices() -> Result<Vec<UsbDevice>, String> {
    let _mf = Mf::start()?;
    Ok(sources()?
        .iter()
        .filter_map(|a| {
            Some(UsbDevice {
                id: string(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)?,
                name: string(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_else(|| "Camera".into()),
            })
        })
        .collect())
}

/// A running camera: its thread stops when this is dropped.
pub struct Running {
    stop: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn open(id: &str, settings: Settings, key: Arc<AtomicBool>, sink: Sink) -> Result<Running, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let (id, halt) = (id.to_string(), stop.clone());
    std::thread::Builder::new()
        .name("usb camera".into())
        .spawn(move || {
            let _mf = match Mf::start() {
                Ok(m) => m,
                Err(e) => return drop(tx.send(Err(e))),
            };
            let mut cam = match Camera::open(&id, settings) {
                Ok(c) => c,
                Err(e) => return drop(tx.send(Err(e))),
            };
            let _ = tx.send(Ok(()));
            while !halt.load(Ordering::Relaxed) {
                if let Err(e) = cam.step(&key, &sink) {
                    sink(Err(e));
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(())) => Ok(Running { stop }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("The camera didn't start".into()),
    }
}

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

struct Camera {
    reader: IMFSourceReader,
    encoder: IMFTransform,
    codec: Option<ICodecAPI>,
    width: u32,
    height: u32,
    /// The encoder's SPS and PPS (Annex B), for key frames that come without them.
    header: Vec<u8>,
    out_size: u32,
    provides: bool,
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn video_type(subtype: &GUID, width: u32, height: u32, fps: u32) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(t)
    }
}

impl Camera {
    fn open(id: &str, s: Settings) -> Result<Camera, String> {
        unsafe {
            let device = sources()?
                .into_iter()
                .find(|a| string(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).as_deref() == Some(id))
                .ok_or("That camera isn't plugged in")?;
            let name = string(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_else(|| "The camera".into());
            let source: IMFMediaSource =
                device.ActivateObject().map_err(|e| format!("Couldn't open {name}: {}", e.message()))?;

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2).map_err(err("Couldn't open the camera"))?;
            let attrs = attrs.ok_or("Couldn't open the camera")?;
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)
                .map_err(|e| format!("Couldn't read {name}: {}", e.message()))?;

            // The camera's own format closest to what was asked: MJPEG is what
            // gets webcams to 1080p at 30 frames a second over USB.
            let mut best: Option<(i64, IMFMediaType, u32, u32, u32)> = None;
            let mut i = 0;
            while let Ok(t) = reader.GetNativeMediaType(STREAM, i) {
                i += 1;
                let (Ok(size), Ok(rate), Ok(sub)) =
                    (t.GetUINT64(&MF_MT_FRAME_SIZE), t.GetUINT64(&MF_MT_FRAME_RATE), t.GetGUID(&MF_MT_SUBTYPE))
                else {
                    continue;
                };
                let (w, h) = ((size >> 32) as u32, size as u32);
                let (num, den) = ((rate >> 32) as u32, (rate as u32).max(1));
                let fps = num / den;
                if w % 2 == 1 || h % 2 == 1 || w > 1920 || h > 1080 {
                    continue;
                }
                let kind = if sub == MFVideoFormat_MJPG {
                    0
                } else if sub == MFVideoFormat_NV12 || sub == MFVideoFormat_YUY2 {
                    1
                } else {
                    2
                };
                let score = -(i64::from(w.abs_diff(s.width)) + i64::from(h.abs_diff(s.height))) * 100
                    - i64::from(fps.abs_diff(s.fps)) * 10
                    - kind;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, t, w, h, fps.clamp(5, 60)));
                }
            }
            let (_, native, width, height, fps) = best.ok_or_else(|| format!("{name} has no picture format to use"))?;
            reader.SetCurrentMediaType(STREAM, None, &native).map_err(err("Couldn't set the camera's format"))?;
            let nv12 = video_type(&MFVideoFormat_NV12, width, height, fps).map_err(err("Camera format"))?;
            reader
                .SetCurrentMediaType(STREAM, None, &nv12)
                .map_err(|e| format!("Windows can't turn {name}'s pictures into video: {}", e.message()))?;

            let encoder = h264_encoder()?;
            let codec = encoder.cast::<ICodecAPI>().ok();
            let bitrate = Settings { width, height, fps }.bitrate();
            if let Some(c) = &codec {
                let _ = c.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                let _ = c.SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                );
                let _ = c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate));
                let _ = c.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps * 2));
            }
            let out = video_type(&MFVideoFormat_H264, width, height, fps).map_err(err("Encoder format"))?;
            let _ = out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate);
            let _ = out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32);
            encoder.SetOutputType(0, &out, 0).map_err(err("The H.264 encoder refused the picture size"))?;
            let input = video_type(&MFVideoFormat_NV12, width, height, fps).map_err(err("Encoder format"))?;
            encoder.SetInputType(0, &input, 0).map_err(err("The H.264 encoder refused the pictures"))?;
            let _ = encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);

            let mut cam =
                Camera { reader, encoder, codec, width, height, header: Vec::new(), out_size: 0, provides: false };
            cam.output_changed();
            Ok(cam)
        }
    }

    /// Read what the encoder now gives: buffer size and its SPS/PPS.
    fn output_changed(&mut self) {
        unsafe {
            if let Ok(info) = self.encoder.GetOutputStreamInfo(0) {
                self.provides = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
                self.out_size = info.cbSize.max(self.width * self.height);
            }
            if let Ok(t) = self.encoder.GetOutputCurrentType(0)
                && let Ok(n) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)
            {
                let mut blob = vec![0u8; n as usize];
                if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None).is_ok() {
                    self.header = blob;
                }
            }
        }
    }

    /// Read one picture from the camera, encode it, hand on what comes out.
    fn step(&mut self, key: &AtomicBool, sink: &Sink) -> Result<(), String> {
        unsafe {
            let mut flags = 0u32;
            let mut sample = None;
            self.reader
                .ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(|e| format!("The camera stopped: {}", e.message()))?;
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                return Err("The camera stopped (unplugged?)".into());
            }
            let Some(sample) = sample else { return Ok(()) };
            if key.swap(false, Ordering::Relaxed)
                && let Some(c) = &self.codec
            {
                let _ = c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
            if self.encoder.ProcessInput(0, &sample, 0).is_err() {
                key.store(true, Ordering::Relaxed);
                return Ok(());
            }
            loop {
                let out_sample = if self.provides {
                    None
                } else {
                    let s = MFCreateSample().map_err(err("Out of memory"))?;
                    s.AddBuffer(&MFCreateMemoryBuffer(self.out_size).map_err(err("Out of memory"))?)
                        .map_err(err("Out of memory"))?;
                    Some(s)
                };
                let mut buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(out_sample),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let r = self.encoder.ProcessOutput(0, &mut buf, &mut status);
                let got = ManuallyDrop::take(&mut buf[0].pSample);
                drop(ManuallyDrop::take(&mut buf[0].pEvents));
                match r {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        if let Ok(t) = self.encoder.GetOutputAvailableType(0, 0) {
                            let _ = self.encoder.SetOutputType(0, &t, 0);
                        }
                        self.output_changed();
                        continue;
                    }
                    Err(e) => return Err(format!("The H.264 encoder stopped: {}", e.message())),
                }
                let Some(got) = got else { continue };
                if let Some(enc) = self.encoded(&got) {
                    sink(Ok(enc));
                }
            }
        }
    }

    fn encoded(&self, sample: &IMFSample) -> Option<Encoded> {
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().ok()?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            buffer.Lock(&mut p, None, Some(&mut len)).ok()?;
            let bytes = std::slice::from_raw_parts(p, len as usize).to_vec();
            let _ = buffer.Unlock();
            if bytes.is_empty() {
                return None;
            }
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let data = if key && !has_sps(&bytes) && !self.header.is_empty() {
                [self.header.as_slice(), &bytes].concat()
            } else {
                bytes
            };
            let micros = sample.GetSampleTime().unwrap_or(0) / 10;
            Some(Encoded { data, key, micros, width: self.width, height: self.height })
        }
    }
}

/// The H.264 encoder Windows comes with (a software one: it takes pictures and
/// gives video back in step, which hardware encoders don't promise).
fn h264_encoder() -> Result<IMFTransform, String> {
    unsafe {
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut list,
            &mut count,
        )
        .map_err(err("No H.264 encoder on this computer"))?;
        let mut found = Vec::new();
        for i in 0..count as usize {
            if let Some(a) = std::ptr::read(list.add(i)) {
                found.push(a);
            }
        }
        if !list.is_null() {
            CoTaskMemFree(Some(list as *const _));
        }
        found
            .iter()
            .find_map(|a| a.ActivateObject::<IMFTransform>().ok())
            .ok_or_else(|| "No H.264 encoder on this computer (Windows N editions need the Media Feature Pack)".into())
    }
}
