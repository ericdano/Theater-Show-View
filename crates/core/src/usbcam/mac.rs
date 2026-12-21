//! Mac: AVFoundation captures, VideoToolbox (the Mac's hardware encoder) makes H.264.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureOutput,
    AVCaptureSession, AVCaptureSessionPreset1280x720, AVCaptureSessionPreset1920x1080, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex, kCMSampleAttachmentKey_NotSync,
    kCMTimeInvalid, kCMVideoCodecType_H264,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty, kVTCompressionPropertyKey_AllowFrameReordering,
    kVTCompressionPropertyKey_AverageBitRate, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTEncodeFrameOptionKey_ForceKeyFrame, kVTProfileLevel_H264_Baseline_AutoLevel,
};

use super::{Encoded, Settings, Sink, UsbDevice, length_prefixed_to_annex_b};

fn video() -> Result<&'static objc2_av_foundation::AVMediaType, String> {
    unsafe { AVMediaTypeVideo }.ok_or_else(|| "This Mac has no video capture".to_string())
}

pub fn devices() -> Result<Vec<UsbDevice>, String> {
    let video = video()?;
    #[allow(deprecated)]
    // The discovery session wants every device type named; this lists them all.
    let list = unsafe { AVCaptureDevice::devicesWithMediaType(video) };
    Ok(list
        .iter()
        .map(|d| unsafe { UsbDevice { id: d.uniqueID().to_string(), name: d.localizedName().to_string() } })
        .collect())
}

/// Ask for camera access if the Mac hasn't been told yet; wait for the answer.
fn allowed() -> Result<(), String> {
    let video = video()?;
    let denied = || {
        "The Mac isn't letting Theater Show View use cameras: turn it on in System Settings → Privacy & Security → Camera"
            .to_string()
    };
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(video) } {
        AVAuthorizationStatus::Authorized => Ok(()),
        AVAuthorizationStatus::NotDetermined => {
            let (tx, rx) = std::sync::mpsc::channel();
            let block = RcBlock::new(move |ok: Bool| {
                let _ = tx.send(ok.as_bool());
            });
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block) };
            match rx.recv_timeout(Duration::from_secs(120)) {
                Ok(true) => Ok(()),
                Ok(false) => Err(denied()),
                Err(_) => Err("No answer to the Mac's camera access question".into()),
            }
        }
        _ => Err(denied()),
    }
}

/// What the capture queue and the encoder share.
struct Shared {
    settings: Settings,
    key: Arc<AtomicBool>,
    sink: Sink,
    encoder: Mutex<Option<Encoder>>,
    /// Width and height of what's being encoded (high and low 32 bits).
    size: AtomicU64,
    failed: AtomicBool,
}

struct Encoder {
    session: CFRetained<VTCompressionSession>,
    width: usize,
    height: usize,
}

// SAFETY: a compression session may be used from any thread; here it is only
// used under the `encoder` lock (encoding) or by VideoToolbox (its callback).
unsafe impl Send for Encoder {}
unsafe impl Sync for Encoder {}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            self.session.complete_frames(kCMTimeInvalid);
            self.session.invalidate();
        }
    }
}

impl Shared {
    fn fail(&self, msg: String) {
        if !self.failed.swap(true, Ordering::Relaxed) {
            (self.sink)(Err(msg));
        }
    }

    /// A picture from the camera: encode it.
    fn picture(&self, sample: &CMSampleBuffer) {
        if self.failed.load(Ordering::Relaxed) {
            return;
        }
        let Some(image) = (unsafe { sample.image_buffer() }) else {
            return;
        };
        self.encode(&image, unsafe { sample.presentation_time_stamp() });
    }

    fn encode(&self, image: &CVPixelBuffer, time: CMTime) {
        let (width, height) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image));
        let mut encoder = self.encoder.lock().unwrap();
        if encoder.as_ref().is_none_or(|e| e.width != width || e.height != height) {
            *encoder = None;
            match self.encoder(width, height) {
                Ok(e) => *encoder = Some(e),
                Err(e) => return self.fail(e),
            }
            self.size.store(((width as u64) << 32) | height as u64, Ordering::Relaxed);
            self.key.store(true, Ordering::Relaxed);
        }
        let Some(enc) = encoder.as_ref() else { return };
        let force = self.key.swap(false, Ordering::Relaxed);
        let props = force.then(|| {
            CFDictionary::<CFString, CFBoolean>::from_slices(
                &[unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame }],
                &[CFBoolean::new(true)],
            )
        });
        let status = unsafe {
            enc.session.encode_frame(
                image,
                time,
                kCMTimeInvalid,
                props.as_deref().map(|p| p.as_opaque()),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 {
            // A dropped frame: make the next one a key frame so viewers recover.
            self.key.store(true, Ordering::Relaxed);
        }
    }

    fn encoder(&self, width: usize, height: usize) -> Result<Encoder, String> {
        let mut out: *mut VTCompressionSession = ptr::null_mut();
        let status = unsafe {
            VTCompressionSession::create(
                None,
                width as i32,
                height as i32,
                kCMVideoCodecType_H264,
                None,
                None,
                None,
                Some(encoded),
                self as *const Shared as *mut c_void,
                NonNull::from(&mut out),
            )
        };
        let Some(session) = NonNull::new(out).filter(|_| status == 0) else {
            return Err(format!("The Mac's video encoder wouldn't start (error {status})"));
        };
        let session = unsafe { CFRetained::from_raw(session) };
        let s = &self.settings;
        let set = |key: &CFString, value: &CFType| unsafe { VTSessionSetProperty(&session, key, Some(value)) };
        let yes: &CFType = CFBoolean::new(true);
        let no: &CFType = CFBoolean::new(false);
        unsafe {
            set(kVTCompressionPropertyKey_RealTime, yes);
            set(kVTCompressionPropertyKey_AllowFrameReordering, no);
            set(kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_Baseline_AutoLevel);
            let bitrate = Settings { width: width as u32, height: height as u32, fps: s.fps }.bitrate();
            set(kVTCompressionPropertyKey_AverageBitRate, &CFNumber::new_i32(bitrate as i32));
            set(kVTCompressionPropertyKey_ExpectedFrameRate, &CFNumber::new_i32(s.fps as i32));
            set(kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, &CFNumber::new_i32(2));
        }
        Ok(Encoder { session, width, height })
    }
}

/// VideoToolbox hands back an encoded picture.
unsafe extern "C-unwind" fn encoded(
    refcon: *mut c_void,
    _frame: *mut c_void,
    status: i32,
    _flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: the refcon is the `Shared` that owns the session, and outlives it.
    let shared = unsafe { &*(refcon as *const Shared) };
    if status != 0 || sample.is_null() {
        shared.key.store(true, Ordering::Relaxed);
        return;
    }
    let sample = unsafe { &*sample };
    match unsafe { annex_b(sample) } {
        Some((data, key)) => {
            let size = shared.size.load(Ordering::Relaxed);
            let micros = unsafe { (sample.presentation_time_stamp().seconds() * 1e6) as i64 };
            (shared.sink)(Ok(Encoded { data, key, micros, width: (size >> 32) as u32, height: size as u32 }));
        }
        None => shared.key.store(true, Ordering::Relaxed),
    }
}

/// An encoded sample as Annex B, with SPS and PPS before key frames; and whether it is one.
unsafe fn annex_b(sample: &CMSampleBuffer) -> Option<(Vec<u8>, bool)> {
    let key = unsafe { sample.sample_attachments_array(false) }
        .filter(|a| a.count() > 0)
        .map(|a| unsafe { a.value_at_index(0) } as *const CFDictionary)
        .filter(|d| !d.is_null())
        .is_none_or(|d| {
            let not_sync = unsafe { (*d).value(kCMSampleAttachmentKey_NotSync as *const CFString as *const c_void) };
            not_sync.is_null() || !unsafe { &*(not_sync as *const CFBoolean) }.as_bool()
        });
    let block = unsafe { sample.data_buffer() }?;
    let len = unsafe { block.data_length() };
    let mut raw = vec![0u8; len];
    if len == 0 || unsafe { block.copy_data_bytes(0, len, NonNull::new(raw.as_mut_ptr().cast())?) } != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(len + 64);
    let mut nal_len = 4usize;
    if key {
        let desc = unsafe { sample.format_description() }?;
        let mut count = 0usize;
        let mut header: i32 = 0;
        let mut i = 0;
        loop {
            let (mut p, mut n): (*const u8, usize) = (ptr::null(), 0);
            let status = unsafe {
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(&desc, i, &mut p, &mut n, &mut count, &mut header)
            };
            if status != 0 || p.is_null() {
                break;
            }
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
            i += 1;
            if i >= count {
                break;
            }
        }
        if (1..=4).contains(&header) {
            nal_len = header as usize;
        }
    }
    length_prefixed_to_annex_b(&raw, nal_len, &mut out);
    Some((out, key))
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "TheaterShowViewUsbCameraDelegate"]
    #[ivars = Arc<Shared>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Delegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn picture(&self, _output: &AVCaptureOutput, sample: &CMSampleBuffer, _connection: &AVCaptureConnection) {
            self.ivars().picture(sample);
        }
    }
);

/// A running camera: stops when dropped.
pub struct Running {
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureVideoDataOutput>,
    _delegate: Retained<Delegate>,
    _queue: DispatchRetained<DispatchQueue>,
}

// SAFETY: AVCaptureSession and its output may be stopped from any thread; the
// delegate is only called on its own queue.
unsafe impl Send for Running {}
// SAFETY: nothing is reachable through a shared reference.
unsafe impl Sync for Running {}

impl Drop for Running {
    fn drop(&mut self) {
        unsafe {
            self.session.stopRunning();
            self.output.setSampleBufferDelegate_queue(None, None);
        }
    }
}

pub fn open(id: &str, settings: Settings, key: Arc<AtomicBool>, sink: Sink) -> Result<Running, String> {
    let device = unsafe { AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)) }
        .ok_or_else(|| "That camera isn't plugged in".to_string())?;
    allowed()?;
    let name = unsafe { device.localizedName() }.to_string();
    let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
        .map_err(|e| format!("Couldn't open {name}: {}", e.localizedDescription()))?;

    let session = unsafe { AVCaptureSession::new() };
    let output = unsafe { AVCaptureVideoDataOutput::new() };
    let shared = Arc::new(Shared {
        settings,
        key,
        sink,
        encoder: Mutex::new(None),
        size: AtomicU64::new(0),
        failed: AtomicBool::new(false),
    });
    let delegate: Retained<Delegate> = {
        let this = Delegate::alloc().set_ivars(shared);
        unsafe { msg_send![super(this), init] }
    };
    let queue = DispatchQueue::new("theatershowview.usbcamera", DispatchQueueAttr::SERIAL);
    unsafe {
        session.beginConfiguration();
        let presets = if settings.height >= 1080 {
            [AVCaptureSessionPreset1920x1080, AVCaptureSessionPreset1280x720]
        } else {
            [AVCaptureSessionPreset1280x720, AVCaptureSessionPreset1280x720]
        };
        if let Some(p) = presets.into_iter().find(|p| session.canSetSessionPreset(p)) {
            session.setSessionPreset(p);
        }
        if !session.canAddInput(&input) {
            session.commitConfiguration();
            return Err(format!("{name} is busy (another app may be using it)"));
        }
        session.addInput(&input);
        let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        // SAFETY: CFString and NSString are the same object (toll-free bridged).
        let format_key = &*(kCVPixelBufferPixelFormatTypeKey as *const CFString as *const NSString);
        let settings = NSDictionary::from_slices(&[format_key], &[&*format as &objc2::runtime::AnyObject]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*delegate)), Some(&queue));
        if !session.canAddOutput(&output) {
            session.commitConfiguration();
            return Err(format!("Couldn't capture from {name}"));
        }
        session.addOutput(&output);
        session.commitConfiguration();
        session.startRunning();
        if !session.isRunning() {
            return Err(format!("{name} wouldn't start"));
        }
    }
    Ok(Running { session, output, _delegate: delegate, _queue: queue })
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };

    /// A moving test picture, NV12.
    fn picture(width: usize, height: usize, n: usize) -> CFRetained<CVPixelBuffer> {
        let mut out: *mut CVPixelBuffer = ptr::null_mut();
        let r = unsafe {
            CVPixelBufferCreate(
                None,
                width,
                height,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                None,
                NonNull::from(&mut out),
            )
        };
        assert_eq!(r, 0);
        let buf = unsafe { CFRetained::from_raw(NonNull::new(out).unwrap()) };
        unsafe {
            CVPixelBufferLockBaseAddress(&buf, CVPixelBufferLockFlags(0));
            for plane in 0..2 {
                let base = CVPixelBufferGetBaseAddressOfPlane(&buf, plane) as *mut u8;
                let row = CVPixelBufferGetBytesPerRowOfPlane(&buf, plane);
                let rows = if plane == 0 { height } else { height / 2 };
                for y in 0..rows {
                    for x in 0..width {
                        *base.add(y * row + x) = ((x + y + n * 4) % 220 + 16) as u8;
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(&buf, CVPixelBufferLockFlags(0));
        }
        buf
    }

    /// The encoder half of a USB camera (this needs no camera): pictures in,
    /// Annex B H.264 out, baseline, SPS/PPS on key frames, key frames on request.
    /// `USBCAM_DUMP=file.h264` keeps the video to check with ffprobe.
    #[test]
    fn encodes_pictures_to_h264() {
        let got = Arc::new(Mutex::new(Vec::<Encoded>::new()));
        let sink: Sink = {
            let got = got.clone();
            Box::new(move |r| got.lock().unwrap().push(r.expect("encoded")))
        };
        let key = Arc::new(AtomicBool::new(true));
        let shared = Arc::new(Shared {
            settings: Settings { width: 1280, height: 720, fps: 30 },
            key: key.clone(),
            sink,
            encoder: Mutex::new(None),
            size: AtomicU64::new(0),
            failed: AtomicBool::new(false),
        });
        for n in 0..90 {
            if n == 45 {
                key.store(true, Ordering::Relaxed);
            }
            shared.encode(&picture(1280, 720, n), unsafe { CMTime::new(n as i64, 30) });
        }
        if let Some(e) = shared.encoder.lock().unwrap().as_ref() {
            unsafe { e.session.complete_frames(kCMTimeInvalid) };
        }
        let got = got.lock().unwrap();
        assert!(got.len() >= 85, "only {} frames came out", got.len());
        let first = &got[0];
        assert!(first.key && super::super::has_sps(&first.data), "the first frame is a key frame with its SPS");
        assert_eq!(super::super::profile(&first.data), 66, "baseline");
        assert_eq!((first.width, first.height), (1280, 720));
        assert!(got.iter().all(|e| e.data.starts_with(&[0, 0, 0, 1])));
        let keys: Vec<usize> = got.iter().enumerate().filter(|(_, e)| e.key).map(|(i, _)| i).collect();
        assert!(keys.contains(&45), "a key frame when asked: {keys:?}");
        assert!(got.iter().filter(|e| e.key).all(|e| super::super::has_sps(&e.data)));
        assert!(got.windows(2).all(|w| w[1].micros > w[0].micros), "in order");
        if let Ok(path) = std::env::var("USBCAM_DUMP") {
            let all: Vec<u8> = got.iter().flat_map(|e| e.data.iter().copied()).collect();
            std::fs::write(path, all).unwrap();
        }
    }
}
