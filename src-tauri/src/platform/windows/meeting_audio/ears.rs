//! One stream that Windows gives: an input, or what a program plays (process loopback, from Windows 10 2004 on).
//! Windows converts each one to 16 kHz with one channel. The caller reads what came at its own pace.

use crate::platform::SAMPLE_RATE;
use std::{mem::ManuallyDrop, ptr::null_mut, sync::mpsc, time::Duration};
use windows::{
    core::{implement, Interface, Ref, Result, HRESULT},
    Win32::{
        Foundation::{E_FAIL, E_POINTER},
        Media::Audio::{
            ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
            IMMDevice, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
            AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
        },
        System::{
            Com::{
                StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0},
                BLOB, CLSCTX_ALL,
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Variant::VT_BLOB,
        },
    },
};

/// What Windows keeps for a reader that is late, in hundreds of nanoseconds (one second).
const BUFFER: i64 = 10_000_000;
const WAIT: Duration = Duration::from_secs(3);
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT: u16 = 3;

/// Now, on the clock that Windows gives the time of the samples in.
pub fn now_ns() -> u64 {
    let (mut count, mut second) = (0, 0);
    // SAFETY: both values outlive the calls, which do not fail since Windows XP.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut second);
    }
    (count as u128 * 1_000_000_000 / second.max(1) as u128) as u64
}

pub struct Ear {
    client: IAudioClient,
    samples: IAudioCaptureClient,
}

impl Ear {
    pub fn input(device: &IMMDevice) -> Result<Self> {
        // SAFETY: the interface is the one that the type says.
        Self::start(unsafe { device.Activate(CLSCTX_ALL, None) }?, 0)
    }

    /// What this process and the ones that come from it play, also the ones that start later.
    pub fn program(first: u32) -> Result<Self> {
        Self::start(loopback(first, true)?, AUDCLNT_STREAMFLAGS_LOOPBACK)
    }

    /// What everything else plays.
    pub fn all_but(first: u32) -> Result<Self> {
        Self::start(loopback(first, false)?, AUDCLNT_STREAMFLAGS_LOOPBACK)
    }

    fn start(client: IAudioClient, flags: u32) -> Result<Self> {
        let format = WAVEFORMATEX { wFormatTag: FLOAT, nChannels: 1, nSamplesPerSec: SAMPLE_RATE, nAvgBytesPerSec: SAMPLE_RATE * 4, nBlockAlign: 4, wBitsPerSample: 32, cbSize: 0 };
        // SAFETY: the format outlives the call, and the client is new.
        unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, BUFFER, 0, &format, None)?;
            let samples = client.GetService()?;
            client.Start()?;
            Ok(Self { client, samples })
        }
    }

    /// Gives everything that came since the last time, each piece with the time of its first sample. It fails when the
    /// device is gone.
    pub fn read(&self, mut heard: impl FnMut(u64, Vec<f32>)) -> Result<()> {
        // SAFETY: the pointer is valid for the count of samples that comes with it, until the buffer is released.
        unsafe {
            while self.samples.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags, mut at) = (null_mut(), 0, 0, 0);
                self.samples.GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut at))?;
                let is = |flag: i32| flags & flag as u32 != 0;
                let samples = if is(AUDCLNT_BUFFERFLAGS_SILENT.0) || data.is_null() {
                    vec![0.0; count as usize]
                } else {
                    std::slice::from_raw_parts(data.cast::<f32>(), count as usize).to_vec()
                };
                self.samples.ReleaseBuffer(count)?;
                let at = if is(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0) || at == 0 {
                    now_ns().saturating_sub(u64::from(count) * 1_000_000_000 / u64::from(SAMPLE_RATE))
                } else {
                    at * 100
                };
                if count > 0 {
                    heard(at, samples);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        // SAFETY: the client is ours. One whose device is gone answers an error, and there is nothing left to stop.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Windows answers from a thread of its own.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Answer(mpsc::SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Answer_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

fn loopback(process: u32, only: bool) -> Result<IAudioClient> {
    let mode = if only { PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } else { PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE };
    let mut which = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: process, ProcessLoopbackMode: mode } },
    };
    let blob = BLOB { cbSize: size_of_val(&which) as u32, pBlobData: (&raw mut which).cast() };
    // The value points at `which`, so it must not free what it points at.
    let value = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { blob } }),
        },
    });
    let (answer, answered) = mpsc::sync_channel(1);
    let answer: IActivateAudioInterfaceCompletionHandler = Answer(answer).into();
    let (mut result, mut client) = (HRESULT(0), None);
    // SAFETY: Windows copies the value during the first call. The others fill values that outlive them.
    unsafe {
        let asked = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*value), &answer)?;
        answered.recv_timeout(WAIT).map_err(|_| E_FAIL)?;
        asked.GetActivateResult(&mut result, &mut client)?;
    }
    result.ok()?;
    client.ok_or(E_POINTER)?.cast()
}
