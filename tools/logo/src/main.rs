//! Draws docs/assets/logo.png: a VR visor in one colour, shaded only by
//! ordered dither. The dots grow coarser from left to right, the same image
//! at fewer bytes, which is what questport measures.
//!
//! Run: cargo run -p logo -- docs/assets/logo.png

use std::fs::File;
use std::io::BufWriter;

const W: usize = 200;
const H: usize = 104;
const SCALE: usize = 4;
const INK: [u8; 3] = [124, 77, 255];

const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// Signed distance to the visor: a wide rounded box with a nose bridge cut
/// out of the bottom edge. Negative inside.
fn visor(x: f64, y: f64) -> f64 {
    let (cx, cy) = (W as f64 / 2.0, H as f64 / 2.0);
    let (hw, hh, r) = (88.0, 40.0, 26.0);
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let body = outside + qx.max(qy).min(0.0) - r;
    let nose = (x - cx).hypot(y - (cy + hh + 6.0)) - 22.0;
    body.max(-nose)
}

/// How much ink a point gets: lit from the top, denser toward the bottom.
fn tone(y: f64) -> f64 {
    let v = y / H as f64;
    (0.08 + 0.62 * v * v).clamp(0.0, 1.0)
}

/// Dot size per column band: 1, 2, then 4 pixels, left to right.
fn cell(x: usize) -> usize {
    match x * 3 / W {
        0 => 1,
        1 => 2,
        _ => 4,
    }
}

fn draw() -> Vec<bool> {
    let mut on = vec![false; W * H];
    for y in 0..H {
        for x in 0..W {
            let c = cell(x);
            // Sample the shape and tone once per cell, at its centre.
            let (bx, by) = (x / c * c, y / c * c);
            let (sx, sy) = (bx as f64 + c as f64 / 2.0, by as f64 + c as f64 / 2.0);
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let d = visor(px, py) - 0.35;
            if d > 0.0 {
                continue;
            }
            // A one-pixel outline at full resolution keeps the silhouette crisp
            // while the fill coarsens.
            if d > -1.0 {
                on[y * W + x] = true;
                continue;
            }
            if visor(sx, sy) > -2.0 {
                continue;
            }
            let threshold = (f64::from(BAYER8[(by / c) % 8][(bx / c) % 8]) + 0.5) / 64.0;
            on[y * W + x] = tone(sy) > threshold;
        }
    }
    on
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "docs/assets/logo.png".into());
    let on = draw();
    let (w, h) = (W * SCALE, H * SCALE);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            if on[(y / SCALE) * W + x / SCALE] {
                let i = (y * w + x) * 4;
                rgba[i..i + 3].copy_from_slice(&INK);
                rgba[i + 3] = 255;
            }
        }
    }
    let file = BufWriter::new(File::create(&out).expect("create the output file"));
    let mut enc = png::Encoder::new(file, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    let mut writer = enc.write_header().expect("write the PNG header");
    writer.write_image_data(&rgba).expect("write the PNG data");
}
