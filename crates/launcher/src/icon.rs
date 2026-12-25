//! The programs' picture: a flame's glow from which smoke rises in a bow, sparks beside it, on a dark round. Drawn here, nothing in it is the game's.

/// A number between 0 and 1 for a place, always the same.
fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) & 0xFFFF) as f32 / 65535.0
}
fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (soft(x - i), soft(y - j));
    let (i, j) = (i as i32, j as i32);
    let a = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * u;
    let b = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * u;
    a + (b - a) * v
}
fn clouds(x: f32, y: f32) -> f32 {
    (0..4).map(|k| { let s = (1 << k) as f32; noise(x * s + 17.0 * k as f32, y * s) / s }).sum::<f32>() / 1.875
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

const EMBER: [f32; 3] = [1.0, 0.42, 0.10];
const SPARK: [f32; 3] = [1.0, 0.74, 0.32];

/// 0xAARRGGBB a point, `n` wide and high.
pub fn picture(n: usize) -> Vec<u32> {
    let f = n as f32;
    let mut out = Vec::with_capacity(n * n);
    // Where the smoke goes: up from the glow, to the right, then back to the left; it widens.
    let way: Vec<[f32; 2]> = (0..=60).map(|k| { let t = k as f32 / 60.0; [0.47 + 0.155 * (t * 4.7 + 0.15).sin() * (0.35 + 0.65 * t), 0.80 - 0.62 * t] }).collect();
    let foot = way[0];
    let sparks: [[f32; 3]; 7] = [[0.33, 0.62, 0.016], [0.66, 0.70, 0.013], [0.29, 0.44, 0.011], [0.71, 0.50, 0.015], [0.38, 0.29, 0.009], [0.62, 0.86, 0.010], [0.30, 0.78, 0.012]];
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / f, (y as f32 + 0.5) / f);
            // A round, soft at its edge, with a thin rim of light.
            let r = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let a = ((0.485 - r) * f + 0.5).clamp(0.0, 1.0);
            let mut p = mix([0.050, 0.055, 0.068], [0.120, 0.122, 0.132], (1.0 - r * 1.6).max(0.0) * 0.8 + 0.12 * clouds(u * 3.0, v * 3.0));
            let rim = (1.0 - ((r - 0.455) / 0.016).powi(2)).max(0.0);
            (0..3).for_each(|i| p[i] += mix(EMBER, SPARK, 1.0 - v)[i] * rim * 0.80);
            // The smoke: the nearest place on its way.
            let (mut near, mut t) = (f32::MAX, 0.0f32);
            for (k, w) in way.windows(2).enumerate() {
                let (d, e) = ([w[1][0] - w[0][0], w[1][1] - w[0][1]], [u - w[0][0], v - w[0][1]]);
                let s = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
                let away = ((e[0] - d[0] * s).powi(2) + (e[1] - d[1] * s).powi(2)).sqrt();
                if away < near {
                    (near, t) = (away, (k as f32 + s) / 60.0);
                }
            }
            let wide = (0.030 + 0.115 * t) * (0.80 + 0.45 * clouds(u * 7.0 + 3.0, v * 7.0)) * (1.0 - 0.35 * (t - 0.75).max(0.0) * 4.0).max(0.2);
            let body = (1.0 - (near / wide).powi(2)).clamp(0.0, 1.0).powf(0.7);
            // (Lit from the glow below, light grey above, darker on its right.)
            let fire = (1.0 - t * 2.3).max(0.0).powi(2);
            let light = 0.86 + 0.22 * ((way[(t * 60.0) as usize][0] - u) / wide.max(0.01)).clamp(-1.0, 1.0);
            let colour = mix([0.80, 0.81, 0.84].map(|c| c * light), [1.0, 0.56, 0.18], fire);
            p = mix(p, colour, body * (0.94 - 0.30 * t));
            // The glow, and the sparks.
            let d = ((u - foot[0]).powi(2) + ((v - foot[1]) * 1.15).powi(2)).sqrt();
            let heart = (1.0 - d / 0.085).max(0.0).powf(0.6);
            let halo = (0.10 / (d + 0.10)).powi(3) * 0.95;
            (0..3).for_each(|i| p[i] += EMBER[i] * halo + mix(SPARK, [1.0; 3], 0.5)[i] * heart);
            for [sx, sy, sr] in sparks {
                let d = ((u - sx).powi(2) + (v - sy).powi(2)).sqrt();
                let much = (1.0 - (d / sr).powi(2)).max(0.0) + (sr / (d + sr)).powi(3) * 0.35;
                (0..3).for_each(|i| p[i] += mix(EMBER, SPARK, 0.6)[i] * much);
            }
            let q = p.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
            out.push(((a * 255.0 + 0.5) as u32) << 24 | q[0] << 16 | q[1] << 8 | q[2]);
        }
    }
    out
}
/// The same as red, green, blue and alpha.
pub fn bytes(n: usize) -> Vec<u8> {
    picture(n).iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
}
