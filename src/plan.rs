//! Turn an allocation into a port plan the Unity adapter can apply.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::allocate::allocate;
use crate::budget::UPLOAD_LIMIT;
use crate::candidates::items;
use crate::manifest::Manifest;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TextureSetting {
    pub max_size: u32,
    pub format: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TexturePlan {
    #[serde(flatten)]
    pub now: TextureSetting,
    pub cost: f64,
    pub was: TextureSetting,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub budget: u64,
    pub other_bytes: u64,
    pub calibrated: bool,
    pub texture_bytes: u64,
    pub cost: f64,
    pub fits: bool,
    /// Sorted by id, so plans diff cleanly.
    pub textures: BTreeMap<String, TexturePlan>,
}

/// Bytes in the last build that were not textures, and whether a build was measured.
#[must_use]
pub fn other_bytes(m: &Manifest) -> (u64, bool) {
    match (m.build_bytes, m.build_raw_bytes) {
        (Some(build), Some(raw)) => (build.saturating_sub(raw), true),
        _ => (0, false),
    }
}

/// Plan the texture settings that fit `limit` minus a safety `margin`.
///
/// # Errors
/// When the margin is outside `[0, 1)`.
///
/// # Panics
/// Never for a validated manifest: its texture ids are unique.
pub fn make_plan(m: &Manifest, margin: f64, limit: u64) -> Result<Plan, String> {
    if !(0.0..1.0).contains(&margin) {
        return Err(format!("margin must be at least 0 and below 1, got {margin}"));
    }
    let (other, calibrated) = other_bytes(m);
    let budget = ((limit as f64 * (1.0 - margin)) as u64).saturating_sub(other);
    let a = allocate(&items(m), budget).expect("manifest texture ids are unique");
    let textures = m
        .textures
        .iter()
        .map(|t| {
            let c = &a.choice[&t.id];
            let (size, format) = c.label.split_once('/').expect("labels are size/format");
            let plan = TexturePlan {
                now: TextureSetting {
                    max_size: size.parse().expect("labels start with a size"),
                    format: format.to_owned(),
                    bytes: c.bytes,
                },
                cost: c.cost,
                was: TextureSetting {
                    max_size: t.max_size,
                    format: t.format.name.to_owned(),
                    bytes: t.bytes(),
                },
            };
            (t.id.clone(), plan)
        })
        .collect();
    Ok(Plan {
        budget,
        other_bytes: other,
        calibrated,
        texture_bytes: a.bytes,
        cost: a.cost,
        fits: a.fits(),
        textures,
    })
}

/// [`make_plan`] against VRChat's upload limit.
///
/// # Errors
/// When the margin is outside `[0, 1)`.
pub fn plan_for_upload(m: &Manifest, margin: f64) -> Result<Plan, String> {
    make_plan(m, margin, UPLOAD_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn world(n: usize, size: u32, extra: &Value) -> Manifest {
        let textures: Vec<Value> = (0..n)
            .map(|i| {
                json!({"id": format!("t{i:02}"), "width": size, "height": size,
                            "format": "RGBA32", "role": "albedo"})
            })
            .collect();
        let mut v = json!({"platform": "android", "textures": textures});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        Manifest::from_json(&v.to_string()).unwrap()
    }

    #[test]
    fn plan_fits_under_the_margin() {
        let m = world(40, 2048, &json!({"build_bytes": 30_000_000, "build_raw_bytes": 10_000_000}));
        let p = plan_for_upload(&m, 0.1).unwrap();
        assert!(p.calibrated);
        assert_eq!(p.other_bytes, 20_000_000);
        assert_eq!(p.budget, 90_000_000 - 20_000_000);
        assert!(p.fits);
        assert!(p.texture_bytes <= p.budget);
        assert_eq!(p.textures.values().map(|t| t.now.bytes).sum::<u64>(), p.texture_bytes);
    }

    #[test]
    fn equal_textures_get_near_equal_settings() {
        let p = plan_for_upload(&world(40, 2048, &json!({})), 0.1).unwrap();
        let mut sizes: Vec<u64> = p.textures.values().map(|t| t.now.bytes).collect();
        sizes.sort_unstable();
        sizes.dedup();
        // The greedy may stop one upgrade apart; it never splits them further.
        assert!(sizes.len() <= 2, "{sizes:?}");
    }

    #[test]
    fn more_important_texture_gets_more_bytes() {
        let mut m = world(40, 2048, &json!({}));
        m.textures[0].importance = 10.0;
        let p = plan_for_upload(&m, 0.1).unwrap();
        let hero = p.textures["t00"].now.bytes;
        assert!(p.textures.iter().skip(1).all(|(_, t)| t.now.bytes < hero));
    }

    #[test]
    fn small_world_keeps_the_best_settings() {
        let p = plan_for_upload(&world(2, 1024, &json!({})), 0.1).unwrap();
        for t in p.textures.values() {
            assert_eq!(t.now.format, "ASTC_4x4");
            assert!(t.cost.abs() < 1e-12);
        }
    }

    #[test]
    fn world_that_cannot_fit() {
        let m = world(1, 2048, &json!({"build_bytes": 95_000_000, "build_raw_bytes": 0}));
        assert!(!plan_for_upload(&m, 0.1).unwrap().fits);
    }

    #[test]
    fn plan_records_what_it_replaces() {
        let p = plan_for_upload(&world(1, 512, &json!({})), 0.1).unwrap();
        assert_eq!(p.textures["t00"].was.format, "RGBA32");
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["textures"]["t00"]["format"], "ASTC_4x4");
        assert_eq!(json["textures"]["t00"]["was"]["format"], "RGBA32");
    }

    #[test]
    fn bad_margin() {
        let m = world(1, 512, &json!({}));
        for margin in [-0.1, 1.0, f64::NAN] {
            assert!(plan_for_upload(&m, margin).is_err(), "{margin}");
        }
    }
}
