//! GPU sizes of textures as Unity stores them in an Android build.
//!
//! Sizes are exact for block formats: every mip level is a whole number of
//! blocks. They are the bytes before the asset bundle's own compression, which
//! is why `budget` calibrates them against a real build.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub name: &'static str,
    pub block_w: u32,
    pub block_h: u32,
    pub block_bytes: u32,
}

impl Format {
    #[must_use]
    pub fn bits_per_pixel(&self) -> f64 {
        f64::from(self.block_bytes * 8) / f64::from(self.block_w * self.block_h)
    }

    /// Look a format up by the name Unity's `TextureImporterFormat` uses.
    ///
    /// # Errors
    /// When the name is not a format questport knows.
    pub fn parse(name: &str) -> Result<Format, UnknownFormat> {
        FORMATS
            .iter()
            .find(|f| f.name == name)
            .copied()
            .ok_or_else(|| UnknownFormat(name.to_owned()))
    }

    /// # Panics
    /// When questport has no ASTC format with that block size.
    #[must_use]
    pub fn astc(block: u32) -> Format {
        Format::parse(&format!("ASTC_{block}x{block}")).expect("ASTC block size questport offers")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownFormat(pub String);

impl fmt::Display for UnknownFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown texture format {:?}", self.0)
    }
}

impl std::error::Error for UnknownFormat {}

const fn block(name: &'static str, w: u32, h: u32, bytes: u32) -> Format {
    Format { name, block_w: w, block_h: h, block_bytes: bytes }
}

pub const FORMATS: &[Format] = &[
    block("ASTC_4x4", 4, 4, 16),
    block("ASTC_5x5", 5, 5, 16),
    block("ASTC_6x6", 6, 6, 16),
    block("ASTC_8x8", 8, 8, 16),
    block("ASTC_10x10", 10, 10, 16),
    block("ASTC_12x12", 12, 12, 16),
    block("ETC2_RGB", 4, 4, 8),
    block("ETC2_RGBA8", 4, 4, 16),
    block("DXT1", 4, 4, 8),
    block("DXT5", 4, 4, 16),
    block("BC7", 4, 4, 16),
    block("RGB24", 1, 1, 3),
    block("RGBA32", 1, 1, 4),
    block("RGBAHalf", 1, 1, 8),
];

/// Apply Unity's Max Size import setting: halve until the longer side fits.
///
/// # Panics
/// When a side is zero.
#[must_use]
pub fn clamp_to_max_size(mut width: u32, mut height: u32, max_size: u32) -> (u32, u32) {
    assert!(width > 0 && height > 0, "texture size must be positive");
    while width.max(height) > max_size.max(1) {
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    (width, height)
}

#[must_use]
pub fn mip_count(width: u32, height: u32) -> u32 {
    u32::BITS - width.max(height).leading_zeros()
}

#[must_use]
pub fn level_bytes(width: u32, height: u32, format: Format) -> u64 {
    u64::from(width.div_ceil(format.block_w))
        * u64::from(height.div_ceil(format.block_h))
        * u64::from(format.block_bytes)
}

/// Bytes of one texture, including its mip chain when it has one.
///
/// # Panics
/// When a side is zero.
#[must_use]
pub fn texture_bytes(width: u32, height: u32, format: Format, mipmaps: bool) -> u64 {
    assert!(width > 0 && height > 0, "texture size must be positive");
    if !mipmaps {
        return level_bytes(width, height, format);
    }
    (0..mip_count(width, height))
        .map(|level| level_bytes((width >> level).max(1), (height >> level).max(1), format))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> Format {
        Format::parse(name).unwrap()
    }

    #[test]
    fn bits_per_pixel() {
        for (name, bpp) in [
            ("ASTC_4x4", 8.0),
            ("ASTC_6x6", 128.0 / 36.0),
            ("ASTC_8x8", 2.0),
            ("ASTC_12x12", 128.0 / 144.0),
            ("ETC2_RGB", 4.0),
            ("ETC2_RGBA8", 8.0),
            ("RGBA32", 32.0),
        ] {
            assert!((f(name).bits_per_pixel() - bpp).abs() < 1e-9, "{name}");
        }
    }

    #[test]
    fn unknown_format() {
        let err = Format::parse("ASTC_7x7").unwrap_err();
        assert!(err.to_string().contains("ASTC_7x7"));
    }

    #[test]
    fn level_sizes() {
        for (w, h, name, want) in [
            (1024, 1024, "ASTC_4x4", 1024 * 1024),
            (1024, 1024, "ASTC_8x8", 128 * 128 * 16),
            // 1024 / 6 is not whole: partial blocks still cost a full block.
            (1024, 1024, "ASTC_6x6", 171 * 171 * 16),
            (1, 1, "ASTC_12x12", 16),
            (3, 5, "RGB24", 45),
        ] {
            assert_eq!(level_bytes(w, h, f(name)), want, "{w}x{h} {name}");
        }
    }

    #[test]
    fn mip_counts() {
        for (w, h, want) in [(1, 1, 1), (2, 2, 2), (1024, 1024, 11), (2048, 512, 12), (1000, 3, 10)]
        {
            assert_eq!(mip_count(w, h), want, "{w}x{h}");
        }
    }

    #[test]
    fn mip_chain_of_uncompressed_texture_is_about_a_third_more() {
        let rgba = f("RGBA32");
        let base = texture_bytes(1024, 1024, rgba, false);
        let full = texture_bytes(1024, 1024, rgba, true);
        assert_eq!(full, (0..11).map(|i| 4 * (1024u64 >> i).pow(2)).sum::<u64>());
        assert!((full as f64 / base as f64 - 4.0 / 3.0).abs() < 1e-3);
    }

    #[test]
    fn mip_chain_of_block_texture_counts_tail_blocks() {
        // 64, 32, 16, 8 each need whole blocks; 4, 2, 1 each still cost one block.
        let want = (8 * 8 + 4 * 4 + 2 * 2 + 1 + 1 + 1 + 1) * 16;
        assert_eq!(texture_bytes(64, 64, f("ASTC_8x8"), true), want);
    }

    #[test]
    fn max_size_clamp() {
        for (w, h, max, want) in [
            (2048, 2048, 1024, (1024, 1024)),
            (4096, 1024, 1024, (1024, 256)),
            (512, 512, 2048, (512, 512)),
            (2048, 1, 256, (256, 1)),
        ] {
            assert_eq!(clamp_to_max_size(w, h, max), want);
        }
    }

    #[test]
    #[should_panic(expected = "positive")]
    fn zero_size_panics() {
        let _ = texture_bytes(0, 4, f("RGBA32"), true);
    }
}
