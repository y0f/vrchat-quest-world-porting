<p align="center">
  <img src="docs/assets/logo.png" alt="questport" width="360">
</p>
<p align="center">
  Measure what a VRChat world loses on its way from PC to Quest,<br>
  and spend the 100 MB budget where it keeps the most of the look.
</p>
<p align="center">
  <a href="docs/research.md">Research</a> &middot;
  <a href="#usage">Usage</a> &middot;
  <a href="#the-manifest">Manifest</a> &middot;
  <a href="#roadmap">Roadmap</a>
</p>

---

About half of VRChat's concurrent users are on Quest, Android or iOS, and a world without an
Android build is closed to all of them. Tools that make a world *fit* already exist. None of them
measures what the port *cost*, so creators shrink lightmaps and textures "until nobody notices",
by eye, for weeks.

questport turns that guesswork into numbers. It reads a description of the world's PC and Android
builds and answers three questions:

- **Will it upload?** The size against VRChat's 100 MB limit, calibrated from your last real
  build, plus every Android rule and recommendation the world breaks.
- **Where should the bytes go?** A byte allocator chooses a size and ASTC block per texture,
  treating the limit as a budget and spending it where it protects the most perceived quality.
- **What did the port lose?** Removed lights, probes, transparency and post-processing, and
  side-by-side heatmaps of fixed viewpoints *(planned)*.

questport never uploads anything. It prepares and verifies; you review and click Upload.

## Status

Early. The engine-agnostic core is in Rust and tested; the Unity side is not written yet.

| Part | State |
|---|---|
| Texture byte maths (ASTC, ETC2, BC, uncompressed, mip chains) | done |
| Scene manifest: parsing and validation | done |
| Budget checks and `questport check` | done |
| Byte allocator | in progress |
| Scene diff between the PC and Android manifests | planned |
| Viewpoint heatmaps and the HTML port report | planned |
| Unity VPM package that exports manifests and renders viewpoints | planned |

## Usage

```sh
cargo build --release
./target/release/questport check android.json
```

```text
upload estimate: 87.4 MB (from the last build)
triangles: 212480  textures: 143
loss  post-processing: post-processing is disabled on Android
warn  texture-size [Rock_Albedo]: 2048x2048, recommended at most 1024
warn  realtime-light [Lamp_03]: mixed point light; bake it for Android
```

`check` exits with 1 when the upload would be refused and 2 when the manifest cannot be read.

## The manifest

The Unity package will write one JSON manifest per build target. Everything questport does
reads manifests, never Unity projects, so the core does not depend on an engine version.

```json
{
  "platform": "android",
  "textures": [
    { "id": "Rock_Albedo", "width": 2048, "height": 2048, "format": "ASTC_6x6",
      "role": "albedo", "max_size": 2048 }
  ],
  "materials": [
    { "id": "Rock", "shader": "VRChat/Mobile/Standard Lite", "textures": ["Rock_Albedo"] }
  ],
  "renderers": [{ "id": "Cliff", "triangles": 18200, "materials": ["Rock"] }],
  "lights": [{ "id": "Sun", "type": "directional", "mode": "baked" }],
  "post_processing": true,
  "build_bytes": 91200000,
  "build_raw_bytes": 61800000
}
```

`build_bytes` is the size of the last Android build and `build_raw_bytes` the raw texture bytes
it contained. With both, the upload estimate starts from a real number; without them it covers
textures only and says so.

## Roadmap

1. Finish the allocator: per-texture options, a perceptual prior, and `questport allocate`.
2. Diff the PC and Android manifests into a list of what the port removed.
3. Compare viewpoint renders with perceptual heatmaps, against the PC look with and without
   post-processing.
4. Write the port report: one HTML page with paired renders, heatmaps, the byte ledger and
   every loss.
5. The Unity VPM package for Unity 2022.3, non-destructive: it derives the Android scene and
   never edits the PC one.

The reasoning behind each choice, with sources, is in [docs/research.md](docs/research.md).

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run -p logo -- docs/assets/logo.png   # redraw the logo
```
