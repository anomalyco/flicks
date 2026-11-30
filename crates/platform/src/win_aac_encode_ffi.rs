//! Bounded, one-shot AAC-LC stereo encoding with Windows Media Foundation's AAC Encoder MFT.
use crate::{
    Error, Result,
    win_mf::{MfSession, check_hr},
};
use std::mem::ManuallyDrop;
use windows::Win32::{
    Media::MediaFoundation::{
        IMFTransform, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
        MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
        MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE,
        MF_MT_SUBTYPE, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
        MFMediaType_Audio, MFT_CATEGORY_AUDIO_ENCODER, MFT_ENUM_FLAG_LOCALMFT, MFT_ENUM_FLAG_SORTANDFILTER,
        MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFTEnumEx,
    },
    System::Com::CoTaskMemFree,
};

// Microsoft's AAC Encoder MFT aligns output frames with input sample 0 (0-sample priming delay,
// verified by impulse alignment tests against ffmpeg at 44.1 kHz and 48 kHz).
const MF_AAC_PRIMING_FRAMES: u32 = 0;
const CHUNK_FRAMES: usize = 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// One independent AAC-LC stereo encoding run using Windows Media Foundation.
pub struct AacEncoder {
    mft: IMFTransform,
    rate: u32,
    priming: u32,
    provides_samples: bool,
    output_buf_size: u32,
    // Must be dropped last so MFShutdown/CoUninitialize runs after all COM interfaces are released.
    _mf: MfSession,
}

impl AacEncoder {
    /// Sample rates accepted by Windows Media Foundation's AAC Encoder MFT.
    pub fn supports_rate(rate: u32) -> bool {
        matches!(rate, 44100 | 48000)
    }

    pub fn new(rate: u32) -> Result<Self> {
        if !Self::supports_rate(rate) {
            return Err(Error::Unsupported("AAC sample rate"));
        }
        let mf = MfSession::start()?;
        let mft = create_aac_mft()?;

        // SAFETY: MFT and created IMFMediaType COM objects are live for the configuration sequence.
        let (provides_samples, output_buf_size) = unsafe {
            let out_type = MFCreateMediaType().map_err(|e| check_hr("MFCreateMediaType(aac out)", e))?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|e| check_hr("AAC out major", e))?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(|e| check_hr("AAC out subtype", e))?;
            out_type.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(|e| check_hr("AAC out bits", e))?;
            out_type.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).map_err(|e| check_hr("AAC out rate", e))?;
            out_type.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(|e| check_hr("AAC out channels", e))?;
            // 192 kbps = 24000 bytes/sec (one of the four official stereo MF AAC bitrates).
            out_type
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)
                .map_err(|e| check_hr("AAC out bitrate", e))?;
            // Payload type 0 = raw AAC frames (no ADTS headers), matching CMAF/MP4.
            out_type.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(|e| check_hr("AAC payload type", e))?;
            out_type
                .SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)
                .map_err(|e| check_hr("AAC profile level", e))?;

            let in_type = MFCreateMediaType().map_err(|e| check_hr("MFCreateMediaType(aac in)", e))?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|e| check_hr("AAC in major", e))?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(|e| check_hr("AAC in subtype", e))?;
            in_type.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(|e| check_hr("AAC in bits", e))?;
            in_type.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).map_err(|e| check_hr("AAC in rate", e))?;
            in_type.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(|e| check_hr("AAC in channels", e))?;
            in_type.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(|e| check_hr("AAC in align", e))?;
            in_type
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4)
                .map_err(|e| check_hr("AAC in bytes/s", e))?;

            // AAC Encoder MFT requires setting input type before output type, or output before input
            // depending on Windows version; try input-then-output first (MSDN recommendation for AAC MFT).
            if mft.SetInputType(0, &in_type, 0).is_ok() {
                mft.SetOutputType(0, &out_type, 0).map_err(|e| check_hr("AAC SetOutputType", e))?;
            } else {
                mft.SetOutputType(0, &out_type, 0).map_err(|e| check_hr("AAC SetOutputType", e))?;
                mft.SetInputType(0, &in_type, 0).map_err(|e| check_hr("AAC SetInputType", e))?;
            }

            let info = mft.GetOutputStreamInfo(0).map_err(|e| check_hr("AAC GetOutputStreamInfo", e))?;
            let provides = (info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32))
                != 0;
            let buf_size = info.cbSize.max(8192);

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| check_hr("AAC BEGIN_STREAMING", e))?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| check_hr("AAC START_OF_STREAM", e))?;
            (provides, buf_size)
        };

        Ok(Self { _mf: mf, mft, rate, priming: MF_AAC_PRIMING_FRAMES, provides_samples, output_buf_size })
    }

    pub fn priming_frames(&self) -> u32 {
        self.priming
    }

    /// Interleaved stereo f32, at most 33 seconds including preroll.
    pub fn encode(self, pcm: &[f32]) -> Result<Vec<Vec<u8>>> {
        if pcm.is_empty()
            || !pcm.len().is_multiple_of(2)
            || pcm.len() > self.rate as usize * 33 * 2
            || pcm.iter().any(|x| !x.is_finite())
        {
            return Err(Error::InvalidData("AAC PCM size or samples"));
        }

        let total_frames = pcm.len() / 2;
        let mut packets = Vec::new();
        let mut total_bytes = 0usize;
        let mut frame_pos = 0usize;
        let mut i16_buf = Vec::with_capacity(CHUNK_FRAMES * 4);

        while frame_pos < total_frames {
            let count = (total_frames - frame_pos).min(CHUNK_FRAMES);
            i16_buf.clear();
            let slice = &pcm[frame_pos * 2..(frame_pos + count) * 2];
            for &sample in slice {
                let scaled = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                i16_buf.extend_from_slice(&scaled.to_le_bytes());
            }

            let time_hns = (frame_pos as i64) * 10_000_000 / i64::from(self.rate);
            let dur_hns = (count as i64) * 10_000_000 / i64::from(self.rate);

            // SAFETY: IMFSample and IMFMediaBuffer are created and owned locally; Lock/Unlock
            // brackets the bounded copy into the MF memory buffer.
            let sample = unsafe {
                let buffer =
                    MFCreateMemoryBuffer(i16_buf.len() as u32).map_err(|e| check_hr("MFCreateMemoryBuffer", e))?;
                let mut dst = std::ptr::null_mut();
                let mut max_len = 0u32;
                buffer.Lock(&mut dst, Some(&mut max_len), None).map_err(|e| check_hr("IMFMediaBuffer::Lock", e))?;
                if dst.is_null() || (max_len as usize) < i16_buf.len() {
                    let _ = buffer.Unlock();
                    return Err(Error::InvalidData("short MF PCM buffer"));
                }
                std::ptr::copy_nonoverlapping(i16_buf.as_ptr(), dst, i16_buf.len());
                buffer.Unlock().map_err(|e| check_hr("IMFMediaBuffer::Unlock", e))?;
                buffer.SetCurrentLength(i16_buf.len() as u32).map_err(|e| check_hr("SetCurrentLength", e))?;
                let sample = MFCreateSample().map_err(|e| check_hr("MFCreateSample", e))?;
                sample.AddBuffer(&buffer).map_err(|e| check_hr("AddBuffer", e))?;
                sample.SetSampleTime(time_hns).map_err(|e| check_hr("SetSampleTime", e))?;
                sample.SetSampleDuration(dur_hns).map_err(|e| check_hr("SetSampleDuration", e))?;
                sample
            };

            loop {
                // SAFETY: sample is a valid initialized IMFSample for stream 0.
                match unsafe { self.mft.ProcessInput(0, &sample, 0) } {
                    Ok(()) => break,
                    Err(e) if e.code() == MF_E_NOTACCEPTING => {
                        self.drain_available(&mut packets, &mut total_bytes)?;
                    }
                    Err(e) => return Err(check_hr("AAC ProcessInput", e)),
                }
            }
            self.drain_available(&mut packets, &mut total_bytes)?;
            frame_pos += count;
        }

        // SAFETY: signal EOS and drain all delayed AAC packets from the synchronous MFT.
        unsafe {
            self.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)
                .map_err(|e| check_hr("AAC END_OF_STREAM", e))?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).map_err(|e| check_hr("AAC COMMAND_DRAIN", e))?;
        }
        self.drain_available(&mut packets, &mut total_bytes)?;
        Ok(packets)
    }

    fn drain_available(&self, packets: &mut Vec<Vec<u8>>, total_bytes: &mut usize) -> Result<()> {
        for _ in 0..8192 {
            // SAFETY: output buffer and optional caller-allocated sample live across ProcessOutput;
            // ManuallyDrop fields are explicitly taken and dropped on every exit path.
            let got = unsafe {
                let sample = if self.provides_samples {
                    None
                } else {
                    let s = MFCreateSample().map_err(|e| check_hr("MFCreateSample(out)", e))?;
                    let b = MFCreateMemoryBuffer(self.output_buf_size)
                        .map_err(|e| check_hr("MFCreateMemoryBuffer(out)", e))?;
                    s.AddBuffer(&b).map_err(|e| check_hr("AddBuffer(out)", e))?;
                    Some(s)
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(sample),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let res = self.mft.ProcessOutput(0, &mut out, &mut status);
                let out_sample = ManuallyDrop::take(&mut out[0].pSample);
                let _events = ManuallyDrop::take(&mut out[0].pEvents);
                match res {
                    Ok(()) => out_sample,
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) => return Err(check_hr("AAC ProcessOutput", e)),
                }
            };
            let Some(sample) = got else { continue };
            // SAFETY: ConvertToContiguousBuffer + Lock/Unlock safely copies the encoded AAC bytes.
            let bytes = unsafe {
                let buf = sample.ConvertToContiguousBuffer().map_err(|e| check_hr("ConvertToContiguousBuffer", e))?;
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                buf.Lock(&mut ptr, None, Some(&mut len)).map_err(|e| check_hr("AAC out Lock", e))?;
                let data = if ptr.is_null() || len == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(ptr, len as usize).to_vec()
                };
                let _ = buf.Unlock();
                data
            };
            if bytes.is_empty() {
                continue;
            }
            *total_bytes = total_bytes
                .checked_add(bytes.len())
                .filter(|n| *n <= MAX_OUTPUT_BYTES)
                .ok_or(Error::InvalidData("AAC output limit"))?;
            packets.push(bytes);
        }
        Err(Error::InvalidData("AAC encoder did not finish"))
    }
}

fn create_aac_mft() -> Result<IMFTransform> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Audio, guidSubtype: MFAudioFormat_PCM };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Audio, guidSubtype: MFAudioFormat_AAC };
    let mut activates = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: input/output descriptors are valid; MFTEnumEx allocates an array of IMFActivate pointers
    // with CoTaskMemAlloc which we release and free via CoTaskMemFree below.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_AUDIO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut activates,
            &mut count,
        )
        .map_err(|e| check_hr("MFTEnumEx(AAC)", e))?;
        if activates.is_null() || count == 0 {
            if !activates.is_null() {
                CoTaskMemFree(Some(activates.cast()));
            }
            return Err(Error::Unsupported("Windows Media Foundation AAC encoder unavailable"));
        }
        let slice = std::slice::from_raw_parts_mut(activates, count as usize);
        let mut found = None;
        for slot in slice.iter_mut() {
            if let Some(act) = slot.take()
                && found.is_none()
                && let Ok(mft) = act.ActivateObject::<IMFTransform>()
            {
                found = Some(mft);
            }
        }
        CoTaskMemFree(Some(activates.cast()));
        found.ok_or(Error::Unsupported("Windows Media Foundation AAC encoder activation failed"))
    }
}
