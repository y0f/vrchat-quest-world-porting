//! Check an Android manifest against VRChat's limits and recommendations.
//!
//! Only the upload size blocks an upload. Post-processing and cloth are
//! stripped on Android, so they are reported as losses. The rest are VRChat's
//! performance recommendations, which a world may break if the creator accepts
//! the cost.

use std::fmt;

use crate::manifest::{Manifest, Platform};

/// VRChat states the cap as "100 MB" after build compression. The decimal
/// reading is the stricter one, so it is the one a port must fit under.
pub const UPLOAD_LIMIT: u64 = 100_000_000;

pub const MOBILE_SHADER_PREFIX: &str = "VRChat/Mobile/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub upload_bytes: u64,
    pub triangles: u64,
    pub texture_size: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { upload_bytes: UPLOAD_LIMIT, triangles: 250_000, texture_size: 1024 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Blocks the upload.
    Error,
    /// The platform removes it.
    Loss,
    /// Breaks a recommendation.
    Warn,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Level::Error => "error",
            Level::Loss => "loss",
            Level::Warn => "warn",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub level: Level,
    pub code: &'static str,
    pub message: String,
    pub subject: String,
}

impl Finding {
    fn new(level: Level, code: &'static str, message: String) -> Self {
        Finding { level, code, message, subject: String::new() }
    }

    fn on(mut self, subject: &str) -> Self {
        subject.clone_into(&mut self.subject);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeEstimate {
    pub bytes: u64,
    pub calibrated: bool,
}

impl fmt::Display for SizeEstimate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let how =
            if self.calibrated { "from the last build" } else { "textures only, a lower bound" };
        write!(f, "{} ({how})", mb(self.bytes))
    }
}

#[must_use]
pub fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

/// Estimate the compressed upload size.
///
/// With a measured build, start from its real size and add the change in raw
/// texture bytes since then. Block-compressed texture data barely shrinks under
/// the bundle's compression, so a raw byte counts as a compressed byte. Without
/// a build only the textures are known, and the estimate is a floor.
#[must_use]
pub fn estimate_size(m: &Manifest) -> SizeEstimate {
    match (m.build_bytes, m.build_raw_bytes) {
        (Some(build), Some(raw)) => SizeEstimate {
            bytes: (build + m.texture_bytes()).saturating_sub(raw),
            calibrated: true,
        },
        _ => SizeEstimate { bytes: m.texture_bytes(), calibrated: false },
    }
}

/// Every finding for an Android manifest, most severe first.
///
/// # Errors
/// When the manifest is not for Android.
pub fn check(m: &Manifest, limits: &Limits) -> Result<Vec<Finding>, String> {
    if m.platform != Platform::Android {
        return Err("budgets apply to android manifests".into());
    }
    let mut out = Vec::new();

    let size = estimate_size(m);
    if size.bytes > limits.upload_bytes {
        out.push(Finding::new(
            Level::Error,
            "upload-size",
            format!("estimated upload {size} is over the {} limit", mb(limits.upload_bytes)),
        ));
    } else if !size.calibrated {
        out.push(Finding::new(
            Level::Warn,
            "size-uncalibrated",
            format!(
                "textures alone are {}; add a measured build to estimate the full upload",
                mb(size.bytes)
            ),
        ));
    }

    if m.post_processing {
        out.push(Finding::new(
            Level::Loss,
            "post-processing",
            "post-processing is disabled on Android".into(),
        ));
    }
    if m.cloth > 0 {
        out.push(Finding::new(
            Level::Loss,
            "cloth",
            format!("{} cloth component(s) are disabled on Android", m.cloth),
        ));
    }

    let triangles = m.triangles();
    if triangles > limits.triangles {
        out.push(Finding::new(
            Level::Warn,
            "triangles",
            format!("{triangles} triangles, recommended at most {}", limits.triangles),
        ));
    }
    for t in &m.textures {
        let (w, h) = t.size();
        if w.max(h) > limits.texture_size && !t.role.is_lightmap() {
            out.push(
                Finding::new(
                    Level::Warn,
                    "texture-size",
                    format!("{w}x{h}, recommended at most {}", limits.texture_size),
                )
                .on(&t.id),
            );
        }
    }
    for light in &m.lights {
        if light.mode != crate::manifest::LightMode::Baked {
            out.push(
                Finding::new(
                    Level::Warn,
                    "realtime-light",
                    format!("{} {} light; bake it for Android", light.mode, light.r#type),
                )
                .on(&light.id),
            );
        }
    }
    for mat in &m.materials {
        if mat.transparent {
            out.push(
                Finding::new(Level::Warn, "transparency", "transparent material".into())
                    .on(&mat.id),
            );
        }
        if !mat.shader.starts_with(MOBILE_SHADER_PREFIX) {
            out.push(
                Finding::new(
                    Level::Warn,
                    "shader",
                    format!(
                        "{:?} is not a VRChat mobile shader; check its cost and the iOS transpile",
                        mat.shader
                    ),
                )
                .on(&mat.id),
            );
        }
    }
    out.sort_by_key(|f| f.level);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn android(extra: &Value) -> Manifest {
        let mut v = json!({"platform": "android"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        Manifest::from_json(&v.to_string()).unwrap()
    }

    fn calibrated(extra: &Value) -> Manifest {
        let mut v = json!({"build_bytes": 1, "build_raw_bytes": 0});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        android(&v)
    }

    fn tex(id: &str, size: u32, format: &str) -> Value {
        json!({"id": id, "width": size, "height": size, "format": format, "max_size": 4096})
    }

    fn codes(found: &[Finding]) -> Vec<(Level, &str, &str)> {
        found.iter().map(|f| (f.level, f.code, f.subject.as_str())).collect()
    }

    fn run(m: &Manifest) -> Vec<Finding> {
        check(m, &Limits::default()).unwrap()
    }

    #[test]
    fn clean_manifest_only_asks_for_a_build() {
        let m = android(&json!({
            "textures": [tex("a", 1024, "ASTC_6x6")],
            "materials": [{"id": "m", "shader": "VRChat/Mobile/Standard Lite", "textures": ["a"]}],
            "renderers": [{"id": "r", "triangles": 1000, "materials": ["m"]}],
            "lights": [{"id": "sun", "type": "directional", "mode": "baked"}],
        }));
        assert_eq!(codes(&run(&m)), [(Level::Warn, "size-uncalibrated", "")]);
    }

    #[test]
    fn calibrated_estimate_adds_the_texture_change() {
        let m = android(&json!({
            "textures": [tex("a", 1024, "RGBA32")],
            "build_bytes": 50_000_000,
            "build_raw_bytes": 0,
        }));
        let size = estimate_size(&m);
        assert!(size.calibrated);
        assert_eq!(size.bytes, 50_000_000 + m.texture_bytes());
    }

    #[test]
    fn estimate_without_build_is_a_floor() {
        let m = android(&json!({"textures": [tex("a", 1024, "RGBA32")]}));
        assert_eq!(estimate_size(&m), SizeEstimate { bytes: m.texture_bytes(), calibrated: false });
    }

    #[test]
    fn over_the_limit_is_an_error_and_comes_first() {
        let m = android(&json!({
            "build_bytes": 99_000_000,
            "build_raw_bytes": 0,
            "textures": [tex("a", 1024, "RGBA32")],
            "post_processing": true,
        }));
        let found = run(&m);
        assert_eq!(found[0].code, "upload-size");
        assert!(found[0].message.contains("over the 100.0 MB limit"), "{}", found[0].message);
    }

    #[test]
    fn exactly_at_the_limit_passes() {
        let m = android(&json!({"build_bytes": 100_000_000, "build_raw_bytes": 0}));
        assert_eq!(run(&m), []);
    }

    #[test]
    fn single_findings() {
        let cases = [
            (json!({"post_processing": true}), (Level::Loss, "post-processing", "")),
            (json!({"cloth": 2}), (Level::Loss, "cloth", "")),
            (
                json!({"renderers": [{"id": "r", "triangles": 250_001}]}),
                (Level::Warn, "triangles", ""),
            ),
            (
                json!({"textures": [tex("big", 2048, "ASTC_6x6")]}),
                (Level::Warn, "texture-size", "big"),
            ),
            (
                json!({"lights": [{"id": "lamp", "type": "point", "mode": "realtime"}]}),
                (Level::Warn, "realtime-light", "lamp"),
            ),
            (
                json!({"lights": [{"id": "lamp", "type": "spot", "mode": "mixed"}]}),
                (Level::Warn, "realtime-light", "lamp"),
            ),
            (
                json!({"materials": [{"id": "glass", "shader": "VRChat/Mobile/Particles/Additive",
                                      "transparent": true}]}),
                (Level::Warn, "transparency", "glass"),
            ),
            (
                json!({"materials": [{"id": "toon", "shader": "lilToon"}]}),
                (Level::Warn, "shader", "toon"),
            ),
        ];
        for (extra, want) in cases {
            assert_eq!(codes(&run(&calibrated(&extra))), [want], "{extra}");
        }
    }

    #[test]
    fn lightmaps_may_exceed_the_texture_recommendation() {
        let mut lm = tex("lm", 2048, "ASTC_6x6");
        lm["role"] = json!("lightmap");
        assert_eq!(run(&calibrated(&json!({"textures": [lm]}))), []);
    }

    #[test]
    fn custom_limits() {
        let m = calibrated(&json!({"textures": [tex("a", 1024, "ASTC_6x6")]}));
        let found = check(&m, &Limits { texture_size: 512, ..Limits::default() }).unwrap();
        assert_eq!(codes(&found), [(Level::Warn, "texture-size", "a")]);
    }

    #[test]
    fn pc_manifest_is_refused() {
        let m = Manifest::from_json(r#"{"platform": "pc"}"#).unwrap();
        assert!(check(&m, &Limits::default()).is_err());
    }
}
