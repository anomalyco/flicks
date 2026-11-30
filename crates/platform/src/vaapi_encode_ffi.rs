//! Bounded, one-segment H.264 encoder using Linux VA-API (`libva.so.2` + `libva-drm.so.2`).
//! Loaded dynamically with `dlopen` so binaries run cleanly on headless Linux hosts without
//! `libva` or `/dev/dri/renderD*`, returning `Error::Unsupported` when unavailable.
use crate::{
    EncodedVideo, Error, Result, VideoSample,
    avcc::{annexb_to_avcc, build_h264_pps, build_h264_sps, frame_rate_rational},
};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    fs,
    ptr::null_mut,
    sync::OnceLock,
};

const MAX_FRAMES: usize = 2048;
const MAX_BYTES: usize = 64 << 20;

const VA_STATUS_SUCCESS: c_int = 0;
const VA_INVALID_ID: u32 = 0xffff_ffff;
const VA_INVALID_SURFACE: u32 = 0xffff_ffff;
const VA_FOURCC_NV12: u32 = 0x3231_564e;
const VA_RT_FORMAT_YUV420: u32 = 0x1;
const VA_RC_CBR: u32 = 0x2;
const VA_RC_CQP: u32 = 0x10;
const VA_RC_VBR: u32 = 0x4;

const VA_PROFILE_H264_MAIN: c_int = 6;
const VA_PROFILE_H264_HIGH: c_int = 7;
const VA_PROFILE_H264_CONSTRAINED_BASELINE: c_int = 13;
const VA_ENTRYPOINT_ENC_SLICE: c_int = 6;
const VA_ENTRYPOINT_ENC_SLICE_LP: c_int = 8;

const VA_CONFIG_ATTRIB_RT_FORMAT: c_int = 0;
const VA_CONFIG_ATTRIB_RATE_CONTROL: c_int = 5;
const VA_CONFIG_ATTRIB_ENC_PACKED_HEADERS: c_int = 10;

const VA_ENC_PACKED_HEADER_SEQUENCE: u32 = 0x1;
const VA_ENC_PACKED_HEADER_PICTURE: u32 = 0x2;
const VA_ENC_PACKED_HEADER_TYPE_SEQUENCE: u32 = 1;
const VA_ENC_PACKED_HEADER_TYPE_PICTURE: u32 = 2;

const VA_ENC_CODED_BUFFER_TYPE: c_int = 21;
const VA_ENC_SEQ_PARAM_BUFFER_TYPE: c_int = 22;
const VA_ENC_PIC_PARAM_BUFFER_TYPE: c_int = 23;
const VA_ENC_SLICE_PARAM_BUFFER_TYPE: c_int = 24;
const VA_ENC_PACKED_HEADER_PARAM_BUFFER_TYPE: c_int = 25;
const VA_ENC_PACKED_HEADER_DATA_BUFFER_TYPE: c_int = 26;
const VA_ENC_MISC_PARAM_BUFFER_TYPE: c_int = 27;

const VA_ENC_MISC_PARAM_TYPE_FRAME_RATE: c_int = 0;
const VA_ENC_MISC_PARAM_TYPE_RATE_CONTROL: c_int = 1;
const VA_ENC_MISC_PARAM_TYPE_HRD: c_int = 5;

const VA_PICTURE_H264_INVALID: u32 = 0x1;
const VA_PICTURE_H264_SHORT_TERM_REFERENCE: u32 = 0x8;
const VA_PROGRESSIVE: c_int = 0x1;

type VaDisplay = *mut c_void;
type VaConfigId = u32;
type VaContextId = u32;
type VaSurfaceId = u32;
type VaBufferId = u32;
type VaImageId = u32;
type VaStatus = c_int;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaConfigAttrib {
    kind: c_int,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VaPictureH264 {
    picture_id: VaSurfaceId,
    frame_idx: u32,
    flags: u32,
    top_field_order_cnt: i32,
    bottom_field_order_cnt: i32,
    va_reserved: [u32; 4],
}

impl Default for VaPictureH264 {
    fn default() -> Self {
        Self {
            picture_id: VA_INVALID_SURFACE,
            frame_idx: 0,
            flags: VA_PICTURE_H264_INVALID,
            top_field_order_cnt: 0,
            bottom_field_order_cnt: 0,
            va_reserved: [0; 4],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaImageFormat {
    fourcc: u32,
    byte_order: u32,
    bits_per_pixel: u32,
    depth: u32,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    alpha_mask: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaImage {
    image_id: VaImageId,
    format: VaImageFormat,
    buf: VaBufferId,
    width: u16,
    height: u16,
    data_size: u32,
    num_planes: u32,
    pitches: [u32; 3],
    offsets: [u32; 3],
    num_palette_entries: i32,
    entry_bytes: i32,
    component_order: [i8; 4],
    va_reserved: [u32; 4],
}

#[repr(C)]
struct VaCodedBufferSegment {
    size: u32,
    bit_offset: u32,
    status: u32,
    reserved: u32,
    buf: *mut c_void,
    next: *mut VaCodedBufferSegment,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VaEncSeqParamH264 {
    seq_parameter_set_id: u8,
    level_idc: u8,
    intra_period: u32,
    intra_idr_period: u32,
    ip_period: u32,
    bits_per_second: u32,
    max_num_ref_frames: u32,
    picture_width_in_mbs: u16,
    picture_height_in_mbs: u16,
    seq_fields: u32,
    bit_depth_luma_minus8: u8,
    bit_depth_chroma_minus8: u8,
    num_ref_frames_in_pic_order_cnt_cycle: u8,
    offset_for_non_ref_pic: i32,
    offset_for_top_to_bottom_field: i32,
    offset_for_ref_frame: [i32; 256],
    frame_cropping_flag: u8,
    frame_crop_left_offset: u32,
    frame_crop_right_offset: u32,
    frame_crop_top_offset: u32,
    frame_crop_bottom_offset: u32,
    vui_parameters_present_flag: u8,
    vui_fields: u32,
    aspect_ratio_idc: u8,
    sar_width: u32,
    sar_height: u32,
    num_units_in_tick: u32,
    time_scale: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VaEncPicParamH264 {
    curr_pic: VaPictureH264,
    reference_frames: [VaPictureH264; 16],
    coded_buf: VaBufferId,
    pic_parameter_set_id: u8,
    seq_parameter_set_id: u8,
    last_picture: u8,
    frame_num: u16,
    pic_init_qp: u8,
    num_ref_idx_l0_active_minus1: u8,
    num_ref_idx_l1_active_minus1: u8,
    chroma_qp_index_offset: i8,
    second_chroma_qp_index_offset: i8,
    pic_fields: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VaEncSliceParamH264 {
    macroblock_address: u32,
    num_macroblocks: u32,
    macroblock_info: VaBufferId,
    slice_type: u8,
    pic_parameter_set_id: u8,
    idr_pic_id: u16,
    pic_order_cnt_lsb: u16,
    delta_pic_order_cnt_bottom: i32,
    delta_pic_order_cnt: [i32; 2],
    direct_spatial_mv_pred_flag: u8,
    num_ref_idx_active_override_flag: u8,
    num_ref_idx_l0_active_minus1: u8,
    num_ref_idx_l1_active_minus1: u8,
    ref_pic_list0: [VaPictureH264; 32],
    ref_pic_list1: [VaPictureH264; 32],
    luma_log2_weight_denom: u8,
    chroma_log2_weight_denom: u8,
    luma_weight_l0_flag: u8,
    luma_weight_l0: [i16; 32],
    luma_offset_l0: [i16; 32],
    chroma_weight_l0_flag: u8,
    chroma_weight_l0: [[i16; 2]; 32],
    chroma_offset_l0: [[i16; 2]; 32],
    luma_weight_l1_flag: u8,
    luma_weight_l1: [i16; 32],
    luma_offset_l1: [i16; 32],
    chroma_weight_l1_flag: u8,
    chroma_weight_l1: [[i16; 2]; 32],
    chroma_offset_l1: [[i16; 2]; 32],
    cabac_init_idc: u8,
    slice_qp_delta: i8,
    disable_deblocking_filter_idc: u8,
    slice_alpha_c0_offset_div2: i8,
    slice_beta_offset_div2: i8,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaEncPackedHeaderParam {
    kind: u32,
    bit_length: u32,
    has_emulation_bytes: u8,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaEncMiscRateControl {
    kind: c_int,
    bits_per_second: u32,
    target_percentage: u32,
    window_size: u32,
    initial_qp: u32,
    min_qp: u32,
    basic_unit_size: u32,
    rc_flags: u32,
    icq_quality_factor: u32,
    max_qp: u32,
    quality_factor: u32,
    target_frame_size: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaEncMiscFrameRate {
    kind: c_int,
    framerate: u32,
    framerate_flags: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VaEncMiscHrd {
    kind: c_int,
    initial_buffer_fullness: u32,
    buffer_size: u32,
    va_reserved: [u32; 4],
}

// Compile-time ABI checks verified against libva 2.20 /usr/include/va/va.h & va_enc_h264.h on x86_64/aarch64 Linux.
const _: () = assert!(std::mem::size_of::<VaPictureH264>() == 36);
const _: () = assert!(std::mem::size_of::<VaImageFormat>() == 48);
const _: () = assert!(std::mem::size_of::<VaImage>() == 120);
const _: () = assert!(std::mem::size_of::<VaEncSeqParamH264>() == 1132);
const _: () = assert!(std::mem::size_of::<VaEncPicParamH264>() == 648);
const _: () = assert!(std::mem::size_of::<VaEncSliceParamH264>() == 3140);
const _: () = assert!(std::mem::size_of::<VaEncPackedHeaderParam>() == 28);
const _: () = assert!(std::mem::size_of::<VaEncMiscRateControl>() == 64);
const _: () = assert!(std::mem::size_of::<VaEncMiscFrameRate>() == 28);
const _: () = assert!(std::mem::size_of::<VaEncMiscHrd>() == 28);

struct VaLib {
    _va: *mut c_void,
    _va_drm: *mut c_void,
    get_display_drm: unsafe extern "C" fn(fd: c_int) -> VaDisplay,
    initialize: unsafe extern "C" fn(dpy: VaDisplay, major: *mut c_int, minor: *mut c_int) -> VaStatus,
    terminate: unsafe extern "C" fn(dpy: VaDisplay) -> VaStatus,
    max_num_entrypoints: unsafe extern "C" fn(dpy: VaDisplay) -> c_int,
    query_config_entrypoints:
        unsafe extern "C" fn(dpy: VaDisplay, profile: c_int, entrypoints: *mut c_int, num: *mut c_int) -> VaStatus,
    get_config_attributes: unsafe extern "C" fn(
        dpy: VaDisplay,
        profile: c_int,
        entrypoint: c_int,
        attribs: *mut VaConfigAttrib,
        num: c_int,
    ) -> VaStatus,
    create_config: unsafe extern "C" fn(
        dpy: VaDisplay,
        profile: c_int,
        entrypoint: c_int,
        attribs: *mut VaConfigAttrib,
        num: c_int,
        config_id: *mut VaConfigId,
    ) -> VaStatus,
    destroy_config: unsafe extern "C" fn(dpy: VaDisplay, config_id: VaConfigId) -> VaStatus,
    create_surfaces: unsafe extern "C" fn(
        dpy: VaDisplay,
        format: c_uint,
        width: c_uint,
        height: c_uint,
        surfaces: *mut VaSurfaceId,
        num: c_uint,
        attribs: *mut c_void,
        num_attribs: c_uint,
    ) -> VaStatus,
    destroy_surfaces: unsafe extern "C" fn(dpy: VaDisplay, surfaces: *mut VaSurfaceId, num: c_int) -> VaStatus,
    create_context: unsafe extern "C" fn(
        dpy: VaDisplay,
        config_id: VaConfigId,
        width: c_int,
        height: c_int,
        flag: c_int,
        render_targets: *mut VaSurfaceId,
        num: c_int,
        context: *mut VaContextId,
    ) -> VaStatus,
    destroy_context: unsafe extern "C" fn(dpy: VaDisplay, context: VaContextId) -> VaStatus,
    create_buffer: unsafe extern "C" fn(
        dpy: VaDisplay,
        context: VaContextId,
        kind: c_int,
        size: c_uint,
        num: c_uint,
        data: *mut c_void,
        buf_id: *mut VaBufferId,
    ) -> VaStatus,
    destroy_buffer: unsafe extern "C" fn(dpy: VaDisplay, buf_id: VaBufferId) -> VaStatus,
    map_buffer: unsafe extern "C" fn(dpy: VaDisplay, buf_id: VaBufferId, pbuf: *mut *mut c_void) -> VaStatus,
    unmap_buffer: unsafe extern "C" fn(dpy: VaDisplay, buf_id: VaBufferId) -> VaStatus,
    derive_image: unsafe extern "C" fn(dpy: VaDisplay, surface: VaSurfaceId, image: *mut VaImage) -> VaStatus,
    create_image: unsafe extern "C" fn(
        dpy: VaDisplay,
        format: *mut VaImageFormat,
        width: c_int,
        height: c_int,
        image: *mut VaImage,
    ) -> VaStatus,
    put_image: unsafe extern "C" fn(
        dpy: VaDisplay,
        surface: VaSurfaceId,
        image: VaImageId,
        sx: c_int,
        sy: c_int,
        sw: c_uint,
        sh: c_uint,
        dx: c_int,
        dy: c_int,
        dw: c_uint,
        dh: c_uint,
    ) -> VaStatus,
    destroy_image: unsafe extern "C" fn(dpy: VaDisplay, image: VaImageId) -> VaStatus,
    begin_picture: unsafe extern "C" fn(dpy: VaDisplay, context: VaContextId, target: VaSurfaceId) -> VaStatus,
    render_picture:
        unsafe extern "C" fn(dpy: VaDisplay, context: VaContextId, buffers: *mut VaBufferId, num: c_int) -> VaStatus,
    end_picture: unsafe extern "C" fn(dpy: VaDisplay, context: VaContextId) -> VaStatus,
    sync_surface: unsafe extern "C" fn(dpy: VaDisplay, target: VaSurfaceId) -> VaStatus,
}

// SAFETY: libva handles and resolved function pointers are process-wide immutable symbols.
unsafe impl Send for VaLib {}
// SAFETY: libva handles and resolved function pointers are safe to share across threads.
unsafe impl Sync for VaLib {}

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: `handle` is a valid dlopen handle and `name` is a NUL-terminated C symbol name.
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: caller matches `T` to the documented libva C function signature.
    Some(unsafe { std::mem::transmute_copy(&ptr) })
}

fn va_lib() -> Option<&'static VaLib> {
    static LIB: OnceLock<Option<VaLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        // SAFETY: dlopen/dlsym on standard system shared library sonames; closed on failure.
        unsafe {
            let va = libc::dlopen(c"libva.so.2".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if va.is_null() {
                return None;
            }
            let va_drm = libc::dlopen(c"libva-drm.so.2".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if va_drm.is_null() {
                libc::dlclose(va);
                return None;
            }
            let loaded = (|| -> Option<VaLib> {
                Some(VaLib {
                    _va: va,
                    _va_drm: va_drm,
                    get_display_drm: load_sym(va_drm, c"vaGetDisplayDRM")?,
                    initialize: load_sym(va, c"vaInitialize")?,
                    terminate: load_sym(va, c"vaTerminate")?,
                    max_num_entrypoints: load_sym(va, c"vaMaxNumEntrypoints")?,
                    query_config_entrypoints: load_sym(va, c"vaQueryConfigEntrypoints")?,
                    get_config_attributes: load_sym(va, c"vaGetConfigAttributes")?,
                    create_config: load_sym(va, c"vaCreateConfig")?,
                    destroy_config: load_sym(va, c"vaDestroyConfig")?,
                    create_surfaces: load_sym(va, c"vaCreateSurfaces")?,
                    destroy_surfaces: load_sym(va, c"vaDestroySurfaces")?,
                    create_context: load_sym(va, c"vaCreateContext")?,
                    destroy_context: load_sym(va, c"vaDestroyContext")?,
                    create_buffer: load_sym(va, c"vaCreateBuffer")?,
                    destroy_buffer: load_sym(va, c"vaDestroyBuffer")?,
                    map_buffer: load_sym(va, c"vaMapBuffer")?,
                    unmap_buffer: load_sym(va, c"vaUnmapBuffer")?,
                    derive_image: load_sym(va, c"vaDeriveImage")?,
                    create_image: load_sym(va, c"vaCreateImage")?,
                    put_image: load_sym(va, c"vaPutImage")?,
                    destroy_image: load_sym(va, c"vaDestroyImage")?,
                    begin_picture: load_sym(va, c"vaBeginPicture")?,
                    render_picture: load_sym(va, c"vaRenderPicture")?,
                    end_picture: load_sym(va, c"vaEndPicture")?,
                    sync_surface: load_sym(va, c"vaSyncSurface")?,
                })
            })();
            if loaded.is_none() {
                libc::dlclose(va_drm);
                libc::dlclose(va);
            }
            loaded
        }
    })
    .as_ref()
}

fn check_va(status: VaStatus, operation: &'static str) -> Result<()> {
    if status == VA_STATUS_SUCCESS { Ok(()) } else { Err(Error::Platform { operation, status }) }
}

struct OpenedDevice {
    lib: &'static VaLib,
    fd: c_int,
    display: VaDisplay,
    profile: c_int,
    entrypoint: c_int,
    rc_mode: u32,
    packed_headers: u32,
}

fn open_vaapi_h264_device() -> Result<OpenedDevice> {
    let lib = va_lib().ok_or(Error::Unsupported("libva.so.2 / libva-drm.so.2 not available"))?;
    let mut nodes: Vec<String> = fs::read_dir("/dev/dri")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.starts_with("renderD").then(|| format!("/dev/dri/{name}"))
        })
        .collect();
    nodes.sort();
    for path in nodes {
        let Ok(cpath) = CString::new(path) else { continue };
        // SAFETY: `cpath` is NUL-terminated; O_RDWR|O_CLOEXEC opens a DRM render node safely.
        let fd = unsafe { libc::open(cpath.as_ptr() as *const c_char, libc::O_RDWR | libc::O_CLOEXEC) };
        if fd < 0 {
            continue;
        }
        // SAFETY: `fd` is a valid open DRM render node descriptor.
        let display = unsafe { (lib.get_display_drm)(fd) };
        if display.is_null() {
            // SAFETY: close descriptor we opened above.
            unsafe { libc::close(fd) };
            continue;
        }
        let (mut major, mut minor) = (0, 0);
        // SAFETY: `display` is non-null from vaGetDisplayDRM; major/minor are valid out pointers.
        if unsafe { (lib.initialize)(display, &mut major, &mut minor) } != VA_STATUS_SUCCESS {
            // SAFETY: close descriptor after failed vaInitialize.
            unsafe { libc::close(fd) };
            continue;
        }
        if let Some((profile, entrypoint, rc_mode, packed_headers)) = probe_h264_encode(lib, display) {
            return Ok(OpenedDevice { lib, fd, display, profile, entrypoint, rc_mode, packed_headers });
        }
        // SAFETY: vaInitialize succeeded; terminate display before closing fd.
        unsafe {
            (lib.terminate)(display);
            libc::close(fd);
        }
    }
    Err(Error::Unsupported("no VA-API H.264 render node available"))
}

fn probe_h264_encode(lib: &'static VaLib, display: VaDisplay) -> Option<(c_int, c_int, u32, u32)> {
    // SAFETY: `display` is initialized; query supported H.264 encode profiles and attributes.
    unsafe {
        let max_ep = (lib.max_num_entrypoints)(display);
        if max_ep <= 0 || max_ep > 64 {
            return None;
        }
        let mut eps = vec![0 as c_int; max_ep as usize];
        for profile in [VA_PROFILE_H264_HIGH, VA_PROFILE_H264_MAIN, VA_PROFILE_H264_CONSTRAINED_BASELINE] {
            let mut num = 0;
            if (lib.query_config_entrypoints)(display, profile, eps.as_mut_ptr(), &mut num) != VA_STATUS_SUCCESS {
                continue;
            }
            let slice = eps.get(..num.max(0) as usize)?;
            for &ep in &[VA_ENTRYPOINT_ENC_SLICE, VA_ENTRYPOINT_ENC_SLICE_LP] {
                if !slice.contains(&ep) {
                    continue;
                }
                let mut attribs = [
                    VaConfigAttrib { kind: VA_CONFIG_ATTRIB_RT_FORMAT, value: 0 },
                    VaConfigAttrib { kind: VA_CONFIG_ATTRIB_RATE_CONTROL, value: 0 },
                    VaConfigAttrib { kind: VA_CONFIG_ATTRIB_ENC_PACKED_HEADERS, value: 0 },
                ];
                if (lib.get_config_attributes)(display, profile, ep, attribs.as_mut_ptr(), attribs.len() as c_int)
                    != VA_STATUS_SUCCESS
                {
                    continue;
                }
                if attribs[0].value & VA_RT_FORMAT_YUV420 == 0 {
                    continue;
                }
                let rc_mask = attribs[1].value;
                let rc_mode = if rc_mask & VA_RC_VBR != 0 {
                    VA_RC_VBR
                } else if rc_mask & VA_RC_CBR != 0 {
                    VA_RC_CBR
                } else if rc_mask & VA_RC_CQP != 0 {
                    VA_RC_CQP
                } else {
                    continue;
                };
                return Some((profile, ep, rc_mode, attribs[2].value));
            }
        }
        None
    }
}

/// Probe once whether a usable Linux VA-API H.264 hardware encoder is available.
pub fn is_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let Ok(dev) = open_vaapi_h264_device() else { return false };
        // SAFETY: clean teardown of the probed VA display and render node fd.
        unsafe {
            (dev.lib.terminate)(dev.display);
            libc::close(dev.fd);
        }
        true
    })
}

pub struct H264Encoder {
    lib: &'static VaLib,
    fd: c_int,
    display: VaDisplay,
    config: VaConfigId,
    context: VaContextId,
    surfaces: [VaSurfaceId; 3], // 0 = input, 1..2 = ping-pong reconstructed reference surfaces
    coded_buf: VaBufferId,
    profile: c_int,
    rc_mode: u32,
    packed_headers: u32,
    width: u16,
    height: u16,
    bitrate: u32,
    fps_num: u32,
    fps_den: u32,
    frame_index: u32,
    frame_num: u16,
    idr_pic_id: u16,
    recon_slot: usize,
    previous_pts: Option<i64>,
    video: EncodedVideo,
    bytes: usize,
    failed: bool,
}

impl H264Encoder {
    /// H.264 High/Main 4.2, SDR BT.709, no B-frames. Returns `Error::Unsupported` when no
    /// VA-API H.264 driver/device is available on this host.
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
        let dev = open_vaapi_h264_device()?;
        let coded_w = u32::from(width).div_ceil(16) * 16;
        let coded_h = u32::from(height).div_ceil(16) * 16;
        let (fps_num, fps_den) = frame_rate_rational(frame_us);
        let mut attribs = vec![
            VaConfigAttrib { kind: VA_CONFIG_ATTRIB_RT_FORMAT, value: VA_RT_FORMAT_YUV420 },
            VaConfigAttrib { kind: VA_CONFIG_ATTRIB_RATE_CONTROL, value: dev.rc_mode },
        ];
        let packed = dev.packed_headers & (VA_ENC_PACKED_HEADER_SEQUENCE | VA_ENC_PACKED_HEADER_PICTURE);
        if packed != 0 {
            attribs.push(VaConfigAttrib { kind: VA_CONFIG_ATTRIB_ENC_PACKED_HEADERS, value: packed });
        }

        let mut enc = Self {
            lib: dev.lib,
            fd: dev.fd,
            display: dev.display,
            config: VA_INVALID_ID,
            context: VA_INVALID_ID,
            surfaces: [VA_INVALID_SURFACE; 3],
            coded_buf: VA_INVALID_ID,
            profile: dev.profile,
            rc_mode: dev.rc_mode,
            packed_headers: packed,
            width,
            height,
            bitrate,
            fps_num,
            fps_den,
            frame_index: 0,
            frame_num: 0,
            idr_pic_id: 0,
            recon_slot: 0,
            previous_pts: None,
            video: EncodedVideo::default(),
            bytes: 0,
            failed: false,
        };

        // SAFETY: `enc.display` is initialized; Drop cleans up every resource created before any error.
        unsafe {
            check_va(
                (enc.lib.create_config)(
                    enc.display,
                    dev.profile,
                    dev.entrypoint,
                    attribs.as_mut_ptr(),
                    attribs.len() as c_int,
                    &mut enc.config,
                ),
                "vaCreateConfig",
            )?;
            check_va(
                (enc.lib.create_surfaces)(
                    enc.display,
                    VA_RT_FORMAT_YUV420,
                    coded_w,
                    coded_h,
                    enc.surfaces.as_mut_ptr(),
                    enc.surfaces.len() as c_uint,
                    null_mut(),
                    0,
                ),
                "vaCreateSurfaces",
            )?;
            check_va(
                (enc.lib.create_context)(
                    enc.display,
                    enc.config,
                    coded_w as c_int,
                    coded_h as c_int,
                    VA_PROGRESSIVE,
                    enc.surfaces.as_mut_ptr(),
                    enc.surfaces.len() as c_int,
                    &mut enc.context,
                ),
                "vaCreateContext",
            )?;
            let coded_size = (coded_w * coded_h * 3 / 2).max(256 * 1024);
            check_va(
                (enc.lib.create_buffer)(
                    enc.display,
                    enc.context,
                    VA_ENC_CODED_BUFFER_TYPE,
                    coded_size,
                    1,
                    null_mut(),
                    &mut enc.coded_buf,
                ),
                "vaCreateBuffer(coded)",
            )?;
        }
        Ok(enc)
    }

    /// Submit one tightly packed NV12 SDR BT.709 frame (`y` = width*height, `uv` = width*height/2).
    pub fn encode_nv12(&mut self, y: &[u8], uv: &[u8], pts_us: i64, force_idr: bool) -> Result<()> {
        if self.failed {
            return Err(Error::Finished);
        }
        let res = self.submit_nv12(y, uv, pts_us, force_idr);
        self.failed = res.is_err();
        res
    }

    fn upload_nv12(&self, y: &[u8], uv: &[u8]) -> Result<()> {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        let input_surface = self.surfaces[0];
        let mut image = VaImage::default();
        // SAFETY: try vaDeriveImage first for zero-copy upload; fall back to vaCreateImage + vaPutImage.
        unsafe {
            let derived = (self.lib.derive_image)(self.display, input_surface, &mut image) == VA_STATUS_SUCCESS
                && image.format.fourcc == VA_FOURCC_NV12
                && image.num_planes >= 2;
            if !derived {
                if image.image_id != 0 && image.image_id != VA_INVALID_ID {
                    let _ = (self.lib.destroy_image)(self.display, image.image_id);
                }
                let mut fmt = VaImageFormat { fourcc: VA_FOURCC_NV12, bits_per_pixel: 12, ..Default::default() };
                check_va(
                    (self.lib.create_image)(self.display, &mut fmt, w as c_int, h as c_int, &mut image),
                    "vaCreateImage(NV12)",
                )?;
            }
            let mut ptr = null_mut();
            let map_res = check_va((self.lib.map_buffer)(self.display, image.buf, &mut ptr), "vaMapBuffer(NV12)");
            if let Err(e) = map_res {
                let _ = (self.lib.destroy_image)(self.display, image.image_id);
                return Err(e);
            }
            if ptr.is_null() {
                let _ = (self.lib.unmap_buffer)(self.display, image.buf);
                let _ = (self.lib.destroy_image)(self.display, image.image_id);
                return Err(Error::InvalidData("null VAImage mapping"));
            }
            let base = ptr.cast::<u8>();
            let y_pitch = image.pitches[0] as usize;
            let uv_pitch = image.pitches[1] as usize;
            let y_off = image.offsets[0] as usize;
            let uv_off = image.offsets[1] as usize;
            let data_size = image.data_size as usize;
            let copy_ok = y_pitch >= w
                && uv_pitch >= w
                && y_off.checked_add(y_pitch * h).is_some_and(|e| e <= data_size)
                && uv_off.checked_add(uv_pitch * (h / 2)).is_some_and(|e| e <= data_size);
            if copy_ok {
                for row in 0..h {
                    std::ptr::copy_nonoverlapping(y.as_ptr().add(row * w), base.add(y_off + row * y_pitch), w);
                }
                for row in 0..(h / 2) {
                    std::ptr::copy_nonoverlapping(uv.as_ptr().add(row * w), base.add(uv_off + row * uv_pitch), w);
                }
            }
            let _ = (self.lib.unmap_buffer)(self.display, image.buf);
            let put_res = if copy_ok && !derived {
                check_va(
                    (self.lib.put_image)(
                        self.display,
                        input_surface,
                        image.image_id,
                        0,
                        0,
                        w as c_uint,
                        h as c_uint,
                        0,
                        0,
                        w as c_uint,
                        h as c_uint,
                    ),
                    "vaPutImage(NV12)",
                )
            } else if copy_ok {
                Ok(())
            } else {
                Err(Error::InvalidData("VAImage NV12 pitch/offset bounds"))
            };
            let _ = (self.lib.destroy_image)(self.display, image.image_id);
            put_res
        }
    }

    fn submit_nv12(&mut self, y: &[u8], uv: &[u8], pts_us: i64, force_idr: bool) -> Result<()> {
        let expected_y = usize::from(self.width) * usize::from(self.height);
        if y.len() != expected_y || uv.len() != expected_y / 2 {
            return Err(Error::InvalidData("NV12 plane size mismatch"));
        }
        if self.video.samples.len() >= MAX_FRAMES || self.previous_pts.is_some_and(|p| p >= pts_us) {
            return Err(Error::InvalidData("encoder frame count or timestamp"));
        }
        self.upload_nv12(y, uv)?;

        let is_idr = force_idr || self.frame_index == 0;
        if is_idr {
            self.frame_num = 0;
        }
        let mb_w = self.width.div_ceil(16);
        let mb_h = self.height.div_ceil(16);
        let curr_recon = self.surfaces[1 + self.recon_slot];
        let prev_recon = self.surfaces[1 + (1 - self.recon_slot)];
        let cabac = self.profile != VA_PROFILE_H264_CONSTRAINED_BASELINE;
        let transform_8x8 = self.profile == VA_PROFILE_H264_HIGH;
        let (profile_idc, constraint) = match self.profile {
            VA_PROFILE_H264_HIGH => (100u8, 0u8),
            VA_PROFILE_H264_MAIN => (77u8, 0u8),
            _ => (66u8, 0xc0u8),
        };

        let mut bufs: Vec<VaBufferId> = Vec::with_capacity(10);
        // SAFETY: all parameter buffers are created for `self.context`, submitted to vaRenderPicture
        // inside vaBeginPicture..vaEndPicture, synced, and destroyed before returning.
        let encode_result = unsafe {
            let mut add_buf = |kind: c_int, data: *const u8, len: usize| -> Result<()> {
                let mut id = VA_INVALID_ID;
                check_va(
                    (self.lib.create_buffer)(
                        self.display,
                        self.context,
                        kind,
                        len as c_uint,
                        1,
                        data.cast_mut().cast(),
                        &mut id,
                    ),
                    "vaCreateBuffer(param)",
                )?;
                bufs.push(id);
                Ok(())
            };

            if is_idr {
                let crop_r = (u32::from(mb_w) * 16 - u32::from(self.width)) / 2;
                let crop_b = (u32::from(mb_h) * 16 - u32::from(self.height)) / 2;
                // seq_fields bitfield: chroma_format_idc=1 | frame_mbs_only_flag=1<<2 | direct_8x8=1<<5 | log2_max_poc_lsb_minus4=2<<12
                let seq_fields = 1u32 | (1 << 2) | (1 << 5) | (2 << 12);
                // vui_fields: timing_info_present_flag=1<<1 | bitstream_restriction=1<<2 | mv_h=11<<3 | mv_v=11<<8 | fixed_fps=1<<13 | mv_over_bounds=1<<15
                let vui_fields = (1 << 1) | (1 << 2) | (11 << 3) | (11 << 8) | (1 << 13) | (1 << 15);
                let seq = VaEncSeqParamH264 {
                    seq_parameter_set_id: 0,
                    level_idc: 42,
                    intra_period: MAX_FRAMES as u32,
                    intra_idr_period: MAX_FRAMES as u32,
                    ip_period: 1,
                    bits_per_second: self.bitrate,
                    max_num_ref_frames: 1,
                    picture_width_in_mbs: mb_w,
                    picture_height_in_mbs: mb_h,
                    seq_fields,
                    bit_depth_luma_minus8: 0,
                    bit_depth_chroma_minus8: 0,
                    num_ref_frames_in_pic_order_cnt_cycle: 0,
                    offset_for_non_ref_pic: 0,
                    offset_for_top_to_bottom_field: 0,
                    offset_for_ref_frame: [0; 256],
                    frame_cropping_flag: u8::from(crop_r > 0 || crop_b > 0),
                    frame_crop_left_offset: 0,
                    frame_crop_right_offset: crop_r,
                    frame_crop_top_offset: 0,
                    frame_crop_bottom_offset: crop_b,
                    vui_parameters_present_flag: 1,
                    vui_fields,
                    aspect_ratio_idc: 0,
                    sar_width: 1,
                    sar_height: 1,
                    num_units_in_tick: self.fps_den,
                    time_scale: self.fps_num.saturating_mul(2),
                    va_reserved: [0; 4],
                };
                add_buf(
                    VA_ENC_SEQ_PARAM_BUFFER_TYPE,
                    (&seq as *const VaEncSeqParamH264).cast(),
                    std::mem::size_of_val(&seq),
                )?;

                if self.rc_mode != VA_RC_CQP {
                    let rc = VaEncMiscRateControl {
                        kind: VA_ENC_MISC_PARAM_TYPE_RATE_CONTROL,
                        bits_per_second: if self.rc_mode == VA_RC_VBR {
                            self.bitrate.saturating_mul(5) / 4
                        } else {
                            self.bitrate
                        },
                        target_percentage: if self.rc_mode == VA_RC_VBR { 80 } else { 100 },
                        window_size: 1000,
                        initial_qp: 26,
                        min_qp: 12,
                        max_qp: 51,
                        ..Default::default()
                    };
                    add_buf(
                        VA_ENC_MISC_PARAM_BUFFER_TYPE,
                        (&rc as *const VaEncMiscRateControl).cast(),
                        std::mem::size_of_val(&rc),
                    )?;
                    let fr = VaEncMiscFrameRate {
                        kind: VA_ENC_MISC_PARAM_TYPE_FRAME_RATE,
                        framerate: (self.fps_den << 16) | (self.fps_num & 0xffff),
                        ..Default::default()
                    };
                    add_buf(
                        VA_ENC_MISC_PARAM_BUFFER_TYPE,
                        (&fr as *const VaEncMiscFrameRate).cast(),
                        std::mem::size_of_val(&fr),
                    )?;
                    let hrd = VaEncMiscHrd {
                        kind: VA_ENC_MISC_PARAM_TYPE_HRD,
                        initial_buffer_fullness: self.bitrate,
                        buffer_size: self.bitrate.saturating_mul(2),
                        ..Default::default()
                    };
                    add_buf(
                        VA_ENC_MISC_PARAM_BUFFER_TYPE,
                        (&hrd as *const VaEncMiscHrd).cast(),
                        std::mem::size_of_val(&hrd),
                    )?;
                }

                if self.packed_headers & VA_ENC_PACKED_HEADER_SEQUENCE != 0 {
                    let sps = build_h264_sps(
                        profile_idc,
                        constraint,
                        42,
                        self.width,
                        self.height,
                        self.fps_num,
                        self.fps_den,
                    );
                    let ph = VaEncPackedHeaderParam {
                        kind: VA_ENC_PACKED_HEADER_TYPE_SEQUENCE,
                        bit_length: (sps.len() * 8) as u32,
                        has_emulation_bytes: 1,
                        va_reserved: [0; 4],
                    };
                    add_buf(
                        VA_ENC_PACKED_HEADER_PARAM_BUFFER_TYPE,
                        (&ph as *const VaEncPackedHeaderParam).cast(),
                        std::mem::size_of_val(&ph),
                    )?;
                    add_buf(VA_ENC_PACKED_HEADER_DATA_BUFFER_TYPE, sps.as_ptr(), sps.len())?;
                }
                if self.packed_headers & VA_ENC_PACKED_HEADER_PICTURE != 0 {
                    let pps = build_h264_pps(cabac, transform_8x8);
                    let ph = VaEncPackedHeaderParam {
                        kind: VA_ENC_PACKED_HEADER_TYPE_PICTURE,
                        bit_length: (pps.len() * 8) as u32,
                        has_emulation_bytes: 1,
                        va_reserved: [0; 4],
                    };
                    add_buf(
                        VA_ENC_PACKED_HEADER_PARAM_BUFFER_TYPE,
                        (&ph as *const VaEncPackedHeaderParam).cast(),
                        std::mem::size_of_val(&ph),
                    )?;
                    add_buf(VA_ENC_PACKED_HEADER_DATA_BUFFER_TYPE, pps.as_ptr(), pps.len())?;
                }
            }

            let poc = ((self.frame_num as i32) * 2) & 63;
            let curr_pic = VaPictureH264 {
                picture_id: curr_recon,
                frame_idx: u32::from(self.frame_num),
                flags: 0,
                top_field_order_cnt: poc,
                bottom_field_order_cnt: poc,
                va_reserved: [0; 4],
            };
            let mut ref_frames = [VaPictureH264::default(); 16];
            if !is_idr {
                let prev_fn = self.frame_num.wrapping_sub(1) & 15;
                let prev_poc = ((prev_fn as i32) * 2) & 63;
                ref_frames[0] = VaPictureH264 {
                    picture_id: prev_recon,
                    frame_idx: u32::from(prev_fn),
                    flags: VA_PICTURE_H264_SHORT_TERM_REFERENCE,
                    top_field_order_cnt: prev_poc,
                    bottom_field_order_cnt: prev_poc,
                    va_reserved: [0; 4],
                };
            }
            let pic_fields = u32::from(is_idr)
                | (1u32 << 1) // reference_pic_flag = 1
                | (u32::from(cabac) << 3)
                | (u32::from(transform_8x8) << 8)
                | (1u32 << 9); // deblocking_filter_control_present_flag
            let pic = VaEncPicParamH264 {
                curr_pic,
                reference_frames: ref_frames,
                coded_buf: self.coded_buf,
                pic_parameter_set_id: 0,
                seq_parameter_set_id: 0,
                last_picture: 0,
                frame_num: self.frame_num,
                pic_init_qp: 26,
                num_ref_idx_l0_active_minus1: 0,
                num_ref_idx_l1_active_minus1: 0,
                chroma_qp_index_offset: 0,
                second_chroma_qp_index_offset: 0,
                pic_fields,
                va_reserved: [0; 4],
            };
            add_buf(
                VA_ENC_PIC_PARAM_BUFFER_TYPE,
                (&pic as *const VaEncPicParamH264).cast(),
                std::mem::size_of_val(&pic),
            )?;

            let mut ref_list0 = [VaPictureH264::default(); 32];
            if !is_idr {
                ref_list0[0] = ref_frames[0];
            }
            let slice = VaEncSliceParamH264 {
                macroblock_address: 0,
                num_macroblocks: u32::from(mb_w) * u32::from(mb_h),
                macroblock_info: VA_INVALID_ID,
                slice_type: if is_idr { 2 } else { 0 }, // 2 = I, 0 = P
                pic_parameter_set_id: 0,
                idr_pic_id: self.idr_pic_id,
                pic_order_cnt_lsb: poc as u16,
                delta_pic_order_cnt_bottom: 0,
                delta_pic_order_cnt: [0; 2],
                direct_spatial_mv_pred_flag: 1,
                num_ref_idx_active_override_flag: 0,
                num_ref_idx_l0_active_minus1: 0,
                num_ref_idx_l1_active_minus1: 0,
                ref_pic_list0: ref_list0,
                ref_pic_list1: [VaPictureH264::default(); 32],
                luma_log2_weight_denom: 0,
                chroma_log2_weight_denom: 0,
                luma_weight_l0_flag: 0,
                luma_weight_l0: [0; 32],
                luma_offset_l0: [0; 32],
                chroma_weight_l0_flag: 0,
                chroma_weight_l0: [[0; 2]; 32],
                chroma_offset_l0: [[0; 2]; 32],
                luma_weight_l1_flag: 0,
                luma_weight_l1: [0; 32],
                luma_offset_l1: [0; 32],
                chroma_weight_l1_flag: 0,
                chroma_weight_l1: [[0; 2]; 32],
                chroma_offset_l1: [[0; 2]; 32],
                cabac_init_idc: 0,
                slice_qp_delta: 0,
                disable_deblocking_filter_idc: 0,
                slice_alpha_c0_offset_div2: 0,
                slice_beta_offset_div2: 0,
                va_reserved: [0; 4],
            };
            add_buf(
                VA_ENC_SLICE_PARAM_BUFFER_TYPE,
                (&slice as *const VaEncSliceParamH264).cast(),
                std::mem::size_of_val(&slice),
            )?;

            check_va((self.lib.begin_picture)(self.display, self.context, self.surfaces[0]), "vaBeginPicture")?;
            let render = check_va(
                (self.lib.render_picture)(self.display, self.context, bufs.as_mut_ptr(), bufs.len() as c_int),
                "vaRenderPicture",
            );
            let end = check_va((self.lib.end_picture)(self.display, self.context), "vaEndPicture");
            render.and(end)?;
            check_va((self.lib.sync_surface)(self.display, self.surfaces[0]), "vaSyncSurface")?;

            let mut seg_ptr = null_mut();
            check_va((self.lib.map_buffer)(self.display, self.coded_buf, &mut seg_ptr), "vaMapBuffer(coded)")?;
            let mut annexb = Vec::new();
            let mut cur = seg_ptr.cast::<VaCodedBufferSegment>();
            let mut seg_guard = 0usize;
            while !cur.is_null() && seg_guard < 1024 {
                seg_guard += 1;
                let seg = &*cur;
                if !seg.buf.is_null() && seg.size > 0 {
                    let slice = std::slice::from_raw_parts(seg.buf.cast::<u8>(), seg.size as usize);
                    annexb.extend_from_slice(slice);
                }
                cur = seg.next;
            }
            let _ = (self.lib.unmap_buffer)(self.display, self.coded_buf);
            Ok(annexb)
        };

        for id in bufs {
            // SAFETY: destroy transient parameter buffers created for this frame.
            unsafe {
                let _ = (self.lib.destroy_buffer)(self.display, id);
            }
        }

        let annexb = encode_result?;
        let (avcc_opt, data, idr) = annexb_to_avcc(&annexb)?;
        if self.video.avcc.is_empty()
            && let Some(avcc) = avcc_opt
        {
            self.video.avcc = avcc;
        }
        if data.is_empty() {
            return Err(Error::InvalidData("empty VA-API H.264 output"));
        }
        if self.video.samples.is_empty() && !idr {
            return Err(Error::InvalidData("segment does not start with IDR"));
        }
        self.bytes = self
            .bytes
            .checked_add(data.len())
            .filter(|n| *n <= MAX_BYTES)
            .ok_or(Error::InvalidData("encoder output size"))?;
        self.video.samples.push(VideoSample { pts_us, data, idr });
        self.frame_index += 1;
        self.frame_num = (self.frame_num + 1) & 15;
        if is_idr {
            self.idr_pic_id = self.idr_pic_id.wrapping_add(1);
        }
        self.recon_slot = 1 - self.recon_slot;
        self.previous_pts = Some(pts_us);
        Ok(())
    }

    pub fn finish(mut self) -> Result<EncodedVideo> {
        if self.failed || self.video.samples.is_empty() {
            return Err(Error::Finished);
        }
        if self.video.avcc.is_empty() {
            return Err(Error::InvalidData("missing encoder avcC"));
        }
        Ok(std::mem::take(&mut self.video))
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // SAFETY: tear down VA-API resources in reverse creation order and close DRM render node.
        unsafe {
            if self.coded_buf != VA_INVALID_ID {
                let _ = (self.lib.destroy_buffer)(self.display, self.coded_buf);
            }
            if self.context != VA_INVALID_ID {
                let _ = (self.lib.destroy_context)(self.display, self.context);
            }
            if self.surfaces[0] != VA_INVALID_SURFACE {
                let _ =
                    (self.lib.destroy_surfaces)(self.display, self.surfaces.as_mut_ptr(), self.surfaces.len() as c_int);
            }
            if self.config != VA_INVALID_ID {
                let _ = (self.lib.destroy_config)(self.display, self.config);
            }
            if !self.display.is_null() {
                let _ = (self.lib.terminate)(self.display);
            }
            if self.fd >= 0 {
                libc::close(self.fd);
            }
        }
    }
}
