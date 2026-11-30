//! Pure-Rust H.264 Annex B -> AVCC framing and SPS/PPS helpers shared by
//! non-macOS hardware/OS encoders (Windows Media Foundation and Linux VA-API).
use crate::{Error, Result};
use flicks_container::isobmff::AvcConfig;

/// Split an Annex B H.264 byte stream (3- or 4-byte start codes) into raw NAL units.
pub(crate) fn split_annexb(mut data: &[u8]) -> Vec<&[u8]> {
    let mut nals = Vec::new();
    let mut start = None;
    let mut i = 0usize;
    while i < data.len() {
        let sc = if data.get(i..i + 4) == Some(&[0, 0, 0, 1][..]) {
            4
        } else if data.get(i..i + 3) == Some(&[0, 0, 1][..]) {
            3
        } else {
            0
        };
        if sc != 0 {
            if let Some(s) = start {
                let nal = trim_trailing_zeros(&data[s..i]);
                if !nal.is_empty() {
                    nals.push(nal);
                }
            }
            i += sc;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(s) = start {
        let nal = trim_trailing_zeros(&data[s..]);
        if !nal.is_empty() {
            nals.push(nal);
        }
    }
    data = &[];
    let _ = data;
    nals
}

fn trim_trailing_zeros(mut nal: &[u8]) -> &[u8] {
    while nal.last() == Some(&0) {
        nal = &nal[..nal.len() - 1];
    }
    nal
}

/// Convert an Annex B H.264 access unit into:
/// - optional `avcC` payload (when both SPS and PPS are present)
/// - 4-byte length-prefixed AVCC payload (with SPS/PPS/AUD stripped for `avc1` CMAF samples)
/// - whether any VCL NAL in the access unit is an IDR slice (type 5).
pub(crate) fn annexb_to_avcc(annexb: &[u8]) -> Result<(Option<Vec<u8>>, Vec<u8>, bool)> {
    let nals = split_annexb(annexb);
    let mut sps = Vec::new();
    let mut pps = Vec::new();
    let mut out = Vec::with_capacity(annexb.len());
    let mut idr = false;
    for nal in nals {
        let Some(&head) = nal.first() else { continue };
        if head & 0x80 != 0 {
            return Err(Error::InvalidData("forbidden H.264 NAL bit"));
        }
        let kind = head & 0x1f;
        match kind {
            7 => sps.push(nal.to_vec()),
            8 => pps.push(nal.to_vec()),
            9 => {} // Strip AUD for compact avc1 samples.
            _ => {
                if kind == 5 {
                    idr = true;
                }
                let len = u32::try_from(nal.len()).map_err(|_| Error::InvalidData("H.264 NAL size overflow"))?;
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(nal);
            }
        }
    }
    let avcc = if !sps.is_empty() && !pps.is_empty() { Some(build_avcc(sps, pps)?) } else { None };
    Ok((avcc, out, idr))
}

/// Parse an Annex B sequence header (SPS + PPS, e.g. from MF_MT_MPEG_SEQUENCE_HEADER)
/// into an AVCDecoderConfigurationRecord (`avcC`).
#[cfg(any(windows, test))]
pub(crate) fn sequence_header_to_avcc(header: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut sps = Vec::new();
    let mut pps = Vec::new();
    for nal in split_annexb(header) {
        let Some(&head) = nal.first() else { continue };
        match head & 0x1f {
            7 => sps.push(nal.to_vec()),
            8 => pps.push(nal.to_vec()),
            _ => {}
        }
    }
    if sps.is_empty() || pps.is_empty() {
        return Ok(None);
    }
    build_avcc(sps, pps).map(Some)
}

pub(crate) fn build_avcc(sps: Vec<Vec<u8>>, pps: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    let first = sps.first().ok_or(Error::InvalidData("missing H.264 SPS"))?;
    if first.len() < 4 || pps.is_empty() {
        return Err(Error::InvalidData("short H.264 SPS or missing PPS"));
    }
    let data = AvcConfig::new(sps, pps, 4).to_bytes();
    if data.first() != Some(&1) || data.get(4).is_none_or(|b| b & 3 != 3) {
        return Err(Error::InvalidData("invalid encoder avcC"));
    }
    Ok(data)
}

/// Snap a frame duration in microseconds to a clean rational FPS (num, den) for hardware encoders
/// that reject huge rational denominators like 1_000_000 / 41_667.
pub(crate) fn frame_rate_rational(frame_us: u32) -> (u32, u32) {
    let common = [
        (24_000, 1001, 41_708u32),
        (24, 1, 41_667),
        (25, 1, 40_000),
        (30_000, 1001, 33_367),
        (30, 1, 33_333),
        (50, 1, 20_000),
        (60_000, 1001, 16_683),
        (60, 1, 16_667),
    ];
    if let Some((num, den, _)) = common
        .into_iter()
        .filter(|&(_, _, nominal_us)| frame_us.abs_diff(nominal_us) <= 10)
        .min_by_key(|&(_, _, n)| frame_us.abs_diff(n))
    {
        return (num, den);
    }
    let fps = (1_000_000u64 + u64::from(frame_us) / 2) / u64::from(frame_us.max(1));
    (fps.clamp(1, 60) as u32, 1)
}

/// Build an H.264 Annex B NAL (with 4-byte start code and emulation-prevention bytes)
/// from a NAL header byte and raw RBSP payload.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn rbsp_to_annexb_nal(header: u8, rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + 8);
    out.extend_from_slice(&[0, 0, 0, 1, header]);
    let mut zeros = 0u8;
    for &b in rbsp {
        if zeros == 2 && b <= 3 {
            out.push(0x03);
            zeros = 0;
        }
        out.push(b);
        if b == 0 {
            zeros = zeros.saturating_add(1);
        } else {
            zeros = 0;
        }
    }
    out
}

/// Build a conformant H.264 High 4.2 (or Main/Constrained Baseline) SPS NAL with BT.709 SDR VUI
/// and exact frame cropping for non-multiple-of-16 dimensions. Used by Linux VA-API packed headers.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn build_h264_sps(
    profile_idc: u8,
    constraint_flags: u8,
    level_idc: u8,
    width: u16,
    height: u16,
    fps_num: u32,
    fps_den: u32,
) -> Vec<u8> {
    use flicks_container::bitstream::BitWriter;
    let mb_w = u32::from(width).div_ceil(16);
    let mb_h = u32::from(height).div_ceil(16);
    let crop_right = (mb_w * 16 - u32::from(width)) / 2;
    let crop_bottom = (mb_h * 16 - u32::from(height)) / 2;
    let mut b = BitWriter::new();
    b.write_bits(u32::from(profile_idc), 8);
    b.write_bits(u32::from(constraint_flags), 8);
    b.write_bits(u32::from(level_idc), 8);
    b.write_ue(0); // seq_parameter_set_id
    if matches!(profile_idc, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        b.write_ue(1); // chroma_format_idc = 4:2:0
        b.write_ue(0); // bit_depth_luma_minus8
        b.write_ue(0); // bit_depth_chroma_minus8
        b.write_bits(0, 1); // qpprime_y_zero_transform_bypass_flag
        b.write_bits(0, 1); // seq_scaling_matrix_present_flag
    }
    b.write_ue(0); // log2_max_frame_num_minus4 (max_frame_num = 16)
    b.write_ue(0); // pic_order_cnt_type = 0
    b.write_ue(2); // log2_max_pic_order_cnt_lsb_minus4 (max_poc_lsb = 64)
    b.write_ue(1); // max_num_ref_frames = 1 (IPPP, no B-frames)
    b.write_bits(0, 1); // gaps_in_frame_num_value_allowed_flag
    b.write_ue(mb_w - 1);
    b.write_ue(mb_h - 1);
    b.write_bits(1, 1); // frame_mbs_only_flag
    b.write_bits(1, 1); // direct_8x8_inference_flag
    if crop_right > 0 || crop_bottom > 0 {
        b.write_bits(1, 1); // frame_cropping_flag
        b.write_ue(0);
        b.write_ue(crop_right);
        b.write_ue(0);
        b.write_ue(crop_bottom);
    } else {
        b.write_bits(0, 1);
    }
    // VUI parameters: BT.709 SDR limited range + timing + bitstream restriction (0 reorder frames).
    b.write_bits(1, 1); // vui_parameters_present_flag
    b.write_bits(0, 1); // aspect_ratio_info_present_flag
    b.write_bits(0, 1); // overscan_info_present_flag
    b.write_bits(1, 1); // video_signal_type_present_flag
    b.write_bits(5, 3); // video_format = unspecified
    b.write_bits(0, 1); // video_full_range_flag = limited (16-235)
    b.write_bits(1, 1); // colour_description_present_flag
    b.write_bits(1, 8); // colour_primaries = BT.709
    b.write_bits(1, 8); // transfer_characteristics = BT.709
    b.write_bits(1, 8); // matrix_coefficients = BT.709
    b.write_bits(0, 1); // chroma_loc_info_present_flag
    b.write_bits(1, 1); // timing_info_present_flag
    b.write_bits(fps_den, 32); // num_units_in_tick
    b.write_bits(fps_num.saturating_mul(2), 32); // time_scale
    b.write_bits(1, 1); // fixed_frame_rate_flag
    b.write_bits(0, 1); // nal_hrd_parameters_present_flag
    b.write_bits(0, 1); // vcl_hrd_parameters_present_flag
    b.write_bits(0, 1); // pic_struct_present_flag
    b.write_bits(1, 1); // bitstream_restriction_flag
    b.write_bits(1, 1); // motion_vectors_over_pic_boundaries_flag
    b.write_ue(0); // max_bytes_per_pic_denom
    b.write_ue(0); // max_bits_per_mb_denom
    b.write_ue(11); // log2_max_mv_length_horizontal
    b.write_ue(11); // log2_max_mv_length_vertical
    b.write_ue(0); // max_num_reorder_frames = 0
    b.write_ue(1); // max_dec_frame_buffering = 1
    b.write_bits(1, 1); // rbsp_stop_one_bit
    rbsp_to_annexb_nal(0x67, b.bytes())
}

/// Build a conformant H.264 PPS NAL matching our VA-API encoder configuration.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn build_h264_pps(cabac: bool, transform_8x8: bool) -> Vec<u8> {
    use flicks_container::bitstream::BitWriter;
    let mut b = BitWriter::new();
    b.write_ue(0); // pic_parameter_set_id
    b.write_ue(0); // seq_parameter_set_id
    b.write_bits(u32::from(cabac), 1); // entropy_coding_mode_flag
    b.write_bits(0, 1); // bottom_field_pic_order_in_frame_present_flag
    b.write_ue(0); // num_slice_groups_minus1
    b.write_ue(0); // num_ref_idx_l0_default_active_minus1
    b.write_ue(0); // num_ref_idx_l1_default_active_minus1
    b.write_bits(0, 1); // weighted_pred_flag
    b.write_bits(0, 2); // weighted_bipred_idc
    b.write_se(0); // pic_init_qp_minus26
    b.write_se(0); // pic_init_qs_minus26
    b.write_se(0); // chroma_qp_index_offset
    b.write_bits(1, 1); // deblocking_filter_control_present_flag
    b.write_bits(0, 1); // constrained_intra_pred_flag
    b.write_bits(0, 1); // redundant_pic_cnt_present_flag
    if transform_8x8 {
        b.write_bits(1, 1); // transform_8x8_mode_flag
        b.write_bits(0, 1); // pic_scaling_matrix_present_flag
        b.write_se(0); // second_chroma_qp_index_offset
    }
    b.write_bits(1, 1); // rbsp_stop_one_bit
    rbsp_to_annexb_nal(0x68, b.bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Codec, config::StreamInfo};

    #[test]
    fn annexb_and_built_sps_pps_roundtrip_through_stream_info() {
        let sps = build_h264_sps(100, 0, 42, 160, 122, 24, 1);
        let pps = build_h264_pps(true, true);
        let mut au = Vec::new();
        au.extend_from_slice(&sps);
        au.extend_from_slice(&pps);
        au.extend_from_slice(&[0, 0, 0, 1, 0x09, 0x10]); // AUD (stripped)
        au.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00, 0x00]); // IDR
        let (avcc, data, idr) = annexb_to_avcc(&au).unwrap();
        assert!(idr);
        let avcc = avcc.unwrap();
        assert_eq!(avcc.get(1..4), Some([0x64, 0, 0x2a].as_slice()));
        let info = StreamInfo::parse(Codec::H264, &avcc).unwrap();
        assert_eq!((info.frame.crop.2, info.frame.crop.3), (160, 122));
        assert_eq!((info.frame.color.primaries, info.frame.color.transfer, info.frame.color.matrix), (1, 1, 1));
        assert!(!info.frame.color.full_range);
        assert_eq!(info.reorder, 0);
        // Only the 3-byte IDR NAL (trailing zeros trimmed) remains, with 4-byte length prefix.
        assert_eq!(data, [0, 0, 0, 3, 0x65, 0x88, 0x84]);
        let mut hdr = sps.clone();
        hdr.extend_from_slice(&pps);
        assert_eq!(sequence_header_to_avcc(&hdr).unwrap().as_deref(), Some(avcc.as_slice()));
        assert_eq!(frame_rate_rational(41_708), (24_000, 1001));
        assert_eq!(frame_rate_rational(41_667), (24, 1));
        assert_eq!(frame_rate_rational(40_000), (25, 1));
        assert_eq!(frame_rate_rational(16_667), (60, 1));
    }
}
