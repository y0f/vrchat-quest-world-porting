//! The settings a port may choose for each texture, and what each one costs.
//!
//! The perceptual cost here is a prior: a guess from resolution and bits per
//! pixel, scaled by how sensitive each texture role is. Measured heatmaps at the
//! world's viewpoints replace it once renders exist; until then it ranks options
//! sensibly and is honest about being a model.

use crate::allocate::{Choice, Item};
use crate::manifest::{Manifest, Role, Texture};
use crate::texture::{Format, clamp_to_max_size, texture_bytes};

pub const MAX_SIZES: [u32; 5] = [2048, 1024, 512, 256, 128];

/// Above this size the PC reference itself is rarely seen at full detail in VRChat.
pub const REFERENCE_SIZE: u32 = 2048;

/// ASTC block sizes worth offering per role. Normal maps break up quickly at
/// large blocks; lightmaps hold smooth gradients that banding shows on.
#[must_use]
pub fn blocks(role: Role) -> &'static [u32] {
    match role {
        Role::Albedo | Role::Emission => &[4, 5, 6, 8, 10],
        Role::Detail => &[4, 6, 8, 10, 12],
        Role::Mask | Role::Other => &[4, 6, 8, 10],
        Role::Normal => &[4, 5, 6],
        Role::Lightmap => &[4, 5, 6, 8],
        Role::LightmapDir => &[4, 6, 8],
    }
}

/// How much a coarser block hurts each role, from 0 (not at all) to 1.
#[must_use]
pub fn block_sensitivity(role: Role) -> f64 {
    match role {
        Role::Albedo | Role::Other => 0.5,
        Role::Emission | Role::LightmapDir => 0.4,
        Role::Detail | Role::Mask => 0.3,
        Role::Normal => 1.0,
        Role::Lightmap => 0.7,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    pub max_size: u32,
    pub block: u32,
}

impl Setting {
    #[must_use]
    pub fn format(self) -> Format {
        Format::astc(self.block)
    }

    #[must_use]
    pub fn label(self) -> String {
        format!("{}/{}", self.max_size, self.format().name)
    }
}

/// Prior loss of one setting against the PC reference, from 0 to 1.
#[must_use]
pub fn distortion(t: &Texture, s: Setting) -> f64 {
    let (rw, rh) = clamp_to_max_size(t.width, t.height, REFERENCE_SIZE);
    let (w, h) = clamp_to_max_size(t.width, t.height, s.max_size);
    // Halving both sides loses half the detail a viewer can resolve, not three quarters.
    let keep_res = ((f64::from(w) * f64::from(h)) / (f64::from(rw) * f64::from(rh))).sqrt();
    let best = Format::astc(4).bits_per_pixel();
    let worst = Format::astc(12).bits_per_pixel();
    let block_loss = (best / s.format().bits_per_pixel()).log2() / (best / worst).log2();
    let keep_block = 1.0 - block_sensitivity(t.role) * block_loss;
    1.0 - keep_res * keep_block
}

/// Every setting worth offering for a texture: each distinct size times each block.
#[must_use]
pub fn settings_for(t: &Texture) -> Vec<Setting> {
    let mut sizes: Vec<(u32, (u32, u32))> = Vec::new();
    for max_size in MAX_SIZES {
        let dims = clamp_to_max_size(t.width, t.height, max_size);
        // A 512 texture is the same at Max Size 2048 and 1024.
        if !sizes.iter().any(|&(_, d)| d == dims) {
            sizes.push((max_size, dims));
        }
    }
    sizes
        .into_iter()
        .flat_map(|(max_size, _)| {
            blocks(t.role).iter().map(move |&block| Setting { max_size, block })
        })
        .collect()
}

/// The allocator's items for every texture in a manifest.
#[must_use]
pub fn items(m: &Manifest) -> Vec<Item> {
    m.textures
        .iter()
        .map(|t| Item {
            id: t.id.clone(),
            options: settings_for(t)
                .into_iter()
                .map(|s| {
                    let (w, h) = clamp_to_max_size(t.width, t.height, s.max_size);
                    Choice {
                        label: s.label(),
                        bytes: texture_bytes(w, h, s.format(), t.mipmaps),
                        cost: t.importance * distortion(t, s),
                    }
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(size: u32, role: Role) -> Texture {
        Texture {
            id: "t".into(),
            width: size,
            height: size,
            format: Format::parse("RGBA32").unwrap(),
            role,
            max_size: 2048,
            mipmaps: true,
            importance: 1.0,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn best_setting_has_no_loss() {
        assert!(close(
            distortion(&tex(2048, Role::Albedo), Setting { max_size: 2048, block: 4 }),
            0.0
        ));
    }

    #[test]
    fn reference_is_capped_at_2048() {
        // A 4096 source shown at 2048 loses nothing against the reference.
        assert!(close(
            distortion(&tex(4096, Role::Albedo), Setting { max_size: 2048, block: 4 }),
            0.0
        ));
    }

    #[test]
    fn halving_loses_half_the_detail() {
        assert!(close(
            distortion(&tex(2048, Role::Albedo), Setting { max_size: 1024, block: 4 }),
            0.5
        ));
    }

    #[test]
    fn loss_grows_with_block_size_and_shrinking() {
        let t = tex(2048, Role::Albedo);
        let by_block: Vec<f64> = [4, 6, 8, 10]
            .iter()
            .map(|&b| distortion(&t, Setting { max_size: 1024, block: b }))
            .collect();
        assert!(by_block.windows(2).all(|w| w[0] < w[1]), "{by_block:?}");
        let by_size: Vec<f64> = [2048, 1024, 512]
            .iter()
            .map(|&s| distortion(&t, Setting { max_size: s, block: 6 }))
            .collect();
        assert!(by_size.windows(2).all(|w| w[0] < w[1]), "{by_size:?}");
    }

    #[test]
    fn normal_maps_suffer_more_from_coarse_blocks_than_masks() {
        let s = Setting { max_size: 1024, block: 6 };
        assert!(distortion(&tex(2048, Role::Normal), s) > distortion(&tex(2048, Role::Mask), s));
    }

    #[test]
    fn small_textures_do_not_repeat_sizes() {
        let mut sizes: Vec<u32> =
            settings_for(&tex(512, Role::Albedo)).iter().map(|s| s.max_size).collect();
        sizes.dedup();
        assert_eq!(sizes, [2048, 256, 128]); // 2048 stands for "full size" here
    }

    #[test]
    fn normal_maps_never_get_coarse_blocks() {
        let mut blocks: Vec<u32> =
            settings_for(&tex(1024, Role::Normal)).iter().map(|s| s.block).collect();
        blocks.sort_unstable();
        blocks.dedup();
        assert_eq!(blocks, [4, 5, 6]);
    }

    #[test]
    fn items_scale_cost_by_importance() {
        let m = Manifest::from_json(
            r#"{"platform": "android", "textures": [
                {"id": "a", "width": 1024, "height": 1024, "format": "RGBA32"},
                {"id": "b", "width": 1024, "height": 1024, "format": "RGBA32", "importance": 3}
            ]}"#,
        )
        .unwrap();
        let items = items(&m);
        for (a, b) in items[0].options.iter().zip(&items[1].options) {
            assert_eq!(a.bytes, b.bytes);
            assert!(close(b.cost, 3.0 * a.cost));
        }
    }
}
