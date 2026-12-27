//! Windows: capture what one app plays (Apple Music, Spotify…) with WASAPI
//! process loopback (Windows 10 version 2004 and later), without a virtual
//! audio cable. The app keeps playing to its speakers as usual.
//!
//! Apps are named by their program file (`AppleMusic.exe`); the capture
//! includes the processes it starts, which is how some players make sound.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Interface, PWSTR, Ref, implement};

/// Gets the app's sound, mixed to mono.
pub type OnPcm = Box<dyn FnMut(&[f32]) + Send>;

/// Apps offered even when they aren't open: program file, name.
const KNOWN: &[(&str, &str)] = &[("AppleMusic.exe", "Apple Music"), ("iTunes.exe", "iTunes"), ("Spotify.exe", "Spotify")];

/// The capture format asked for: Windows converts the app's sound to it.
const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

fn name_of(exe: &str) -> String {
    KNOWN
        .iter()
        .find(|k| k.0.eq_ignore_ascii_case(exe))
        .map(|k| k.1.to_string())
        .unwrap_or_else(|| exe.trim_end_matches(".exe").trim_end_matches(".EXE").to_string())
}

/// A process's program file name, e.g. `AppleMusic.exe`.
fn exe_of(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }
}

/// Apps whose sound can be captured: the known ones, and any other app with
/// sound on the main output now. `(program file, name)`.
pub fn apps() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = KNOWN.iter().map(|k| (k.0.to_string(), k.1.to_string())).collect();
    let me = std::process::id();
    for pid in session_pids().unwrap_or_default() {
        if pid == 0 || pid == me {
            continue;
        }
        if let Some(exe) = exe_of(pid)
            && !out.iter().any(|o| o.0.eq_ignore_ascii_case(&exe))
        {
            let name = name_of(&exe);
            out.push((exe, name));
        }
    }
    out
}

/// Processes with an audio session on the main output.
fn session_pids() -> windows::core::Result<Vec<u32>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        let mut pids = Vec::new();
        for i in 0..sessions.GetCount()? {
            if let Ok(s) = sessions.GetSession(i)
                && let Ok(s2) = s.cast::<IAudioSessionControl2>()
                && let Ok(pid) = s2.GetProcessId()
            {
                pids.push(pid);
            }
        }
        Ok(pids)
    }
}

/// The running process with this program file name (the first found).
fn find_pid(exe: &str) -> Option<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                if String::from_utf16_lossy(&e.szExeFile[..end]).eq_ignore_ascii_case(exe) {
                    found = Some(e.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

fn running(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let mut code = 0u32;
                let alive = windows::Win32::System::Threading::GetExitCodeProcess(h, &mut code).is_ok() && code == 259; // STILL_ACTIVE
                let _ = CloseHandle(h);
                alive
            }
            Err(_) => false,
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// An audio client capturing one process tree.
fn activate(pid: u32) -> Result<IAudioClient, String> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let prop = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                    },
                },
            }),
        },
    };
    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
    let op = unsafe {
        ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&prop), &handler)
    }
    .map_err(|e| format!("Windows couldn't capture the app's sound ({e}). It needs Windows 10 version 2004 or later."))?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "Windows didn't answer the request to capture the app's sound".to_string())?;
    let mut hr = windows::core::HRESULT(0);
    let mut client: Option<windows::core::IUnknown> = None;
    unsafe { op.GetActivateResult(&mut hr, &mut client) }.map_err(|e| e.to_string())?;
    hr.ok().map_err(|e| format!("Windows couldn't capture the app's sound ({e})"))?;
    client.ok_or("Windows couldn't capture the app's sound".to_string())?.cast::<IAudioClient>().map_err(|e| e.to_string())
}

/// A running capture; dropping it stops it.
pub struct Tap {
    pid: u32,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Tap {
    /// The app is still running.
    pub fn alive(&self) -> bool {
        running(self.pid)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start capturing the app with this program file name. `on_pcm` gets mono
/// samples at the returned sample rate.
pub fn start(exe: &str, mut on_pcm: OnPcm) -> Result<(Tap, u32), String> {
    let name = name_of(exe);
    let pid = find_pid(exe).ok_or_else(|| format!("{name} isn't open"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("app-audio".into())
            .spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let opened = (|| -> Result<(IAudioClient, IAudioCaptureClient, HANDLE), String> {
                    let client = activate(pid)?;
                    let block = CHANNELS * 4;
                    let format = WAVEFORMATEX {
                        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
                        nChannels: CHANNELS,
                        nSamplesPerSec: RATE,
                        nAvgBytesPerSec: RATE * block as u32,
                        nBlockAlign: block,
                        wBitsPerSample: 32,
                        cbSize: 0,
                    };
                    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
                    // 200 ms of buffer, in 100 ns units.
                    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None) }
                        .map_err(|e| format!("Windows couldn't capture the app's sound ({e})"))?;
                    let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| e.to_string())?;
                    unsafe { client.SetEventHandle(event) }.map_err(|e| e.to_string())?;
                    let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(|e| e.to_string())?;
                    unsafe { client.Start() }.map_err(|e| e.to_string())?;
                    Ok((client, capture, event))
                })();
                let (client, capture, event) = match opened {
                    Ok(o) => o,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                let ch = CHANNELS as usize;
                while !stop.load(Ordering::Relaxed) {
                    if unsafe { WaitForSingleObject(event, 200) } != WAIT_OBJECT_0 {
                        continue;
                    }
                    loop {
                        let Ok(n) = (unsafe { capture.GetNextPacketSize() }) else { break };
                        if n == 0 {
                            break;
                        }
                        let mut data: *mut u8 = std::ptr::null_mut();
                        let mut frames = 0u32;
                        let mut flags = 0u32;
                        if unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }.is_err() {
                            break;
                        }
                        // AUDCLNT_BUFFERFLAGS_SILENT = 2: the app is quiet.
                        let mono: Vec<f32> = if flags & 2 != 0 || data.is_null() {
                            vec![0.0; frames as usize]
                        } else {
                            let s = unsafe { std::slice::from_raw_parts(data as *const f32, frames as usize * ch) };
                            s.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect()
                        };
                        let _ = unsafe { capture.ReleaseBuffer(frames) };
                        on_pcm(&mono);
                    }
                }
                unsafe {
                    let _ = client.Stop();
                    let _ = CloseHandle(event);
                }
            })
            .map_err(|e| e.to_string())?
    };
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok((Tap { pid, stop, thread: Some(thread) }, RATE)),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(format!("Windows didn't start capturing {name}'s sound"))
        }
    }
}
