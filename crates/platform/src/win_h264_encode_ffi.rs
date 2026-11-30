//! Bounded, one-segment H.264 encoder using Windows Media Foundation (NV12 SDR BT.709 -> AVCC).
//! Prefers hardware MFTs (NVENC/QSV/AMF) when available and falls back cleanly to Microsoft's
//! built-in synchronous software H.264 encoder MFT (`CLSID_MSH264EncoderMFT`).
use crate::{
    EncodedVideo, Error, Result, VideoSample,
    avcc::{annexb_to_avcc, frame_rate_rational, sequence_header_to_avcc},
    win_mf::{MfSession, check_hr},
};
use std::{mem::ManuallyDrop, sync::OnceLock};
use windows::{
    Win32::{
        Media::MediaFoundation::{
            CLSID_MSH264EncoderMFT, CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate,
            CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
            CODECAPI_AVEncVideoForceKeyFrame, ICodecAPI, IMFActivate, IMFMediaEventGenerator, IMFTransform,
            MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, METransformDrainComplete, METransformHaveOutput,
            METransformNeedInput, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
            MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_MPEG2_LEVEL, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE,
            MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
            MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
            MFMediaType_Video, MFNominalRange_16_235, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
            MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_LOCALMFT, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
            MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM,
            MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES,
            MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264,
            MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
            MFVideoTransferMatrix_BT709, eAVEncCommonRateControlMode_PeakConstrainedVBR, eAVEncH264VLevel4_2,
            eAVEncH264VProfile_High,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            Variant::VARIANT,
        },
    },
    core::Interface,
};

const MAX_FRAMES: usize = 2048;
const MAX_BYTES: usize = 64 << 20;

fn pack_u64(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// Probe once whether a Media Foundation H.264 encoder MFT can be created on this machine.
pub fn is_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| H264Encoder::new(160, 120, 500_000, 41_667).is_ok())
}

pub struct H264Encoder {
    // Drop order matters: release codec_api, events and mft BEFORE calling activate.ShutdownObject(),
    // and release all COM objects BEFORE _mf calls MFShutdown / CoUninitialize.
    codec_api: Option<ICodecAPI>,
    events: Option<IMFMediaEventGenerator>,
    mft: Option<IMFTransform>,
    activate: Option<IMFActivate>,
    width: u16,
    height: u16,
    frame_us: u32,
    provides_samples: bool,
    output_buf_size: u32,
    submitted_pts: Vec<i64>,
    previous_pts: Option<i64>,
    video: EncodedVideo,
    bytes: usize,
    failed: bool,
    is_hardware: bool,
    _mf: MfSession,
}

impl H264Encoder {
    /// H.264 High 4.2, SDR BT.709, no B-frame reordering.
    pub fn new(width: u16, height: u16, bitrate: u32, frame_us: u32) -> Result<Self> {
        if !(2..=1920).contains(&width)
            || !(2..=1080).contains(&height)
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || !(64_000..=16_000_000).contains(&bitrate)
            || !(16_666..=1_000_000).contains(&frame_us)
        {
            return Err(Error::Unsupported("H.264 rendition size, bitrate or frame rate"));
        }
        let mf = MfSession::start()?;
        // Try hardware MFTs first; fall back to Microsoft's built-in software H.264 MFT if none
        // exist or a GPU driver rejects a small test dimension or configuration.
        let candidates = enumerate_h264_activates();
        for (activate, is_hardware) in candidates {
            // SAFETY: activate is a valid IMFActivate from MFTEnumEx while `mf` keeps MF alive.
            let Ok(mft) = (unsafe { activate.ActivateObject::<IMFTransform>() }) else {
                continue;
            };
            if let Ok(enc) = Self::configure(
                MfSession::start()?,
                Some(activate.clone()),
                mft,
                width,
                height,
                bitrate,
                frame_us,
                is_hardware,
            ) {
                return Ok(enc);
            }
            // SAFETY: configure failed and dropped `mft`; shut down this activation cleanly.
            let _ = unsafe { activate.ShutdownObject() };
        }
        // Final fallback: direct CoCreateInstance on CLSID_MSH264EncoderMFT.
        // SAFETY: COM and MF are initialized on this thread by `mf`.
        let sw: IMFTransform = unsafe {
            CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| check_hr("CoCreateInstance(MSH264EncoderMFT)", e))?
        };
        Self::configure(mf, None, sw, width, height, bitrate, frame_us, false)
    }

    pub fn is_hardware(&self) -> bool {
        self.is_hardware
    }

    fn mft(&self) -> Result<&IMFTransform> {
        self.mft.as_ref().ok_or(Error::Finished)
    }

    #[allow(clippy::too_many_arguments)]
    fn configure(
        mf: MfSession,
        activate: Option<IMFActivate>,
        mft: IMFTransform,
        width: u16,
        height: u16,
        bitrate: u32,
        frame_us: u32,
        is_hardware: bool,
    ) -> Result<Self> {
        let (fps_num, fps_den) = frame_rate_rational(frame_us);
        // SAFETY: `mft` is a live COM IMFTransform created on this thread with MF initialized.
        unsafe {
            let is_async = mft
                .GetAttributes()
                .ok()
                .and_then(|attrs| attrs.GetUINT32(&MF_TRANSFORM_ASYNC).ok())
                .is_some_and(|v| v != 0);
            let events = if is_async {
                if let Ok(attrs) = mft.GetAttributes() {
                    let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                }
                Some(mft.cast::<IMFMediaEventGenerator>().map_err(|e| check_hr("QI IMFMediaEventGenerator", e))?)
            } else {
                None
            };

            let out_type = MFCreateMediaType().map_err(|e| check_hr("MFCreateMediaType(h264 out)", e))?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| check_hr("H264 out major", e))?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| check_hr("H264 out subtype", e))?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(|e| check_hr("H264 out bitrate", e))?;
            out_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| check_hr("H264 out interlace", e))?;
            out_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(u32::from(width), u32::from(height)))
                .map_err(|e| check_hr("H264 out size", e))?;
            out_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps_num, fps_den))
                .map_err(|e| check_hr("H264 out fps", e))?;
            out_type
                .SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)
                .map_err(|e| check_hr("H264 out profile", e))?;
            out_type
                .SetUINT32(&MF_MT_MPEG2_LEVEL, eAVEncH264VLevel4_2.0 as u32)
                .map_err(|e| check_hr("H264 out level", e))?;
            let _ = out_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);

            mft.SetOutputType(0, &out_type, 0).map_err(|e| check_hr("H264 SetOutputType", e))?;

            let in_type = MFCreateMediaType().map_err(|e| check_hr("MFCreateMediaType(h264 in)", e))?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| check_hr("H264 in major", e))?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(|e| check_hr("H264 in subtype", e))?;
            in_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| check_hr("H264 in interlace", e))?;
            in_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(u32::from(width), u32::from(height)))
                .map_err(|e| check_hr("H264 in size", e))?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps_num, fps_den)).map_err(|e| check_hr("H264 in fps", e))?;
            in_type.SetUINT32(&MF_MT_DEFAULT_STRIDE, u32::from(width)).map_err(|e| check_hr("H264 in stride", e))?;
            let _ = in_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);

            mft.SetInputType(0, &in_type, 0).map_err(|e| check_hr("H264 SetInputType", e))?;

            let codec_api = mft.cast::<ICodecAPI>().ok();
            if let Some(api) = &codec_api {
                let mode = VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32);
                let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &mode);
                let mean = VARIANT::from(bitrate);
                let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &mean);
                let max = VARIANT::from(bitrate.saturating_mul(5) / 4);
                let _ = api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &max);
                // Disable B-frame reordering so output order equals presentation submission order.
                let bframes = VARIANT::from(0u32);
                let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &bframes);
            }

            let info = mft.GetOutputStreamInfo(0).map_err(|e| check_hr("H264 GetOutputStreamInfo", e))?;
            let provides_samples = (info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32))
                != 0;
            let output_buf_size = info.cbSize.max(u32::from(width) * u32::from(height) * 2).max(256 * 1024);

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| check_hr("H264 BEGIN_STREAMING", e))?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| check_hr("H264 START_OF_STREAM", e))?;

            let mut video = EncodedVideo::default();
            if let Ok(cur) = mft.GetOutputCurrentType(0)
                && let Ok(sz) = cur.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)
                && (7..=65_535).contains(&sz)
            {
                let mut hdr = vec![0u8; sz as usize];
                if cur.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut hdr, None).is_ok()
                    && let Ok(Some(avcc)) = sequence_header_to_avcc(&hdr)
                {
                    video.avcc = avcc;
                }
            }

            Ok(Self {
                codec_api,
                events,
                mft: Some(mft),
                activate,
                width,
                height,
                frame_us,
                provides_samples,
                output_buf_size,
                submitted_pts: Vec::new(),
                previous_pts: None,
                video,
                bytes: 0,
                failed: false,
                is_hardware,
                _mf: mf,
            })
        }
    }

    /// Submit one tightly packed NV12 SDR BT.709 frame (`y` = width*height, `uv` = width*height/2).
    pub fn encode_nv12(&mut self, y: &[u8], uv: &[u8], pts_us: i64, force_idr: bool) -> Result<()> {
        if self.failed {
            return Err(Error::Finished);
        }
        let result = self.submit_nv12(y, uv, pts_us, force_idr);
        self.failed = result.is_err();
        result
    }

    fn submit_nv12(&mut self, y: &[u8], uv: &[u8], pts_us: i64, force_idr: bool) -> Result<()> {
        let expected_y = usize::from(self.width) * usize::from(self.height);
        let expected_uv = expected_y / 2;
        if y.len() != expected_y || uv.len() != expected_uv {
            return Err(Error::InvalidData("NV12 plane size mismatch"));
        }
        if self.submitted_pts.len() >= MAX_FRAMES || self.previous_pts.is_some_and(|p| p >= pts_us) {
            return Err(Error::InvalidData("encoder frame count or timestamp"));
        }
        let total = expected_y + expected_uv;
        // SAFETY: create an owned MF memory buffer and copy the bounded NV12 planes into it.
        let sample = unsafe {
            let buffer = MFCreateMemoryBuffer(total as u32).map_err(|e| check_hr("MFCreateMemoryBuffer(NV12)", e))?;
            let mut dst = std::ptr::null_mut();
            let mut max_len = 0u32;
            buffer.Lock(&mut dst, Some(&mut max_len), None).map_err(|e| check_hr("NV12 Lock", e))?;
            if dst.is_null() || (max_len as usize) < total {
                let _ = buffer.Unlock();
                return Err(Error::InvalidData("short MF NV12 buffer"));
            }
            std::ptr::copy_nonoverlapping(y.as_ptr(), dst, expected_y);
            std::ptr::copy_nonoverlapping(uv.as_ptr(), dst.add(expected_y), expected_uv);
            buffer.Unlock().map_err(|e| check_hr("NV12 Unlock", e))?;
            buffer.SetCurrentLength(total as u32).map_err(|e| check_hr("NV12 SetCurrentLength", e))?;
            let sample = MFCreateSample().map_err(|e| check_hr("MFCreateSample(NV12)", e))?;
            sample.AddBuffer(&buffer).map_err(|e| check_hr("NV12 AddBuffer", e))?;
            sample
                .SetSampleTime(pts_us.checked_mul(10).ok_or(Error::InvalidData("encoder PTS overflow"))?)
                .map_err(|e| check_hr("NV12 SetSampleTime", e))?;
            sample
                .SetSampleDuration(i64::from(self.frame_us) * 10)
                .map_err(|e| check_hr("NV12 SetSampleDuration", e))?;
            sample
        };

        let request_idr = force_idr || self.submitted_pts.is_empty();
        if self.events.is_some() {
            self.wait_async_need_input()?;
            if request_idr {
                self.force_keyframe();
            }
            let mft = self.mft()?;
            // SAFETY: METransformNeedInput was received; MFT is ready to accept stream 0 input.
            unsafe { mft.ProcessInput(0, &sample, 0) }.map_err(|e| check_hr("H264 async ProcessInput", e))?;
        } else {
            loop {
                if request_idr {
                    self.force_keyframe();
                }
                let mft = self.mft()?;
                // SAFETY: synchronous MFT ProcessInput on stream 0 with valid sample.
                match unsafe { mft.ProcessInput(0, &sample, 0) } {
                    Ok(()) => break,
                    Err(e) if e.code() == MF_E_NOTACCEPTING => {
                        self.drain_sync_outputs()?;
                    }
                    Err(e) => return Err(check_hr("H264 ProcessInput", e)),
                }
            }
            self.drain_sync_outputs()?;
        }

        self.submitted_pts.push(pts_us);
        self.previous_pts = Some(pts_us);
        Ok(())
    }

    fn force_keyframe(&self) {
        if let Some(api) = &self.codec_api {
            let one = VARIANT::from(1u32);
            // SAFETY: `api` is a live ICodecAPI queried from our encoder MFT.
            let _ = unsafe { api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &one) };
        }
    }

    fn wait_async_need_input(&mut self) -> Result<()> {
        for _ in 0..4096 {
            let ev_type = self.next_event()?;
            if ev_type == METransformNeedInput.0 as u32 {
                return Ok(());
            } else if ev_type == METransformHaveOutput.0 as u32 {
                self.pull_one_output()?;
            }
        }
        Err(Error::InvalidData("async H.264 encoder stalled waiting for input"))
    }

    fn next_event(&self) -> Result<u32> {
        let events = self.events.as_ref().ok_or(Error::InvalidData("missing event generator"))?;
        // SAFETY: blocking GetEvent(0) on a live unlocked async MFT event generator.
        unsafe {
            let ev = events.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)).map_err(|e| check_hr("GetEvent", e))?;
            if let Ok(hr) = ev.GetStatus()
                && hr.is_err()
            {
                return Err(Error::Platform { operation: "MFT event status", status: hr.0 });
            }
            ev.GetType().map_err(|e| check_hr("IMFMediaEvent::GetType", e))
        }
    }

    fn drain_sync_outputs(&mut self) -> Result<()> {
        for _ in 0..4096 {
            if !self.pull_one_output()? {
                return Ok(());
            }
        }
        Err(Error::InvalidData("H.264 encoder output loop exceeded limit"))
    }

    fn pull_one_output(&mut self) -> Result<bool> {
        // SAFETY: ProcessOutput writes into our stack MFT_OUTPUT_DATA_BUFFER; ManuallyDrop fields
        // are always taken back and released before returning.
        let sample_opt = unsafe {
            let sample = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample().map_err(|e| check_hr("MFCreateSample(h264 out)", e))?;
                let b = MFCreateMemoryBuffer(self.output_buf_size)
                    .map_err(|e| check_hr("MFCreateMemoryBuffer(h264 out)", e))?;
                s.AddBuffer(&b).map_err(|e| check_hr("AddBuffer(h264 out)", e))?;
                Some(s)
            };
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            let mft = self.mft()?;
            let res = mft.ProcessOutput(0, &mut out, &mut status);
            let out_sample = ManuallyDrop::take(&mut out[0].pSample);
            let _events = ManuallyDrop::take(&mut out[0].pEvents);
            match res {
                Ok(()) => out_sample,
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    if let Ok(cur) = mft.GetOutputCurrentType(0) {
                        let _ = mft.SetOutputType(0, &cur, 0);
                        if self.video.avcc.is_empty()
                            && let Ok(sz) = cur.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)
                            && (7..=65_535).contains(&sz)
                        {
                            let mut hdr = vec![0u8; sz as usize];
                            if cur.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut hdr, None).is_ok()
                                && let Ok(Some(avcc)) = sequence_header_to_avcc(&hdr)
                            {
                                self.video.avcc = avcc;
                            }
                        }
                    }
                    return Ok(true);
                }
                Err(e) => return Err(check_hr("H264 ProcessOutput", e)),
            }
        };

        let Some(sample) = sample_opt else { return Ok(true) };
        // SAFETY: ConvertToContiguousBuffer + Lock/Unlock copies the encoded Annex B frame bytes.
        let (annexb, sample_time_hns) = unsafe {
            let buf = sample.ConvertToContiguousBuffer().map_err(|e| check_hr("H264 ConvertToContiguousBuffer", e))?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len)).map_err(|e| check_hr("H264 out Lock", e))?;
            let data = if ptr.is_null() || len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(ptr, len as usize).to_vec()
            };
            let _ = buf.Unlock();
            (data, sample.GetSampleTime().ok())
        };

        let (avcc_opt, data, idr) = annexb_to_avcc(&annexb)?;
        if self.video.avcc.is_empty()
            && let Some(avcc) = avcc_opt
        {
            self.video.avcc = avcc;
        }
        if data.is_empty() {
            return Ok(true);
        }
        if self.video.samples.len() >= MAX_FRAMES {
            return Err(Error::InvalidData("encoder output count"));
        }
        self.bytes = self
            .bytes
            .checked_add(data.len())
            .filter(|n| *n <= MAX_BYTES)
            .ok_or(Error::InvalidData("encoder output size"))?;
        let index = self.video.samples.len();
        if index == 0 && !idr {
            return Err(Error::InvalidData("segment does not start with IDR"));
        }
        let pts_us = self
            .submitted_pts
            .get(index)
            .copied()
            .or_else(|| sample_time_hns.map(|t| t / 10))
            .ok_or(Error::InvalidData("unexpected encoder output frame"))?;
        self.video.samples.push(VideoSample { pts_us, data, idr });
        Ok(true)
    }

    pub fn finish(mut self) -> Result<EncodedVideo> {
        if self.failed || self.submitted_pts.is_empty() {
            return Err(Error::Finished);
        }
        let mft = self.mft()?;
        // SAFETY: signal EOS and drain all remaining encoded frames from the MFT.
        unsafe {
            let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).map_err(|e| check_hr("H264 COMMAND_DRAIN", e))?;
        }
        if self.events.is_some() {
            for _ in 0..4096 {
                let ev_type = self.next_event()?;
                if ev_type == METransformHaveOutput.0 as u32 {
                    self.pull_one_output()?;
                } else if ev_type == METransformDrainComplete.0 as u32 {
                    break;
                }
            }
        } else {
            self.drain_sync_outputs()?;
        }
        if self.video.avcc.is_empty() {
            return Err(Error::InvalidData("missing encoder avcC"));
        }
        if self.video.samples.len() != self.submitted_pts.len() {
            return Err(Error::InvalidData("missing compressed frame"));
        }
        Ok(std::mem::take(&mut self.video))
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // Release all MFT interfaces before calling ShutdownObject, while _mf is still alive.
        self.codec_api = None;
        self.events = None;
        self.mft = None;
        if let Some(act) = self.activate.take() {
            // SAFETY: hardware MFT activations require ShutdownObject after releasing the MFT.
            let _ = unsafe { act.ShutdownObject() };
        }
    }
}

fn enumerate_h264_activates() -> Vec<(IMFActivate, bool)> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut out = Vec::new();
    for (flags, is_hw) in [
        (MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER, true),
        (MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER, false),
    ] {
        let mut activates = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: MFTEnumEx allocates an array of IMFActivate pointers freed with CoTaskMemFree.
        unsafe {
            if MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, Some(&input), Some(&output), &mut activates, &mut count)
                .is_err()
                || activates.is_null()
            {
                continue;
            }
            let slice = std::slice::from_raw_parts_mut(activates, count as usize);
            for slot in slice.iter_mut() {
                if let Some(act) = slot.take() {
                    out.push((act, is_hw));
                }
            }
            CoTaskMemFree(Some(activates.cast()));
        }
    }
    out
}
