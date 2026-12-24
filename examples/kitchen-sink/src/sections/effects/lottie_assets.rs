//! Embedded Lottie JSON assets for the Kitchen Sink `nv.lottie` showcase.
//!
//! Each asset is standard Lottie JSON (topmost layer first, background layer last) parsed once on
//! demand via `LottieAsset::from_json` (zero `serde_json` dependency) into a compact flat word
//! resource and cached in `OnceLock`.

use std::sync::OnceLock;

use nativeview_lottie::{LottieAsset, LottieBuilder, TransformTracks};
use nativeview_store::Rgba;
use nativeview_ui::Theme;

/// Celebratory gold coin badge with animated 5-point polystar, pulsing halo ring, and orbiting
/// burst rays using parent-child layer transforms.
pub(crate) const COIN_STAR_BURST_JSON: &str = r##"{
  "v": "5.9.0",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 200,
  "h": 200,
  "layers": [
    {
      "ty": 4,
      "ind": 4,
      "parent": 3,
      "nm": "EmblemStar",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [0, 0] },
        "a": { "a": 0, "k": [0, 0] },
        "s": { "a": 0, "k": [100, 100] },
        "r": {
          "a": 1,
          "k": [
            { "t": 0, "s": [-36], "o": { "x": [0.22], "y": [1.0] }, "i": { "x": [0.36], "y": [1.0] } },
            { "t": 30, "s": [0] },
            { "t": 60, "s": [36] }
          ]
        },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "sr", "sy": 1, "pt": { "a": 0, "k": 5 }, "p": { "a": 0, "k": [0, 0] }, "r": { "a": 0, "k": 0 }, "ir": { "a": 0, "k": 14 }, "or": { "a": 0, "k": 32 } },
            { "ty": "fl", "c": { "a": 0, "k": [1.0, 0.99, 0.90] }, "o": { "a": 0, "k": 100 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 3,
      "nm": "CoinDisc",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [82, 82], "o": { "x": [0.2], "y": [1.0] }, "i": { "x": [0.3], "y": [1.0] } },
            { "t": 24, "s": [108, 108] },
            { "t": 45, "s": [96, 96] },
            { "t": 60, "s": [82, 82] }
          ]
        },
        "r": { "a": 0, "k": 0 },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [96, 96] } },
            { "ty": "fl", "c": { "a": 0, "k": [0.98, 0.75, 0.14] }, "o": { "a": 0, "k": 100 } },
            { "ty": "st", "c": { "a": 0, "k": [1.0, 0.94, 0.54] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 5 }, "lc": 2, "lj": 2 },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 2,
      "nm": "BurstRays",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [55, 55], "o": { "x": [0.22], "y": [1.0] }, "i": { "x": [0.36], "y": [1.0] } },
            { "t": 30, "s": [108, 108] },
            { "t": 60, "s": [55, 55] }
          ]
        },
        "r": {
          "a": 1,
          "k": [
            { "t": 0, "s": [0] },
            { "t": 60, "s": [180] }
          ]
        },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "sr", "sy": 1, "pt": { "a": 0, "k": 8 }, "p": { "a": 0, "k": [0, 0] }, "r": { "a": 0, "k": 0 }, "ir": { "a": 0, "k": 48 }, "or": { "a": 0, "k": 82 } },
            { "ty": "fl", "c": { "a": 0, "k": [0.96, 0.62, 0.04] }, "o": { "a": 0, "k": 45 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 1,
      "nm": "HaloRing",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [45, 45], "o": { "x": [0.16], "y": [1.0] }, "i": { "x": [0.3], "y": [1.0] } },
            { "t": 35, "s": [112, 112], "o": { "x": [0.4], "y": [0.0] }, "i": { "x": [0.6], "y": [1.0] } },
            { "t": 60, "s": [45, 45] }
          ]
        },
        "r": { "a": 0, "k": 0 },
        "o": {
          "a": 1,
          "k": [
            { "t": 0, "s": [95] },
            { "t": 35, "s": [30] },
            { "t": 60, "s": [95] }
          ]
        }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [132, 132] } },
            { "ty": "st", "c": { "a": 0, "k": [0.98, 0.80, 0.08] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 6 }, "lc": 2, "lj": 2 },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    }
  ]
}"##;

/// Verification badge combining path morphing (diamond -> circle frame), a trimmed circular
/// progress ring, and a trimmed emerald checkmark drawn smoothly from 0% to 100%.
pub(crate) const TRIM_CHECKMARK_MORPH_JSON: &str = r##"{
  "v": "5.9.0",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 200,
  "h": 200,
  "layers": [
    {
      "ty": 4,
      "ind": 3,
      "nm": "TrimCheck",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": { "a": 0, "k": [100, 100] },
        "r": { "a": 0, "k": 0 },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            {
              "ty": "sh",
              "ks": {
                "a": 0,
                "k": {
                  "c": false,
                  "v": [[-34, 4], [-10, 28], [36, -24]],
                  "i": [[0, 0], [0, 0], [0, 0]],
                  "o": [[0, 0], [0, 0], [0, 0]]
                }
              }
            },
            { "ty": "st", "c": { "a": 0, "k": [0.29, 0.87, 0.50] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 13 }, "lc": 2, "lj": 2 },
            {
              "ty": "tm",
              "s": { "a": 0, "k": 0 },
              "e": {
                "a": 1,
                "k": [
                  { "t": 22, "s": [0], "o": { "x": [0.42], "y": [0.0] }, "i": { "x": [0.58], "y": [1.0] } },
                  { "t": 58, "s": [100] }
                ]
              },
              "o": { "a": 0, "k": 0 },
              "m": 1
            },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 2,
      "nm": "TrimRing",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": { "a": 0, "k": [100, 100] },
        "r": { "a": 0, "k": 0 },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [132, 132] } },
            { "ty": "st", "c": { "a": 0, "k": [0.20, 0.83, 0.60] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 8 }, "lc": 2, "lj": 2 },
            {
              "ty": "tm",
              "s": { "a": 0, "k": 0 },
              "e": {
                "a": 1,
                "k": [
                  { "t": 0, "s": [5], "o": { "x": [0.42], "y": [0.0] }, "i": { "x": [0.58], "y": [1.0] } },
                  { "t": 44, "s": [100] }
                ]
              },
              "o": { "a": 0, "k": -90 },
              "m": 1
            },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 1,
      "nm": "MorphBackdrop",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 100] },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [78, 78], "o": { "x": [0.2], "y": [1.0] }, "i": { "x": [0.3], "y": [1.0] } },
            { "t": 32, "s": [104, 104] },
            { "t": 60, "s": [100, 100] }
          ]
        },
        "r": { "a": 0, "k": 0 },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            {
              "ty": "sh",
              "ks": {
                "a": 1,
                "k": [
                  {
                    "t": 0,
                    "s": [{
                      "c": true,
                      "v": [[0, -68], [68, 0], [0, 68], [-68, 0]],
                      "i": [[-14, 0], [0, -14], [14, 0], [0, 14]],
                      "o": [[14, 0], [0, 14], [-14, 0], [0, -14]]
                    }],
                    "o": { "x": [0.22], "y": [1.0] },
                    "i": { "x": [0.36], "y": [1.0] }
                  },
                  {
                    "t": 40,
                    "s": [{
                      "c": true,
                      "v": [[0, -66], [66, 0], [0, 66], [-66, 0]],
                      "i": [[-36.4, 0], [0, -36.4], [36.4, 0], [0, 36.4]],
                      "o": [[36.4, 0], [0, 36.4], [-36.4, 0], [0, -36.4]]
                    }]
                  }
                ]
              }
            },
            { "ty": "fl", "c": { "a": 0, "k": [0.06, 0.24, 0.20] }, "o": { "a": 0, "k": 100 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    }
  ]
}"##;

/// Bouncing orbital character with squash-and-stretch keyframes, dynamic ground shadow, and a
/// parent-child orbiting satellite ring.
pub(crate) const BOUNCING_ORBIT_JSON: &str = r##"{
  "v": "5.9.0",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 200,
  "h": 200,
  "layers": [
    {
      "ty": 4,
      "ind": 3,
      "parent": 2,
      "nm": "OrbitSatellite",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [0, 0] },
        "a": { "a": 0, "k": [0, 0] },
        "s": { "a": 0, "k": [100, 100] },
        "r": {
          "a": 1,
          "k": [
            { "t": 0, "s": [0] },
            { "t": 60, "s": [360] }
          ]
        },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [112, 112] } },
            { "ty": "st", "c": { "a": 0, "k": [0.56, 0.80, 0.99] }, "o": { "a": 0, "k": 55 }, "w": { "a": 0, "k": 2.5 }, "lc": 2, "lj": 2 },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        },
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [56, 0] }, "s": { "a": 0, "k": [18, 18] } },
            { "ty": "fl", "c": { "a": 0, "k": [0.96, 0.45, 0.71] }, "o": { "a": 0, "k": 100 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 2,
      "nm": "BouncingCore",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": {
          "a": 1,
          "k": [
            { "t": 0, "s": [100, 128], "o": { "x": [0.22], "y": [1.0] }, "i": { "x": [0.36], "y": [1.0] } },
            { "t": 30, "s": [100, 62], "o": { "x": [0.64], "y": [0.0] }, "i": { "x": [0.78], "y": [0.6] } },
            { "t": 60, "s": [100, 128] }
          ]
        },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [116, 84] },
            { "t": 12, "s": [90, 112] },
            { "t": 30, "s": [100, 100] },
            { "t": 48, "s": [90, 112] },
            { "t": 60, "s": [116, 84] }
          ]
        },
        "r": { "a": 0, "k": 0 },
        "o": { "a": 0, "k": 100 }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [-12, -4] }, "s": { "a": 0, "k": [10, 10] } },
            { "ty": "el", "p": { "a": 0, "k": [12, -4] }, "s": { "a": 0, "k": [10, 10] } },
            { "ty": "fl", "c": { "a": 0, "k": [0.06, 0.09, 0.16] }, "o": { "a": 0, "k": 100 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        },
        {
          "ty": "gr",
          "it": [
            { "ty": "rc", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [68, 68] }, "r": { "a": 0, "k": 24 } },
            { "ty": "fl", "c": { "a": 0, "k": [0.38, 0.65, 0.98] }, "o": { "a": 0, "k": 100 } },
            { "ty": "st", "c": { "a": 0, "k": [0.75, 0.86, 1.0] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 4 }, "lc": 2, "lj": 2 },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    },
    {
      "ty": 4,
      "ind": 1,
      "nm": "GroundShadow",
      "ip": 0,
      "op": 60,
      "ks": {
        "p": { "a": 0, "k": [100, 166] },
        "a": { "a": 0, "k": [0, 0] },
        "s": {
          "a": 1,
          "k": [
            { "t": 0, "s": [112, 100], "o": { "x": [0.22], "y": [1.0] }, "i": { "x": [0.36], "y": [1.0] } },
            { "t": 30, "s": [58, 65], "o": { "x": [0.55], "y": [0.0] }, "i": { "x": [0.85], "y": [0.6] } },
            { "t": 60, "s": [112, 100] }
          ]
        },
        "r": { "a": 0, "k": 0 },
        "o": {
          "a": 1,
          "k": [
            { "t": 0, "s": [55] },
            { "t": 30, "s": [22] },
            { "t": 60, "s": [55] }
          ]
        }
      },
      "shapes": [
        {
          "ty": "gr",
          "it": [
            { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [96, 20] } },
            { "ty": "fl", "c": { "a": 0, "k": [0.22, 0.74, 0.97] }, "o": { "a": 0, "k": 100 } },
            { "ty": "tr", "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } }
          ]
        }
      ]
    }
  ]
}"##;

fn fallback_asset() -> LottieAsset {
    let mut b = LottieBuilder::new(200.0, 200.0, 60.0, 0.0, 60.0);
    let fill = Theme::DARK.status.warning.solid;
    b.add_solid_layer(
        None,
        TransformTracks::default(),
        Rgba::new(fill.r, fill.g, fill.b, fill.a),
        200.0,
        200.0,
    );
    b.build()
}

pub(crate) fn coin_star_burst_asset() -> LottieAsset {
    static CELL: OnceLock<LottieAsset> = OnceLock::new();
    CELL.get_or_init(|| {
        LottieAsset::from_json(COIN_STAR_BURST_JSON).unwrap_or_else(|_| fallback_asset())
    })
    .clone()
}

pub(crate) fn trim_checkmark_morph_asset() -> LottieAsset {
    static CELL: OnceLock<LottieAsset> = OnceLock::new();
    CELL.get_or_init(|| {
        LottieAsset::from_json(TRIM_CHECKMARK_MORPH_JSON).unwrap_or_else(|_| fallback_asset())
    })
    .clone()
}

pub(crate) fn bouncing_orbit_asset() -> LottieAsset {
    static CELL: OnceLock<LottieAsset> = OnceLock::new();
    CELL.get_or_init(|| {
        LottieAsset::from_json(BOUNCING_ORBIT_JSON).unwrap_or_else(|_| fallback_asset())
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use nativeview_lottie::{LottieAsset, LottieEvalScratch};

    use super::{BOUNCING_ORBIT_JSON, COIN_STAR_BURST_JSON, TRIM_CHECKMARK_MORPH_JSON};

    #[test]
    fn embedded_showcase_assets_parse_and_evaluate_distinct_frames() {
        for (name, json) in [
            ("coin_star_burst", COIN_STAR_BURST_JSON),
            ("trim_checkmark_morph", TRIM_CHECKMARK_MORPH_JSON),
            ("bouncing_orbit", BOUNCING_ORBIT_JSON),
        ] {
            let asset = LottieAsset::from_json(json)
                .unwrap_or_else(|err| panic!("{name} failed to parse: {err}"));
            let mut scratch = LottieEvalScratch::default();
            let snap = |sc: &LottieEvalScratch| {
                let mut out = String::new();
                for cmd in sc.commands() {
                    use std::fmt::Write;
                    let _ = write!(&mut out, "{cmd:?}:{:?};", sc.path_cmds_for(cmd));
                }
                out
            };
            scratch.evaluate_progress(asset.view(), 0.0);
            let snap0 = snap(&scratch);
            scratch.evaluate_progress(asset.view(), 0.5);
            let snap50 = snap(&scratch);
            scratch.evaluate_progress(asset.view(), 1.0);
            let snap100 = snap(&scratch);
            assert!(
                !scratch.commands().is_empty(),
                "{name} produced no draw commands at 100%"
            );
            assert_ne!(snap0, snap50, "{name} 0% and 50% frames must differ");
            assert_ne!(snap50, snap100, "{name} 50% and 100% frames must differ");
        }
    }
}
