use super::{Packet, TS, Tier, Track, Work, invalid};
use flicks_container::isobmff::{AvcConfig, CodecConfig, ColorInfo, SampleEntry, TrackConfig, WriteSample, cmaf};
#[cfg(target_os = "macos")]
use flicks_platform::Frame;
use flicks_platform::{Codec, Decoder, H264Encoder};
use std::io;

fn format(track: &Track) -> io::Result<(Codec, Vec<u8>)> {
    Ok(match &track.config.entry.codec {
        CodecConfig::Avc(c) => (Codec::H264, c.to_bytes()),
        CodecConfig::Hevc(c) => (Codec::Hevc, c.to_bytes()),
        _ => return Err(invalid("unsupported video source")),
    })
}

pub(super) fn supported(track: &Track) -> bool {
    flicks_platform::h264_encoder_available()
        && format(track).is_ok_and(|(c, p)| {
            Decoder::transcode_format(c, &p).is_ok_and(|f| {
                track
                    .config
                    .entry
                    .video
                    .as_ref()
                    .is_some_and(|v| (u32::from(v.width), u32::from(v.height)) == (f.crop.2, f.crop.3))
            })
        })
}

/// Decode, scale/tone-map to SDR BT.709, and encode one bounded CMAF H.264 segment.
/// On macOS, uses VideoToolbox zero-copy IOSurface transfer; on Windows/Linux, decodes
/// with Flicks' software H.264/HEVC decoders and encodes NV12 via Media Foundation / VA-API.
pub(super) fn segment(
    track: &Track,
    tier: Tier,
    packets: &[Packet],
    seq: u32,
    cut: std::ops::Range<u64>,
    delay_us: u64,
    work: &Work,
) -> io::Result<(Vec<u8>, Vec<u8>)> {
    if packets.len() > 2065 {
        return Err(invalid("video segment frame limit"));
    }
    let (codec, config) = format(track)?;
    let frame_us = u32::try_from(u64::from(track.duration) * u64::from(TS) / u64::from(track.config.timescale))
        .map_err(invalid)?;
    let mut encoder = H264Encoder::new(tier.width, tier.height, tier.bitrate, frame_us).map_err(invalid)?;
    let range = (cut.start as i64 * 1000)..(cut.end as i64 * 1000);
    let mut source_pts = Vec::new();
    let mut encoder_pts: Option<i64> = None;

    #[cfg(target_os = "macos")]
    {
        let mut decoder = Decoder::for_transcode(codec, &config, track.source_color()).map_err(invalid)?;
        let mut encode = |frame: Frame| -> io::Result<()> {
            work.check()?;
            if range.contains(&frame.pts) {
                // MP4 can timestamp two pictures at the same instant (the real episode
                // does). VT requires strictly increasing submission times. Separate its
                // decode ticks by 1 µs and restore the *exact* source PTS with trun ctts.
                let stamp = frame.pts.max(encoder_pts.map_or(frame.pts, |last| last.saturating_add(1)));
                encoder.encode(frame.pixel_buffer(), stamp, false).map_err(invalid)?;
                source_pts.push(frame.pts);
                encoder_pts = Some(stamp);
            }
            Ok(())
        };
        for p in packets {
            work.check()?;
            for f in decoder.decode(&p.data, p.pts_us).map_err(invalid)? {
                encode(f)?;
            }
        }
        work.check()?;
        for f in decoder.flush().map_err(invalid)? {
            encode(f)?;
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let dst_w = usize::from(tier.width);
        let dst_h = usize::from(tier.height);
        let mut y_buf = vec![16u8; dst_w * dst_h];
        let mut uv_buf = vec![128u8; dst_w * (dst_h / 2)];
        let container_color = track.source_color();
        match codec {
            Codec::H264 => {
                let mut decoder = flicks_h264::Decoder::from_avcc(&config).map_err(invalid)?;
                let mut submit = |p: flicks_h264::Picture| -> io::Result<()> {
                    work.check()?;
                    if !range.contains(&p.pts) {
                        return Ok(());
                    }
                    let color = effective_color(
                        p.color.full_range,
                        p.color.primaries,
                        p.color.transfer,
                        p.color.matrix,
                        container_color,
                    );
                    scale_to_bt709_nv12(
                        [p.width, p.height],
                        8,
                        [p.y_stride, p.uv_stride],
                        color,
                        &PlaneView::U8(&p.y, &p.u, &p.v),
                        [dst_w, dst_h],
                        &mut y_buf,
                        &mut uv_buf,
                    )?;
                    let stamp = p.pts.max(encoder_pts.map_or(p.pts, |last| last.saturating_add(1)));
                    encoder.encode_nv12(&y_buf, &uv_buf, stamp, false).map_err(invalid)?;
                    source_pts.push(p.pts);
                    encoder_pts = Some(stamp);
                    Ok(())
                };
                for pkt in packets {
                    work.check()?;
                    for pic in decoder.decode(&pkt.data, pkt.pts_us).map_err(invalid)? {
                        submit(pic)?;
                    }
                }
                work.check()?;
                for pic in decoder.flush() {
                    submit(pic)?;
                }
                if let Some(err) = decoder.take_error() {
                    return Err(invalid(err));
                }
            }
            Codec::Hevc => {
                let mut decoder = flicks_hevc::Decoder::from_hvcc(&config).map_err(invalid)?;
                let mut submit = |p: flicks_hevc::Picture| -> io::Result<()> {
                    work.check()?;
                    if !range.contains(&p.pts) {
                        return Ok(());
                    }
                    let color = effective_color(
                        p.color.full_range,
                        p.color.primaries,
                        p.color.transfer,
                        p.color.matrix,
                        container_color,
                    );
                    let view = match (&p.y, &p.u, &p.v) {
                        (flicks_hevc::Plane::U8(y), flicks_hevc::Plane::U8(u), flicks_hevc::Plane::U8(v)) => {
                            PlaneView::U8(y, u, v)
                        }
                        _ => PlaneView::Hevc(&p.y, &p.u, &p.v),
                    };
                    scale_to_bt709_nv12(
                        [p.width, p.height],
                        p.bit_depth,
                        [p.y_stride, p.uv_stride],
                        color,
                        &view,
                        [dst_w, dst_h],
                        &mut y_buf,
                        &mut uv_buf,
                    )?;
                    let stamp = p.pts.max(encoder_pts.map_or(p.pts, |last| last.saturating_add(1)));
                    encoder.encode_nv12(&y_buf, &uv_buf, stamp, false).map_err(invalid)?;
                    source_pts.push(p.pts);
                    encoder_pts = Some(stamp);
                    Ok(())
                };
                for pkt in packets {
                    work.check()?;
                    for pic in decoder.decode(&pkt.data, pkt.pts_us).map_err(invalid)? {
                        submit(pic)?;
                    }
                }
                work.check()?;
                for pic in decoder.flush() {
                    submit(pic)?;
                }
                if let Some(err) = decoder.take_error() {
                    return Err(invalid(err));
                }
            }
        }
    }

    work.check()?;
    let out = encoder.finish().map_err(invalid)?;
    let avcc = AvcConfig::parse(&out.avcc).map_err(invalid)?;
    let mut entry = SampleEntry::avc(avcc, tier.width, tier.height);
    if let Some(v) = &mut entry.video {
        v.color = Some(ColorInfo::Nclx { primaries: 1, transfer: 1, matrix: 1, full_range: false });
    }
    let init = cmaf::write_init_segment(&[TrackConfig::new(entry, TS)]).map_err(invalid)?;
    let first = out.samples.first().ok_or_else(|| invalid("empty encoded segment"))?;
    let base = u64::try_from(first.pts_us)
        .map_err(invalid)?
        .checked_add(delay_us)
        .ok_or_else(|| invalid("presentation time overflow"))?;
    let mut samples = Vec::with_capacity(out.samples.len());
    for (i, s) in out.samples.iter().enumerate() {
        work.check()?;
        let pts = *source_pts.get(i).ok_or_else(|| invalid("unexpected encoded picture"))?;
        let composition_offset = i32::try_from(i128::from(pts) - i128::from(s.pts_us)).map_err(invalid)?;
        // No B-frames in this rendition. Preserve each source presentation instant,
        // including container VFR and Matroska's rounded millisecond timestamps.
        let duration = if let Some(next) = out.samples.get(i + 1) {
            u32::try_from(i128::from(next.pts_us) - i128::from(s.pts_us)).map_err(invalid)?
        } else {
            let packet = packets
                .iter()
                .rev()
                .find(|p| p.pts_us == pts)
                .ok_or_else(|| invalid("unexpected encoder timestamp"))?;
            let nominal = u64::from(packet.duration) * u64::from(TS) / u64::from(track.config.timescale);
            u32::try_from((i128::from(nominal) + i128::from(composition_offset)).max(1)).map_err(invalid)?
        };
        samples.push(WriteSample { data: &s.data, duration, composition_offset, is_sync: s.idr });
    }
    Ok((init, cmaf::write_media_segment(seq, base, &samples).map_err(invalid)?))
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy)]
struct SourceColor {
    full_range: bool,
    primaries: u8,
    transfer: u8,
    matrix: u8,
}

#[cfg(not(target_os = "macos"))]
fn effective_color(
    full_range: bool,
    primaries: u8,
    transfer: u8,
    matrix: u8,
    container: Option<&ColorInfo>,
) -> SourceColor {
    let mut c = SourceColor { full_range, primaries, transfer, matrix };
    if let Some(ColorInfo::Nclx { primaries, transfer, matrix, .. } | ColorInfo::Nclc { primaries, transfer, matrix }) =
        container
    {
        if *primaries != 2
            && let Ok(v) = u8::try_from(*primaries)
        {
            c.primaries = v;
        }
        if *transfer != 2
            && let Ok(v) = u8::try_from(*transfer)
        {
            c.transfer = v;
        }
        if *matrix != 2
            && let Ok(v) = u8::try_from(*matrix)
        {
            c.matrix = v;
        }
        if let Some(ColorInfo::Nclx { full_range, .. }) = container {
            c.full_range = *full_range;
        }
    }
    c
}

#[cfg(not(target_os = "macos"))]
enum PlaneView<'a> {
    U8(&'a [u8], &'a [u8], &'a [u8]),
    Hevc(&'a flicks_hevc::Plane, &'a flicks_hevc::Plane, &'a flicks_hevc::Plane),
}

#[cfg(not(target_os = "macos"))]
impl PlaneView<'_> {
    fn sample(&self, plane: usize, idx: usize) -> Option<u16> {
        match self {
            Self::U8(y, u, v) => [y, u, v].get(plane)?.get(idx).copied().map(u16::from),
            Self::Hevc(y, u, v) => {
                let p = [y, u, v].get(plane).copied()?;
                (idx < p.len()).then(|| p.get(idx))
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
fn scale_to_bt709_nv12(
    src_size: [u32; 2],
    bits: u32,
    strides: [usize; 2],
    color: SourceColor,
    planes: &PlaneView<'_>,
    dst_size: [usize; 2],
    y_out: &mut [u8],
    uv_out: &mut [u8],
) -> io::Result<()> {
    let [sw, sh] = [src_size[0] as usize, src_size[1] as usize];
    let [dw, dh] = dst_size;
    if sw < 2 || sh < 2 || dw < 2 || dh < 2 || !(8..=10).contains(&bits) {
        return Err(invalid("transcode frame dimensions or bit depth"));
    }
    let y_need = sh.checked_mul(strides[0]).ok_or_else(|| invalid("luma stride overflow"))?;
    let uv_need = sh.div_ceil(2).checked_mul(strides[1]).ok_or_else(|| invalid("chroma stride overflow"))?;
    if planes.sample(0, y_need.saturating_sub(1)).is_none()
        || planes.sample(1, uv_need.saturating_sub(1)).is_none()
        || planes.sample(2, uv_need.saturating_sub(1)).is_none()
    {
        return Err(invalid("short decoded video plane"));
    }

    let direct_bt709_sdr = bits == 8
        && !color.full_range
        && !matches!(color.transfer, 16 | 18)
        && color.primaries != 9
        && matches!(color.matrix, 1 | 2);

    if direct_bt709_sdr && let PlaneView::U8(sy, su, sv) = *planes {
        scale_plane_u8_bilinear(sy, sw, sh, strides[0], y_out, dw, dh);
        scale_chroma_u8_nv12(su, sv, sw.div_ceil(2), sh.div_ceil(2), strides[1], uv_out, dw / 2, dh / 2);
        return Ok(());
    }

    // Color-managed / HDR -> BT.709 limited-range SDR conversion (matches crates/gpu/src/video.wgsl).
    let max_code = ((1u32 << bits) - 1) as f32;
    let scale_shift = (1u32 << (bits - 8)) as f32;
    let (y_off, y_span, c_off, c_span) = if color.full_range {
        (0.0, max_code, 128.0 * scale_shift, max_code)
    } else {
        (16.0 * scale_shift, 219.0 * scale_shift, 128.0 * scale_shift, 224.0 * scale_shift)
    };
    let (kr, kb) = match color.matrix {
        5 | 6 => (0.299f32, 0.114f32),
        9 | 10 => (0.2627f32, 0.0593f32),
        _ => (0.2126f32, 0.0722f32),
    };
    let kg = 1.0 - kr - kb;
    let (scw, sch) = (sw.div_ceil(2), sh.div_ceil(2));
    let mut cb_acc = vec![0.0f32; (dw / 2) * (dh / 2)];
    let mut cr_acc = vec![0.0f32; (dw / 2) * (dh / 2)];

    for dy in 0..dh {
        let sy_pos = ((dy as f32 + 0.5) * sh as f32 / dh as f32).clamp(0.5, sh as f32 - 0.5);
        let sy_i = (sy_pos - 0.5).floor() as usize;
        let scy_i = (sy_i / 2).min(sch - 1);
        for dx in 0..dw {
            let sx_pos = ((dx as f32 + 0.5) * sw as f32 / dw as f32).clamp(0.5, sw as f32 - 0.5);
            let sx_i = (sx_pos - 0.5).floor() as usize;
            let scx_i = (sx_i / 2).min(scw - 1);
            let y_val = (planes.sample(0, sy_i * strides[0] + sx_i).unwrap_or(0) as f32 - y_off) / y_span;
            let cb_val = (planes.sample(1, scy_i * strides[1] + scx_i).unwrap_or(0) as f32 - c_off) / c_span;
            let cr_val = (planes.sample(2, scy_i * strides[1] + scx_i).unwrap_or(0) as f32 - c_off) / c_span;
            let r = (y_val + 2.0 * (1.0 - kr) * cr_val).clamp(0.0, 1.0);
            let b = (y_val + 2.0 * (1.0 - kb) * cb_val).clamp(0.0, 1.0);
            let g = ((y_val - kr * r - kb * b) / kg).clamp(0.0, 1.0);
            let [ro, go, bo] = to_bt709_sdr([r, g, b], color);
            // BT.709 limited-range YCbCr: Y in [16, 235], Cb/Cr in [16, 240].
            let oy = 0.2126 * ro + 0.7152 * go + 0.0722 * bo;
            let ocb = (bo - oy) / 1.8556;
            let ocr = (ro - oy) / 1.5748;
            y_out[dy * dw + dx] = (16.0 + oy * 219.0).round().clamp(16.0, 235.0) as u8;
            let ci = (dy / 2) * (dw / 2) + (dx / 2);
            cb_acc[ci] += ocb;
            cr_acc[ci] += ocr;
        }
    }
    for dy in 0..(dh / 2) {
        for dx in 0..(dw / 2) {
            let ci = dy * (dw / 2) + dx;
            uv_out[dy * dw + dx * 2] = (128.0 + (cb_acc[ci] * 0.25) * 224.0).round().clamp(16.0, 240.0) as u8;
            uv_out[dy * dw + dx * 2 + 1] = (128.0 + (cr_acc[ci] * 0.25) * 224.0).round().clamp(16.0, 240.0) as u8;
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn bilinear_axis_lut(src_len: usize, dst_len: usize) -> Vec<(usize, usize, u32)> {
    (0..dst_len)
        .map(|d| {
            let pos = (((d as f64 + 0.5) * src_len as f64 / dst_len as f64) - 0.5).clamp(0.0, (src_len - 1) as f64);
            let i0 = pos as usize;
            let i1 = (i0 + 1).min(src_len - 1);
            let w = ((pos - i0 as f64) * 256.0).round() as u32;
            (i0, i1, w.min(256))
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn scale_plane_u8_bilinear(src: &[u8], sw: usize, sh: usize, stride: usize, dst: &mut [u8], dw: usize, dh: usize) {
    let x_lut = bilinear_axis_lut(sw, dw);
    let y_lut = bilinear_axis_lut(sh, dh);
    for (out_line, &(y0, y1, wy)) in dst.chunks_exact_mut(dw).zip(&y_lut) {
        let r0 = &src[y0 * stride..y0 * stride + sw];
        let r1 = &src[y1 * stride..y1 * stride + sw];
        let iwy = 256 - wy;
        for (px, &(x0, x1, wx)) in out_line.iter_mut().zip(&x_lut) {
            let iwx = 256 - wx;
            let top = u32::from(r0[x0]) * iwx + u32::from(r0[x1]) * wx;
            let bot = u32::from(r1[x0]) * iwx + u32::from(r1[x1]) * wx;
            *px = ((top * iwy + bot * wy + 32_768) >> 16).clamp(16, 235) as u8;
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
fn scale_chroma_u8_nv12(
    su: &[u8],
    sv: &[u8],
    scw: usize,
    sch: usize,
    stride: usize,
    uv_out: &mut [u8],
    dcw: usize,
    dch: usize,
) {
    let x_lut = bilinear_axis_lut(scw, dcw);
    let y_lut = bilinear_axis_lut(sch, dch);
    for (out_line, &(y0, y1, wy)) in uv_out.chunks_exact_mut(dcw * 2).zip(&y_lut) {
        let u0 = &su[y0 * stride..y0 * stride + scw];
        let u1 = &su[y1 * stride..y1 * stride + scw];
        let v0 = &sv[y0 * stride..y0 * stride + scw];
        let v1 = &sv[y1 * stride..y1 * stride + scw];
        let iwy = 256 - wy;
        for (pair, &(x0, x1, wx)) in out_line.as_chunks_mut::<2>().0.iter_mut().zip(&x_lut) {
            let iwx = 256 - wx;
            let ut = u32::from(u0[x0]) * iwx + u32::from(u0[x1]) * wx;
            let ub = u32::from(u1[x0]) * iwx + u32::from(u1[x1]) * wx;
            let vt = u32::from(v0[x0]) * iwx + u32::from(v0[x1]) * wx;
            let vb = u32::from(v1[x0]) * iwx + u32::from(v1[x1]) * wx;
            pair[0] = ((ut * iwy + ub * wy + 32_768) >> 16).clamp(16, 240) as u8;
            pair[1] = ((vt * iwy + vb * wy + 32_768) >> 16).clamp(16, 240) as u8;
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn pq(e: f32) -> f32 {
    let p = f64::from(e.max(0.0)).powf(1.0 / 78.84375);
    (((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)) as f32
}

#[cfg(not(target_os = "macos"))]
fn pq_inv(y: f32) -> f32 {
    let p = f64::from(y.clamp(0.0, 1.0)).powf(0.1593017578125);
    (((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p)).powf(78.84375)) as f32
}

#[cfg(not(target_os = "macos"))]
fn eetf(nits: f32, peak: f32) -> f32 {
    let d = 203.0f32;
    if d >= peak || nits <= 0.0 {
        return nits.clamp(0.0, peak.max(d));
    }
    let smax = pq_inv(peak / 10_000.0);
    let e1 = (pq_inv(nits / 10_000.0) / smax).min(1.0);
    let max_lum = pq_inv(d / 10_000.0) / smax;
    let ks = 1.5 * max_lum - 0.5;
    let e2 = if e1 >= ks {
        let t = (e1 - ks) / (1.0 - ks);
        let t2 = t * t;
        let t3 = t2 * t;
        (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum
    } else {
        e1
    };
    pq(e2 * smax) * 10_000.0
}

#[cfg(not(target_os = "macos"))]
fn to_bt709_sdr(rgb: [f32; 3], color: SourceColor) -> [f32; 3] {
    let mut c = match color.transfer {
        16 => rgb.map(|v| pq(v) * (10_000.0 / 203.0)),
        18 => {
            let lin = rgb.map(|e| {
                if e <= 0.5 {
                    e * e / 3.0
                } else {
                    ((e - 0.559_910_7) / 0.178_832_77).exp() / 12.0 + 0.284_668_92 / 12.0
                }
            });
            let w = if color.primaries == 9 { [0.2627, 0.6780, 0.0593] } else { [0.2126, 0.7152, 0.0722] };
            let y = (w[0] * lin[0] + w[1] * lin[1] + w[2] * lin[2]).max(0.0);
            let scale = (1000.0 / 203.0) * y.powf(0.2);
            lin.map(|v| v * scale)
        }
        13 => rgb.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }),
        _ => rgb.map(|v| v.powf(2.4)),
    };
    if color.primaries == 9 {
        let [r, g, b] = c;
        c = [
            1.660_491 * r - 0.587_641 * g - 0.072_85 * b,
            -0.124_55 * r + 1.132_9 * g - 0.008_349 * b,
            -0.018_151 * r - 0.100_579 * g + 1.118_73 * b,
        ];
    }
    if matches!(color.transfer, 16 | 18) {
        let m = c[0].max(c[1]).max(c[2]);
        if m > 0.0 {
            let nits = m * 203.0;
            let peak = 1000.0f32;
            let factor = if nits >= peak {
                1.0 / m
            } else if nits > 1e-6 {
                eetf(nits, peak) / nits
            } else {
                1.0
            };
            c = c.map(|v| v * factor);
        }
    }
    let mn = c[0].min(c[1]).min(c[2]);
    if mn < 0.0 {
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        c = if y <= 0.0 {
            [0.0; 3]
        } else {
            let s = y / (y - mn);
            c.map(|v| (y + (v - y) * s).max(0.0))
        };
    }
    // BT.709 OETF
    c.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v < 0.018 { 4.5 * v } else { 1.099 * v.powf(0.45) - 0.099 }
    })
}
