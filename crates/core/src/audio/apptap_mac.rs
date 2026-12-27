//! Mac: capture what one app plays (Music, QLab…) with a Core Audio process
//! tap (macOS 14.2 and later), without a virtual audio device. The app keeps
//! playing to its speakers as usual; the tap gets a mono copy.
//!
//! A tap is read through a private aggregate device made for it. The tap API
//! is looked up when used, not linked, so the app still starts on older Macs.
//! The Mac asks once to allow "system audio recording" (Info.plist:
//! NSAudioCaptureUsageDescription); until allowed, the tap is silent.

use std::ffi::{CStr, c_void};
use std::ptr::{self, NonNull};
use std::sync::Mutex;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{Message, msg_send};
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart, AudioDeviceStop,
    AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice, AudioObjectGetPropertyData,
    AudioObjectGetPropertyDataSize, AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertySelector,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceMainSubDeviceKey, kAudioAggregateDeviceNameKey,
    kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
    kAudioAggregateDeviceUIDKey, kAudioDevicePropertyDeviceUID, kAudioDevicePropertyStreams, kAudioHardwarePropertyDefaultSystemOutputDevice,
    kAudioHardwarePropertyProcessObjectList, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
    kAudioObjectSystemObject, kAudioProcessPropertyBundleID, kAudioProcessPropertyIsRunningOutput,
    kAudioProcessPropertyPID, kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey,
    kAudioTapPropertyFormat,
};
use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};

/// Gets the app's sound, mixed to mono.
pub type OnPcm = Box<dyn FnMut(&[f32]) + Send>;

/// Apps offered even when they aren't open: bundle id, name.
const KNOWN: &[(&str, &str)] = &[
    ("com.apple.Music", "Music"),
    ("com.figure53.QLab.5", "QLab 5"),
    ("com.figure53.QLab.4", "QLab 4"),
    ("com.spotify.client", "Spotify"),
];

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

fn addr(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// A fixed-size property.
fn get<T: Copy>(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<T> {
    let a = addr(selector);
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut size = std::mem::size_of::<T>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&a),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::new(value.as_mut_ptr().cast()).unwrap(),
        )
    };
    (status == 0 && size as usize == std::mem::size_of::<T>()).then(|| unsafe { value.assume_init() })
}

/// A list of object ids.
fn get_ids(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Vec<AudioObjectID> {
    let a = addr(selector);
    let mut size = 0u32;
    if unsafe { AudioObjectGetPropertyDataSize(object, NonNull::from(&a), 0, ptr::null(), NonNull::from(&mut size)) } != 0 {
        return Vec::new();
    }
    let mut ids = vec![0 as AudioObjectID; size as usize / std::mem::size_of::<AudioObjectID>()];
    if ids.is_empty() {
        return ids;
    }
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&a),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::new(ids.as_mut_ptr().cast()).unwrap(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(size as usize / std::mem::size_of::<AudioObjectID>());
    ids
}

/// How many input streams a device has (an audio interface used as the output
/// has its own inputs; they come before the tap in the aggregate device).
fn input_streams(device: AudioObjectID) -> usize {
    let a = AudioObjectPropertyAddress {
        mSelector: kAudioDevicePropertyStreams,
        mScope: kAudioObjectPropertyScopeInput,
        mElement: kAudioObjectPropertyElementMain,
    };
    let mut size = 0u32;
    if unsafe { AudioObjectGetPropertyDataSize(device, NonNull::from(&a), 0, ptr::null(), NonNull::from(&mut size)) } != 0 {
        return 0;
    }
    size as usize / std::mem::size_of::<AudioObjectID>()
}

/// A CFString property (returned retained: released here).
fn get_string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let raw: *const CFString = get(object, selector)?;
    let s = unsafe { CFRetained::from_raw(NonNull::new(raw as *mut CFString)?) };
    Some(s.to_string())
}

struct Process {
    id: AudioObjectID,
    bundle: String,
    pid: i32,
    playing: bool,
}

fn processes() -> Vec<Process> {
    get_ids(SYSTEM, kAudioHardwarePropertyProcessObjectList)
        .into_iter()
        .map(|id| Process {
            id,
            bundle: get_string(id, kAudioProcessPropertyBundleID).unwrap_or_default(),
            pid: get::<i32>(id, kAudioProcessPropertyPID).unwrap_or(-1),
            playing: get::<u32>(id, kAudioProcessPropertyIsRunningOutput).is_some_and(|v| v != 0),
        })
        .collect()
}

fn process_name(pid: i32) -> String {
    let mut buf = [0u8; 256];
    let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 { String::new() } else { String::from_utf8_lossy(&buf[..n as usize]).into_owned() }
}

/// An app the user opened (inside a `.app`), not a system service or an
/// audio driver's helper (Loopback's `arkaudiod` lives in a `.app` inside
/// /Library/Audio/Plug-Ins).
fn is_app(pid: i32) -> bool {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let path = if n > 0 { String::from_utf8_lossy(&buf[..n as usize]).into_owned() } else { String::new() };
    path.contains(".app/") && !path.contains("/Library/Audio/") && !path.starts_with("/System/Library/")
}

fn name_of(bundle: &str) -> String {
    KNOWN.iter().find(|k| k.0 == bundle).map(|k| k.1.to_string()).unwrap_or_else(|| bundle.to_string())
}

/// Apps whose sound can be captured: the known ones, and any other app playing
/// sound now. `(bundle id, name)`.
pub fn apps() -> Vec<(String, String)> {
    if tap_api().is_none() {
        return Vec::new();
    }
    let me = std::process::id() as i32;
    let mut out: Vec<(String, String)> = KNOWN.iter().map(|k| (k.0.to_string(), k.1.to_string())).collect();
    for p in processes() {
        if p.playing && p.pid != me && !p.bundle.is_empty() && is_app(p.pid) && !out.iter().any(|o| o.0 == p.bundle) {
            let name = process_name(p.pid);
            out.push((p.bundle.clone(), if name.is_empty() { p.bundle } else { name }));
        }
    }
    out
}

type CreateTap = unsafe extern "C-unwind" fn(*mut AnyObject, *mut AudioObjectID) -> i32;
type DestroyTap = unsafe extern "C-unwind" fn(AudioObjectID) -> i32;

/// The tap API, if this Mac has it (macOS 14.2 and later).
fn tap_api() -> Option<(CreateTap, DestroyTap, &'static AnyClass)> {
    let create = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareCreateProcessTap".as_ptr()) };
    let destroy = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareDestroyProcessTap".as_ptr()) };
    let class = AnyClass::get(c"CATapDescription")?;
    if create.is_null() || destroy.is_null() {
        return None;
    }
    Some(unsafe { (std::mem::transmute::<*mut c_void, CreateTap>(create), std::mem::transmute::<*mut c_void, DestroyTap>(destroy), class) })
}

struct Callback {
    /// Which input buffer is the tap's: the main output device's own inputs come first.
    buffer: usize,
    on_pcm: Mutex<OnPcm>,
}

/// A running tap; dropping it stops and removes everything.
pub struct Tap {
    tap: AudioObjectID,
    device: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    destroy: DestroyTap,
    callback: *mut Callback,
    /// The process objects tapped, to notice the app quitting.
    processes: Vec<AudioObjectID>,
}

// The raw pointers are only used to tear down, from the thread that owns the Tap.
unsafe impl Send for Tap {}

impl Tap {
    /// The tapped app is still running.
    pub fn alive(&self) -> bool {
        let now = get_ids(SYSTEM, kAudioHardwarePropertyProcessObjectList);
        self.processes.iter().any(|p| now.contains(p))
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        unsafe {
            AudioDeviceStop(self.device, self.proc_id);
            AudioDeviceDestroyIOProcID(self.device, self.proc_id);
            AudioHardwareDestroyAggregateDevice(self.device);
            (self.destroy)(self.tap);
            drop(Box::from_raw(self.callback));
        }
    }
}

unsafe extern "C-unwind" fn io_proc(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    data: *mut c_void,
) -> i32 {
    let cb = unsafe { &*(data as *const Callback) };
    let list = unsafe { input.as_ref() };
    if list.mNumberBuffers == 0 {
        return 0;
    }
    let i = cb.buffer.min(list.mNumberBuffers as usize - 1);
    // mBuffers is declared with one element; the rest follow it in memory.
    let buf = unsafe { *list.mBuffers.as_ptr().add(i) };
    if buf.mData.is_null() || buf.mDataByteSize == 0 {
        return 0;
    }
    let samples = unsafe { std::slice::from_raw_parts(buf.mData as *const f32, buf.mDataByteSize as usize / 4) };
    let ch = buf.mNumberChannels.max(1) as usize;
    let mono: Vec<f32> =
        if ch == 1 { samples.to_vec() } else { samples.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect() };
    // Never block the audio thread.
    if let Ok(mut f) = cb.on_pcm.try_lock() {
        f(&mono);
    }
    0
}

fn ns(s: &CStr) -> Retained<NSString> {
    NSString::from_str(s.to_str().unwrap_or_default())
}

fn any<T: Message>(r: Retained<T>) -> Retained<AnyObject> {
    unsafe { Retained::cast_unchecked(r) }
}

fn dict(pairs: Vec<(&CStr, Retained<AnyObject>)>) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<Retained<NSString>> = pairs.iter().map(|p| ns(p.0)).collect();
    let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<Retained<AnyObject>> = pairs.into_iter().map(|p| p.1).collect();
    NSDictionary::from_retained_objects(&keys, &values)
}

/// Start capturing the app with this bundle id. `on_pcm` gets mono samples at
/// the returned sample rate, on Core Audio's thread.
pub fn start(bundle: &str, on_pcm: OnPcm) -> Result<(Tap, u32), String> {
    let (create, destroy, class) = tap_api().ok_or("Capturing an app's sound needs macOS 14.2 or later")?;
    let mine: Vec<Process> = processes().into_iter().filter(|p| p.bundle == bundle).collect();
    let name = match (KNOWN.iter().any(|k| k.0 == bundle), mine.first()) {
        (false, Some(p)) if !process_name(p.pid).is_empty() => process_name(p.pid),
        _ => name_of(bundle),
    };
    let objects: Vec<AudioObjectID> = mine.iter().map(|p| p.id).collect();
    if objects.is_empty() {
        return Err(format!("{name} isn't open, or hasn't played anything since it opened"));
    }

    // The tap: a mono mix of the app's sound, still playing to its speakers.
    let numbers: Vec<Retained<NSNumber>> = objects.iter().map(|&id| NSNumber::new_u32(id)).collect();
    let list = NSArray::from_retained_slice(&numbers);
    let desc: Retained<AnyObject> = unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![alloc, initMonoMixdownOfProcesses: &*list]
    };
    unsafe {
        let _: () = msg_send![&*desc, setPrivate: true];
        let _: () = msg_send![&*desc, setName: &*NSString::from_str("Theater Show View")];
    }
    let mut tap: AudioObjectID = 0;
    let status = unsafe { create(Retained::as_ptr(&desc) as *mut AnyObject, &mut tap) };
    if status != 0 {
        return Err(format!("the Mac couldn't capture {name}'s sound (error {status})"));
    }
    let cleanup_tap = |e: String| {
        unsafe { destroy(tap) };
        e
    };
    let uuid: Retained<NSUUID> = unsafe { msg_send![&*desc, UUID] };
    let tap_uid = uuid.UUIDString();
    let format: AudioStreamBasicDescription =
        get(tap, kAudioTapPropertyFormat).ok_or_else(|| cleanup_tap("couldn't read the captured sound's format".into()))?;

    // A private aggregate device to read the tap through, clocked by the main output.
    let output: AudioObjectID = get(SYSTEM, kAudioHardwarePropertyDefaultSystemOutputDevice).unwrap_or(0);
    let output_uid = get_string(output, kAudioDevicePropertyDeviceUID).unwrap_or_default();
    let mut desc_pairs = vec![
        (kAudioAggregateDeviceNameKey, any(NSString::from_str(&format!("{}{name}", super::capture::TAP_DEVICE)))),
        (kAudioAggregateDeviceUIDKey, any(NSUUID::new().UUIDString())),
        (kAudioAggregateDeviceIsPrivateKey, any(NSNumber::new_bool(true))),
        (kAudioAggregateDeviceTapAutoStartKey, any(NSNumber::new_bool(true))),
        (
            kAudioAggregateDeviceTapListKey,
            any(NSArray::from_retained_slice(&[dict(vec![
                (kAudioSubTapUIDKey, any(tap_uid)),
                (kAudioSubTapDriftCompensationKey, any(NSNumber::new_bool(true))),
            ])])),
        ),
    ];
    if !output_uid.is_empty() {
        desc_pairs.push((kAudioAggregateDeviceMainSubDeviceKey, any(NSString::from_str(&output_uid))));
        desc_pairs.push((
            kAudioAggregateDeviceSubDeviceListKey,
            any(NSArray::from_retained_slice(&[dict(vec![(kAudioSubDeviceUIDKey, any(NSString::from_str(&output_uid)))])])),
        ));
    }
    let description = dict(desc_pairs);
    let cf: &CFDictionary = unsafe { &*(Retained::as_ptr(&description) as *const CFDictionary) };
    let mut device: AudioObjectID = 0;
    let status = unsafe { AudioHardwareCreateAggregateDevice(cf, NonNull::from(&mut device)) };
    if status != 0 {
        return Err(cleanup_tap(format!("the Mac couldn't capture {name}'s sound (aggregate device error {status})")));
    }

    let buffer = if output_uid.is_empty() { 0 } else { input_streams(output) };
    let callback: *mut Callback = Box::into_raw(Box::new(Callback { buffer, on_pcm: Mutex::new(on_pcm) }));
    let mut proc_id: AudioDeviceIOProcID = None;
    let status = unsafe { AudioDeviceCreateIOProcID(device, Some(io_proc), callback.cast(), NonNull::from(&mut proc_id)) };
    let tap_obj = Tap { tap, device, proc_id, destroy, callback, processes: objects };
    if status != 0 {
        return Err(format!("the Mac couldn't capture {name}'s sound (error {status})"));
    }
    let status = unsafe { AudioDeviceStart(device, proc_id) };
    if status != 0 {
        return Err(format!("the Mac couldn't start capturing {name}'s sound (error {status})"));
    }
    Ok((tap_obj, format.mSampleRate as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_known_apps() {
        let apps = apps();
        assert!(apps.iter().any(|a| a.0 == "com.apple.Music" && a.1 == "Music"));
        assert!(apps.iter().any(|a| a.0 == "com.figure53.QLab.5"));
    }

    #[test]
    fn tap_api_is_found_on_this_mac() {
        // This Mac runs macOS 14.2 or later (CI and the developer's Mac do).
        assert!(tap_api().is_some());
    }
}
