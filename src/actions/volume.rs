use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole,
    eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ,
};
use windows::core::GUID;

use crate::events::BackendError;

/// `PKEY_Device_FriendlyName` = `{a45c254e-df1c-4efd-8020-67d146a850e0}, 14`.
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// Abstract Core Audio master-volume contract (mockable for unit/rate-limit tests).
pub trait VolumeControl: Send + Sync {
    fn get_scalar(&self) -> Result<f32, BackendError>;
    fn set_scalar(&self, value: f32) -> Result<(), BackendError>;
    fn is_muted(&self) -> Result<bool, BackendError>;
    fn set_muted(&self, muted: bool) -> Result<(), BackendError>;
    fn toggle_mute(&self) -> Result<bool, BackendError> {
        let next = !self.is_muted()?;
        self.set_muted(next)?;
        Ok(next)
    }
    fn toggle_mic_mute(&self) -> Result<bool, BackendError> {
        Err(BackendError::Unavailable(
            "microphone mute unsupported by mock backend".into(),
        ))
    }
    fn endpoint_name(&self) -> Result<String, BackendError>;
    fn refresh_endpoint(&self) -> Result<(), BackendError> {
        Ok(())
    }
}

enum VolumeReq {
    GetScalar(Sender<Result<f32, BackendError>>),
    SetScalar(f32, Sender<Result<(), BackendError>>),
    IsMuted(Sender<Result<bool, BackendError>>),
    SetMuted(bool, Sender<Result<(), BackendError>>),
    ToggleMute(Sender<Result<bool, BackendError>>),
    ToggleMicMute(Sender<Result<bool, BackendError>>),
    GetName(Sender<Result<String, BackendError>>),
    Refresh(Sender<Result<(), BackendError>>),
    Shutdown,
}

/// Core Audio `IAudioEndpointVolume` adapter running strictly on a dedicated MTA COM worker thread.
/// Automatically re-resolves the default playback endpoint if audio devices switch or invalidate.
pub struct CoreAudioVolume {
    tx: Sender<VolumeReq>,
    thread: Option<JoinHandle<()>>,
}

impl CoreAudioVolume {
    pub fn new() -> Result<Self, BackendError> {
        let (tx, rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), BackendError>>(1);
        let handle = thread::Builder::new()
            .name("edgetap-audio-com".to_string())
            .stack_size(128 * 1024)
            .spawn(move || volume_worker_loop(rx, init_tx))
            .map_err(|e| BackendError::Unavailable(format!("failed to spawn audio worker: {e}")))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                thread: Some(handle),
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err(BackendError::WorkerClosed)
            }
        }
    }
}

impl VolumeControl for CoreAudioVolume {
    fn get_scalar(&self) -> Result<f32, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::GetScalar(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn set_scalar(&self, value: f32) -> Result<(), BackendError> {
        if !value.is_finite() {
            return Err(BackendError::InvalidInput(
                "volume scalar must be finite".into(),
            ));
        }
        let clamped = value.clamp(0.0, 1.0);
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::SetScalar(clamped, rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn is_muted(&self) -> Result<bool, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::IsMuted(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn set_muted(&self, muted: bool) -> Result<(), BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::SetMuted(muted, rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn toggle_mute(&self) -> Result<bool, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::ToggleMute(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn toggle_mic_mute(&self) -> Result<bool, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::ToggleMicMute(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn endpoint_name(&self) -> Result<String, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::GetName(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn refresh_endpoint(&self) -> Result<(), BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(VolumeReq::Refresh(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }
}

impl Drop for CoreAudioVolume {
    fn drop(&mut self) {
        let _ = self.tx.send(VolumeReq::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct ComAudioState {
    enumerator: IMMDeviceEnumerator,
    cached_endpoint_id: Option<String>,
    cached_endpoint_name: Option<String>,
    cached_volume: Option<IAudioEndpointVolume>,
}

impl ComAudioState {
    fn new() -> Result<Self, BackendError> {
        // SAFETY: called on the dedicated COM-initialized worker thread.
        let enumerator: IMMDeviceEnumerator = unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }
        .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("CoCreateInstance(MMDeviceEnumerator): {e}"),
        })?;
        Ok(Self {
            enumerator,
            cached_endpoint_id: None,
            cached_endpoint_name: None,
            cached_volume: None,
        })
    }

    fn invalidate(&mut self) {
        self.cached_endpoint_id = None;
        self.cached_endpoint_name = None;
        self.cached_volume = None;
    }

    fn default_device(&self) -> Result<IMMDevice, BackendError> {
        unsafe {
            self.enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
        }
        .map_err(|e| {
            BackendError::Unavailable(format!("no default playback endpoint available: {e}"))
        })
    }

    fn ensure_volume(&mut self) -> Result<IAudioEndpointVolume, BackendError> {
        // Check whether the default playback endpoint changed (e.g. headphones plugged/unplugged).
        let dev = self.default_device()?;
        let dev_id = unsafe { dev.GetId() }.ok().and_then(|pw| {
            let s = unsafe { pw.to_string() }.ok();
            unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pw.0.cast())) };
            s
        });

        if dev_id.is_some() && self.cached_endpoint_id == dev_id {
            if let Some(vol) = self.cached_volume.clone() {
                return Ok(vol);
            }
        }

        let name =
            read_device_friendly_name(&dev).unwrap_or_else(|| "Default Playback".to_string());
        let vol: IAudioEndpointVolume =
            unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(|e| BackendError::Platform {
                code: e.code().0,
                context: format!("IMMDevice::Activate(IAudioEndpointVolume): {e}"),
            })?;

        self.cached_endpoint_id = dev_id;
        self.cached_endpoint_name = Some(name);
        self.cached_volume = Some(vol.clone());
        Ok(vol)
    }

    fn with_retry<T, F>(&mut self, mut op: F) -> Result<T, BackendError>
    where
        F: FnMut(&IAudioEndpointVolume) -> Result<T, BackendError>,
    {
        let vol = self.ensure_volume()?;
        match op(&vol) {
            Ok(v) => Ok(v),
            Err(_) => {
                // Endpoint may have been invalidated mid-call; drop cache and retry once.
                self.invalidate();
                let fresh = self.ensure_volume()?;
                op(&fresh)
            }
        }
    }
}

fn read_device_friendly_name(dev: &IMMDevice) -> Option<String> {
    let store = unsafe { dev.OpenPropertyStore(STGM_READ) }.ok()?;
    let mut prop = unsafe { store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) }.ok()?;
    let name = unsafe {
        // PROPVARIANT union holds LPWSTR when vt == VT_LPWSTR (31).
        if prop.Anonymous.Anonymous.vt.0 == 31 {
            let p = prop.Anonymous.Anonymous.Anonymous.pwszVal;
            if !p.is_null() {
                p.to_string().ok()
            } else {
                None
            }
        } else {
            None
        }
    };
    let _ = unsafe { PropVariantClear(&mut prop) };
    name
}

fn volume_worker_loop(
    rx: Receiver<VolumeReq>,
    init_tx: mpsc::SyncSender<Result<(), BackendError>>,
) {
    // SAFETY: initialize MTA COM apartment exclusively for this worker thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let need_uninit = hr.is_ok();
    if hr.is_err() && hr.0 != -2147417850 {
        // RPC_E_CHANGED_MODE (-2147417850) is harmless if already initialized differently.
        let _ = init_tx.send(Err(BackendError::Platform {
            code: hr.0,
            context: "CoInitializeEx failed on audio worker".to_string(),
        }));
        return;
    }

    let mut state = match ComAudioState::new() {
        Ok(s) => s,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            if need_uninit {
                unsafe { CoUninitialize() };
            }
            return;
        }
    };

    let _ = init_tx.send(Ok(()));

    while let Ok(req) = rx.recv() {
        match req {
            VolumeReq::GetScalar(reply) => {
                let res = state.with_retry(|vol| {
                    unsafe { vol.GetMasterVolumeLevelScalar() }
                        .map(|v| v.clamp(0.0, 1.0))
                        .map_err(|e| BackendError::Platform {
                            code: e.code().0,
                            context: format!("GetMasterVolumeLevelScalar: {e}"),
                        })
                });
                let _ = reply.send(res);
            }
            VolumeReq::SetScalar(val, reply) => {
                let res = state.with_retry(|vol| {
                    unsafe { vol.SetMasterVolumeLevelScalar(val.clamp(0.0, 1.0), std::ptr::null()) }
                        .map_err(|e| BackendError::Platform {
                            code: e.code().0,
                            context: format!("SetMasterVolumeLevelScalar: {e}"),
                        })
                });
                let _ = reply.send(res);
            }
            VolumeReq::IsMuted(reply) => {
                let res = state.with_retry(|vol| {
                    unsafe { vol.GetMute() }.map(|b| b.as_bool()).map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("GetMute: {e}"),
                        }
                    })
                });
                let _ = reply.send(res);
            }
            VolumeReq::SetMuted(muted, reply) => {
                let res = state.with_retry(|vol| {
                    unsafe { vol.SetMute(muted, std::ptr::null()) }.map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("SetMute: {e}"),
                        }
                    })
                });
                let _ = reply.send(res);
            }
            VolumeReq::ToggleMute(reply) => {
                let res = state.with_retry(|vol| {
                    let current = unsafe { vol.GetMute() }.map(|b| b.as_bool()).map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("GetMute: {e}"),
                        }
                    })?;
                    let next = !current;
                    unsafe { vol.SetMute(next, std::ptr::null()) }.map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("SetMute: {e}"),
                        }
                    })?;
                    Ok(next)
                });
                let _ = reply.send(res);
            }
            VolumeReq::ToggleMicMute(reply) => {
                // Toggle default capture (microphone) endpoint without disturbing render cache.
                let res = (|| -> Result<bool, BackendError> {
                    let dev = unsafe {
                        state
                            .enumerator
                            .GetDefaultAudioEndpoint(eCapture, eCommunications)
                    }
                    .or_else(|_| unsafe {
                        state.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)
                    })
                    .map_err(|e| {
                        BackendError::Unavailable(format!("no default microphone endpoint: {e}"))
                    })?;
                    let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
                        .map_err(|e| BackendError::Platform {
                            code: e.code().0,
                            context: format!("Activate(Mic IAudioEndpointVolume): {e}"),
                        })?;
                    let current = unsafe { vol.GetMute() }.map(|b| b.as_bool()).map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("Mic GetMute: {e}"),
                        }
                    })?;
                    let next = !current;
                    unsafe { vol.SetMute(next, std::ptr::null()) }.map_err(|e| {
                        BackendError::Platform {
                            code: e.code().0,
                            context: format!("Mic SetMute: {e}"),
                        }
                    })?;
                    Ok(next)
                })();
                let _ = reply.send(res);
            }
            VolumeReq::GetName(reply) => {
                let res = state.ensure_volume().map(|_| {
                    state
                        .cached_endpoint_name
                        .clone()
                        .unwrap_or_else(|| "Default Playback".to_string())
                });
                let _ = reply.send(res);
            }
            VolumeReq::Refresh(reply) => {
                state.invalidate();
                let res = state.ensure_volume().map(|_| ());
                let _ = reply.send(res);
            }
            VolumeReq::Shutdown => break,
        }
    }

    // Release all COM interfaces strictly before CoUninitialize on this worker thread.
    drop(state);
    if need_uninit {
        unsafe { CoUninitialize() };
    }
}
