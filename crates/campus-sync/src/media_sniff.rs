#[derive(Debug, Default)]
pub(super) struct ImageInfo {
    pub(super) mime: Option<&'static str>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
}

/// Lightweight magic-byte & dimension sniffer for PNG, GIF, JPEG, WebP, and AVIF.
pub(super) fn sniff_image_info(data: &[u8]) -> ImageInfo {
    // PNG: 8-byte signature + IHDR chunk (width @ 16..20, height @ 20..24)
    if data.len() >= 24 && &data[0..8] == b"\x89PNG\r\n\x1a\n" && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        return ImageInfo {
            mime: Some("image/png"),
            width: (w > 0).then_some(w),
            height: (h > 0).then_some(h),
        };
    }

    // GIF: "GIF87a" or "GIF89a", little-endian u16 width @ 6..8, height @ 8..10
    if data.len() >= 10 && (&data[0..6] == b"GIF87a" || &data[0..6] == b"GIF89a") {
        let w = u32::from(u16::from_le_bytes([data[6], data[7]]));
        let h = u32::from(u16::from_le_bytes([data[8], data[9]]));
        return ImageInfo {
            mime: Some("image/gif"),
            width: (w > 0).then_some(w),
            height: (h > 0).then_some(h),
        };
    }

    // WebP: "RIFF" <4> "WEBP"
    if data.len() >= 30 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        let (width, height) = parse_webp_dimensions(data);
        return ImageInfo {
            mime: Some("image/webp"),
            width,
            height,
        };
    }

    // AVIF: ISOBMFF "ftyp" box whose major or compatible brand is "avif" or "avis"
    if is_avif_ftyp(data) {
        let (width, height) = parse_avif_dimensions(data);
        return ImageInfo {
            mime: Some("image/avif"),
            width,
            height,
        };
    }

    // JPEG: starts with 0xFF 0xD8
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let (width, height) = parse_jpeg_dimensions(data);
        return ImageInfo {
            mime: Some("image/jpeg"),
            width,
            height,
        };
    }

    ImageInfo::default()
}

fn is_avif_ftyp(data: &[u8]) -> bool {
    if data.len() < 16 || &data[4..8] != b"ftyp" {
        return false;
    }
    let ftyp_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if ftyp_size < 16 {
        return false;
    }
    let end = ftyp_size.min(data.len());
    let major = &data[8..12];
    if major == b"avif" || major == b"avis" {
        return true;
    }
    data[16..end]
        .as_chunks::<4>()
        .0
        .iter()
        .any(|brand| brand == b"avif" || brand == b"avis")
}

fn iter_isobmff_boxes(mut buf: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        if buf.len() < 8 {
            return None;
        }
        let raw_size = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let box_type = [buf[4], buf[5], buf[6], buf[7]];
        let (hdr_len, total_len) = match raw_size {
            0 => (8usize, buf.len()),
            1 => {
                if buf.len() < 16 {
                    return None;
                }
                let ext = u64::from_be_bytes([
                    buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
                ]);
                let total = usize::try_from(ext).ok()?;
                (16usize, total)
            }
            n => (8usize, n),
        };
        if total_len < hdr_len || total_len > buf.len() {
            return None;
        }
        let payload = &buf[hdr_len..total_len];
        buf = &buf[total_len..];
        Some((box_type, payload))
    })
}

fn parse_avif_dimensions(data: &[u8]) -> (Option<u32>, Option<u32>) {
    for (top_type, top_payload) in iter_isobmff_boxes(data) {
        if &top_type != b"meta" || top_payload.len() < 4 {
            continue;
        }
        // `meta` is an ISOBMFF FullBox (4-byte version + flags before child boxes).
        for (meta_child, meta_payload) in iter_isobmff_boxes(&top_payload[4..]) {
            if &meta_child != b"iprp" {
                continue;
            }
            for (iprp_child, iprp_payload) in iter_isobmff_boxes(meta_payload) {
                if &iprp_child != b"ipco" {
                    continue;
                }
                for (ipco_child, ipco_payload) in iter_isobmff_boxes(iprp_payload) {
                    if &ipco_child == b"ispe" && ipco_payload.len() >= 12 {
                        let w = u32::from_be_bytes([
                            ipco_payload[4],
                            ipco_payload[5],
                            ipco_payload[6],
                            ipco_payload[7],
                        ]);
                        let h = u32::from_be_bytes([
                            ipco_payload[8],
                            ipco_payload[9],
                            ipco_payload[10],
                            ipco_payload[11],
                        ]);
                        return ((w > 0).then_some(w), (h > 0).then_some(h));
                    }
                }
            }
        }
    }
    (None, None)
}

fn parse_jpeg_dimensions(data: &[u8]) -> (Option<u32>, Option<u32>) {
    let mut i = 2usize;
    while i + 3 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > data.len() {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes([data[i], data[i + 1]]));
        if seg_len < 2 || i + seg_len > data.len() {
            break;
        }
        // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u32::from(u16::from_be_bytes([data[i + 3], data[i + 4]]));
            let w = u32::from(u16::from_be_bytes([data[i + 5], data[i + 6]]));
            return ((w > 0).then_some(w), (h > 0).then_some(h));
        }
        i += seg_len;
    }
    (None, None)
}

fn parse_webp_dimensions(data: &[u8]) -> (Option<u32>, Option<u32>) {
    match &data[12..16] {
        b"VP8X" if data.len() >= 30 => {
            let w = 1
                + (u32::from(data[24]) | (u32::from(data[25]) << 8) | (u32::from(data[26]) << 16));
            let h = 1
                + (u32::from(data[27]) | (u32::from(data[28]) << 8) | (u32::from(data[29]) << 16));
            (Some(w), Some(h))
        }
        b"VP8 " if data.len() >= 30 && &data[23..26] == b"\x9d\x01\x2a" => {
            let w = u32::from(u16::from_le_bytes([data[26], data[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([data[28], data[29]]) & 0x3FFF);
            ((w > 0).then_some(w), (h > 0).then_some(h))
        }
        b"VP8L" if data.len() >= 25 && data[20] == 0x2F => {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            (Some(w), Some(h))
        }
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x03, 0x08, 0x02, 0x00, 0x00, 0x00,
    ];

    fn make_box(box_type: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&box_type);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn sniffs_png_and_gif_dimensions() {
        let info = sniff_image_info(SAMPLE_PNG);
        assert_eq!(info.mime, Some("image/png"));
        assert_eq!(info.width, Some(2));
        assert_eq!(info.height, Some(3));

        let gif = b"GIF89a\x20\x01\xf0\x00";
        let ginfo = sniff_image_info(gif);
        assert_eq!(ginfo.mime, Some("image/gif"));
        assert_eq!(ginfo.width, Some(288));
        assert_eq!(ginfo.height, Some(240));
    }

    #[test]
    fn sniffs_avif_ftyp_and_ispe_dimensions() {
        let mut ftyp_payload = Vec::new();
        ftyp_payload.extend_from_slice(b"avif");
        ftyp_payload.extend_from_slice(&0u32.to_be_bytes());
        ftyp_payload.extend_from_slice(b"mif1");
        let ftyp = make_box(*b"ftyp", &ftyp_payload);

        let mut ispe_payload = vec![0u8; 4];
        ispe_payload.extend_from_slice(&320u32.to_be_bytes());
        ispe_payload.extend_from_slice(&180u32.to_be_bytes());
        let ispe = make_box(*b"ispe", &ispe_payload);
        let ipco = make_box(*b"ipco", &ispe);
        let iprp = make_box(*b"iprp", &ipco);
        let mut meta_payload = vec![0u8; 4];
        meta_payload.extend_from_slice(&iprp);
        let meta = make_box(*b"meta", &meta_payload);

        let mut avif = Vec::new();
        avif.extend_from_slice(&ftyp);
        avif.extend_from_slice(&meta);

        let info = sniff_image_info(&avif);
        assert_eq!(info.mime, Some("image/avif"));
        assert_eq!(info.width, Some(320));
        assert_eq!(info.height, Some(180));
    }

    #[test]
    fn ignores_non_avif_mp4_ftyp() {
        let mut mp4_payload = Vec::new();
        mp4_payload.extend_from_slice(b"isom");
        mp4_payload.extend_from_slice(&0u32.to_be_bytes());
        mp4_payload.extend_from_slice(b"mp41");
        let mp4 = make_box(*b"ftyp", &mp4_payload);

        let info = sniff_image_info(&mp4);
        assert_eq!(info.mime, None);
    }
}
