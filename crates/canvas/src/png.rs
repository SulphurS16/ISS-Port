//! A picture as a PNG file.

fn crc(parts: [&[u8]; 2]) -> u32 {
    let mut c = !0u32;
    for b in parts.into_iter().flatten() {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Red, green, blue and alpha a pixel, `w` of them in a row.
pub fn png(w: usize, px: &[u8]) -> Vec<u8> {
    let mut rows = Vec::with_capacity(px.len() + px.len() / w / 4);
    for r in px.chunks(w * 4) {
        rows.push(0);
        rows.extend_from_slice(r);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |kind: &[u8; 4], d: &[u8]| {
        out.extend((d.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(d);
        out.extend(crc([kind, d]).to_be_bytes());
    };
    let head = [&(w as u32).to_be_bytes()[..], &((px.len() / w / 4) as u32).to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    part(b"IHDR", &head);
    part(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6));
    part(b"IEND", &[]);
    out
}
