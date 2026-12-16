//! The scene manifest: what a Unity export tells questport about one build target.
//!
//! The Unity adapter writes one manifest per platform. Everything else reads
//! manifests, never Unity projects, so the core stays engine-agnostic.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Deserializer};

use crate::texture::{Format, clamp_to_max_size, texture_bytes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Pc,
    Android,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Albedo,
    Normal,
    Mask,
    Emission,
    Detail,
    Lightmap,
    LightmapDir,
    #[default]
    Other,
}

impl Role {
    #[must_use]
    pub fn is_lightmap(self) -> bool {
        matches!(self, Role::Lightmap | Role::LightmapDir)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightMode {
    Realtime,
    Mixed,
    Baked,
}

impl fmt::Display for LightMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LightMode::Realtime => "realtime",
            LightMode::Mixed => "mixed",
            LightMode::Baked => "baked",
        })
    }
}

fn format<'de, D: Deserializer<'de>>(d: D) -> Result<Format, D::Error> {
    let name = String::deserialize(d)?;
    Format::parse(&name).map_err(serde::de::Error::custom)
}

const fn default_max_size() -> u32 {
    2048
}

const fn yes() -> bool {
    true
}

const fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texture {
    pub id: String,
    pub width: u32,
    pub height: u32,
    #[serde(deserialize_with = "format")]
    pub format: Format,
    #[serde(default)]
    pub role: Role,
    #[serde(default = "default_max_size")]
    pub max_size: u32,
    #[serde(default = "yes")]
    pub mipmaps: bool,
    /// How much this texture matters to the look, relative to others: screen
    /// coverage at the viewpoints once measured, 1.0 until then.
    #[serde(default = "one")]
    pub importance: f64,
}

impl Texture {
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        clamp_to_max_size(self.width, self.height, self.max_size)
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        let (w, h) = self.size();
        texture_bytes(w, h, self.format, self.mipmaps)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub id: String,
    pub shader: String,
    #[serde(default)]
    pub textures: Vec<String>,
    #[serde(default)]
    pub transparent: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Renderer {
    pub id: String,
    pub triangles: u64,
    #[serde(default)]
    pub materials: Vec<String>,
    #[serde(default = "yes")]
    pub r#static: bool,
    #[serde(default = "one")]
    pub lightmap_scale: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub id: String,
    pub r#type: String,
    pub mode: LightMode,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub platform: Platform,
    #[serde(default)]
    pub textures: Vec<Texture>,
    #[serde(default)]
    pub materials: Vec<Material>,
    #[serde(default)]
    pub renderers: Vec<Renderer>,
    #[serde(default)]
    pub lights: Vec<Light>,
    #[serde(default)]
    pub reflection_probes: u32,
    #[serde(default)]
    pub post_processing: bool,
    #[serde(default)]
    pub cloth: u32,
    /// Size of the last real build and the raw texture bytes it contained, if
    /// known. Together they calibrate the upload estimate for this world.
    pub build_bytes: Option<u64>,
    pub build_raw_bytes: Option<u64>,
}

impl Manifest {
    #[must_use]
    pub fn triangles(&self) -> u64 {
        self.renderers.iter().map(|r| r.triangles).sum()
    }

    #[must_use]
    pub fn texture_bytes(&self) -> u64 {
        self.textures.iter().map(Texture::bytes).sum()
    }

    #[must_use]
    pub fn texture(&self, id: &str) -> Option<&Texture> {
        self.textures.iter().find(|t| t.id == id)
    }

    /// Parse and validate a manifest from JSON text.
    ///
    /// # Errors
    /// When the JSON is malformed, has the wrong shape, or refers to ids it does not define.
    pub fn from_json(text: &str) -> Result<Manifest, ManifestError> {
        let m: Manifest = serde_json::from_str(text).map_err(|e| ManifestError(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// Read a manifest file.
    ///
    /// # Errors
    /// When the file cannot be read or is not a valid manifest; the message names the file.
    pub fn load(path: &Path) -> Result<Manifest, ManifestError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ManifestError(format!("{}: {e}", path.display())))?;
        Manifest::from_json(&text).map_err(|e| ManifestError(format!("{}: {e}", path.display())))
    }

    fn validate(&self) -> Result<(), ManifestError> {
        let err = |msg: String| Err(ManifestError(msg));
        let mut textures = HashSet::new();
        for (i, t) in self.textures.iter().enumerate() {
            if t.width == 0 || t.height == 0 {
                return err(format!(
                    "textures[{i}]: size must be positive, got {}x{}",
                    t.width, t.height
                ));
            }
            if !(t.importance.is_finite() && t.importance >= 0.0) {
                return err(format!("textures[{i}]: importance must be zero or more"));
            }
            if !textures.insert(t.id.as_str()) {
                return err(format!("texture id {:?} is used twice", t.id));
            }
        }
        let mut materials = HashMap::new();
        for m in &self.materials {
            if materials.insert(m.id.as_str(), m).is_some() {
                return err(format!("material id {:?} is used twice", m.id));
            }
            if let Some(t) = m.textures.iter().find(|t| !textures.contains(t.as_str())) {
                return err(format!("material {:?} uses unknown texture {t:?}", m.id));
            }
        }
        for r in &self.renderers {
            if let Some(m) = r.materials.iter().find(|m| !materials.contains_key(m.as_str())) {
                return err(format!("renderer {:?} uses unknown material {m:?}", r.id));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(v: &Value) -> Result<Manifest, ManifestError> {
        Manifest::from_json(&v.to_string())
    }

    fn android(extra: &Value) -> Value {
        let mut v = json!({"platform": "android"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    }

    #[test]
    fn minimal_manifest() {
        let m = parse(&json!({"platform": "android"})).unwrap();
        assert_eq!(m.platform, Platform::Android);
        assert_eq!(m.textures, Vec::new());
        assert_eq!(m.triangles(), 0);
        assert_eq!(m.texture_bytes(), 0);
    }

    #[test]
    fn full_manifest_from_file() {
        let v = android(&json!({
            "textures": [
                {"id": "wall", "width": 2048, "height": 2048, "format": "ASTC_6x6",
                 "role": "albedo", "max_size": 1024},
                {"id": "lm0", "width": 1024, "height": 1024, "format": "ASTC_4x4",
                 "role": "lightmap", "mipmaps": false},
            ],
            "materials": [{"id": "m_wall", "shader": "VRChat/Mobile/Standard Lite",
                           "textures": ["wall"]}],
            "renderers": [{"id": "Wall", "triangles": 1200, "materials": ["m_wall"],
                           "lightmap_scale": 2}],
            "lights": [{"id": "Sun", "type": "directional", "mode": "baked"}],
            "reflection_probes": 2,
            "build_bytes": 40_000_000,
            "build_raw_bytes": 55_000_000,
        }));
        let dir = std::env::temp_dir().join(format!("questport-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("android.json");
        std::fs::write(&path, v.to_string()).unwrap();
        let m = Manifest::load(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(m.texture("wall").unwrap().size(), (1024, 1024));
        assert_eq!(m.texture("lm0").unwrap().bytes(), 1024 * 1024);
        assert!((m.renderers[0].lightmap_scale - 2.0).abs() < f64::EPSILON);
        assert_eq!(m.triangles(), 1200);
        assert_eq!(m.texture_bytes(), m.textures.iter().map(Texture::bytes).sum::<u64>());
    }

    #[test]
    fn invalid_manifests() {
        let t = |extra: Value| {
            let mut base = json!({"id": "t", "width": 4, "height": 4, "format": "RGBA32"});
            base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            base
        };
        let cases = [
            (json!([]), "expected struct Manifest"),
            (json!({}), "missing field `platform`"),
            (json!({"platform": "ios"}), "unknown variant `ios`"),
            (android(&json!({"textures": [{"id": "t", "width": 4, "height": 4}]})), "`format`"),
            (
                android(&json!({"textures": [t(json!({"format": "PVRTC"}))]})),
                "unknown texture format",
            ),
            (android(&json!({"textures": [t(json!({"width": 0}))]})), "size must be positive"),
            (android(&json!({"textures": [t(json!({"width": true}))]})), "invalid type: boolean"),
            (
                android(&json!({"textures": [t(json!({"role": "albedoo"}))]})),
                "unknown variant `albedoo`",
            ),
            (
                android(&json!({"textures": [t(json!({"max_szie": 512}))]})),
                "unknown field `max_szie`",
            ),
            (android(&json!({"textures": [t(json!({"importance": -1}))]})), "importance"),
            (android(&json!({"textures": [t(json!({})), t(json!({}))]})), "used twice"),
            (
                android(&json!({"materials": [{"id": "m", "shader": "s", "textures": ["nope"]}]})),
                "unknown texture \"nope\"",
            ),
            (
                android(
                    &json!({"renderers": [{"id": "r", "triangles": 3, "materials": ["nope"]}]}),
                ),
                "unknown material \"nope\"",
            ),
            (
                android(&json!({"lights": [{"id": "l", "type": "point", "mode": "live"}]})),
                "unknown variant `live`",
            ),
            (android(&json!({"cloth": "2"})), "invalid type: string"),
        ];
        for (v, want) in cases {
            let err = parse(&v).unwrap_err().to_string();
            assert!(err.contains(want), "{v}: got {err:?}, want {want:?}");
        }
    }

    #[test]
    fn load_names_the_file() {
        let err = Manifest::load(Path::new("no-such-manifest.json")).unwrap_err();
        assert!(err.to_string().starts_with("no-such-manifest.json: "));
    }
}
