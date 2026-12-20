//! Independent, high-resolution cutouts with a shared direction of light.
//! The body, helmet, glove, skis and each bone have their own local axes.
use super::*;
use std::fmt::Write;

const SNOW: &str = r##"
<defs>
  <linearGradient id="snow" x1=".5" y1="0" x2=".38" y2="1">
    <stop stop-color="#f6d3c4"/><stop offset=".22" stop-color="#fff4db"/>
    <stop offset=".5" stop-color="#e2dfed"/><stop offset="1" stop-color="#94a5ca"/>
  </linearGradient>
</defs>
<path fill="url(#snow)" d="M0 486L120 508 222 518 315 545 400 562 518 564 615 586 738 598 820 624 1000 639 1200 673 1270 686 1400 697 1680 748 1730 756 1800 764 1980 807 2200 826V1238H0Z"/>
<g transform="matrix(1 .16 0 1 0 443)">
 <path fill="#fff7de" d="M0 52l300 15 155 -11 165 8 108 4 90 15 290 -14 -32 11 -122 5 -369 3 -233 -4 -320 4z M1200 86l478 -16 -126 10 62 5 -88 6z M990 112l243 -8 313 -1 235 7 -410 5z"/>
 <path fill="#d4ccdf" d="M0 124l530 -2 80 4 -490 4z M660 144l236 -6 138 4 -181 3z M1420 148l398 -19 -22 9 -80 3z M100 161l202 -8 380 8 -270 2z M1880 188l178 -7 142 -10v19z"/>
 <path fill="#9eafd0" opacity=".64" d="M5 299l394 -20 185 5 113 -6 -208 22 -180 22 -100 6 -119 31H0z M590 365l459 -58 79 5 -228 43 135 -15 -149 34 -291 43 -278 25z M997 451l561 -137 -35 23 230 -56 102 12 -382 118 -12 18 -189 91z M1560 600l640 -330v526H0v-99z"/>
 <path fill="#f4f3fb" d="M0 261l593 -16 199 3 -81 5 -420 16z M772 290l292 -16 129 7 -244 11z M1314 260l251 -7 356 12 -477 4z M1378 313l282 -36 65 4 -128 16z M465 362l216 -17 -178 22z"/>
 <path fill="none" stroke="#8c99bc" stroke-width="3" opacity=".42" d="M0 118Q1012 97 2200 123M0 127Q990 103 2200 130M0 213Q1230 191 2200 197M0 226Q1000 202 2200 207"/>
 <path fill="none" stroke="#fff4dc" stroke-width="4" d="M0 116Q1012 95 2200 121M0 210Q1230 188 2200 194M0 223Q1000 199 2200 204"/>
</g>
"##;

const SKIS: &str = r##"
<ellipse cx="142" cy="18" rx="137" ry="6" fill="#4d5485" opacity=".38"/>
<path fill="#242f53" d="M21 5l232 1q19 -1 26 -6 -3 12 -27 12H27z"/>
<path fill="#147c89" d="M1 12l249 1q24 1 37 -9 -4 13 -29 15L20 18Q4 18 1 12Z"/>
<path fill="#192843" d="M7 16l251 1 20 -5 -11 7 -200 1 -54 -1z"/>
<path stroke="#f9d990" stroke-width="3" d="M65 13l33 1M212 14h38"/>
"##;

const BOOTS: &str = r##"
<path fill="#152845" d="M40 0h23l-2 11 15 6 1 9H29l5 -11zM5 4h23l-1 14 17 6v10H0v-7z"/>
<path fill="#ef8242" d="M12 4h12l-1 12 -13 6z M47 1h12l-2 11 -13 4z"/>
<path fill="#fce0ae" d="M8 10h17v3H8zM5 17h20v3H5zM1 29l42 1v2H1zM42 8h18v3H42z"/>
"##;

const JACKET: &str = r##"
<path fill="#152740" d="M26 5L53 2 62 8l-2 16 15 35 -6 17 -6 3 6 18 -25 4 -22 -1 -16 -7 7 -20 -9 -31z"/>
<path fill="#31385a" d="M16 21Q4 23 1 43L0 57l6 8 8 1 16 -28z"/>
<path fill="#f35839" d="M11 89l5 -20 -6 -21 8 -27 -8 -10 -1 -8 41 4 12 14 7 24 -3 18 5 18 -11 8 -20 5 -24 -1z"/>
<path fill="#ac2132" d="M9 5l20 11 -9 9 13 19 -3 18 13 14 -19 -3 16 14 25 -1 -16 9 -27 1 -13 -6 7 -21 -6 -22 7 -25 -8 -9z"/>
<path fill="#fca454" d="M11 4l27 3 12 4 -23 2z M53 16l10 16 2 13 -9 -17z M50 81l15 -6 -13 9z"/>
<path fill="none" stroke="#ffe1af" stroke-width="3" d="M57 15l9 24 -2 23 5 18M14 77l18 5"/>
<path fill="none" stroke="#1e2944" stroke-width="5" d="M21 21Q42 12 51 35L49 59"/>
<path fill="none" stroke="#fbd4a6" stroke-width="2.4" d="M45 62l13 -8"/>
"##;

const HEAD: &str = r##"
<path fill="#1b2643" d="M19 44L12 21 23 8 51 9l8 16 7 11 -5 3 -4 14 -17 1 -2 10 -28 -4z"/>
<path fill="#ffd3a4" d="M46 29l12 -2 8 10 -6 1 -4 8 -9 -4 -5 -9z"/>
<path fill="#efeeea" d="M6 43Q-1 19 15 7 33 -6 51 6L62 18 37 22 29 39 20 49z"/>
<path fill="#9baec7" d="M5 35L7 18 14 8 12 17 20 29 41 23 31 43 19 50 7 45z"/>
<path fill="#273653" d="M4 22L58 13 64 27 40 35 36 29 5 34z"/>
<path fill="#fea847" d="M39 21L58 16l4 10 -15 6 -9 -3z"/>
<path fill="#fff6c6" d="M44 20l10 -2 -8 12 -5 -2z"/>
<path fill="#23324b" d="M16 9l7 -3 6 -2 -4 5zM26 11l9 -5 4 1 -3 4z"/>
<circle cx="27" cy="36" r="8" fill="#465779"/>
<circle cx="27" cy="36" r="4" fill="#26364f"/>
"##;

const PANTS: &str = r##"
<path fill="#15263e" d="M0 7L18 0 40 4 56 3v27l-30 2 -12 2L0 28Z"/>
<path fill="#324669" d="M1 5l18 -5 28 7 9 -2v14l-24 -5 -20 2 -9 -5z"/>
<path fill="#455d7c" d="M7 6L18 2l24 6 -15 1z M24 17l18 2 -2 9 -15 -2z"/>
<path stroke="#e2975a" d="M30 18l11 1" stroke-width="1.8"/>
"##;

const CALF: &str = r##"
<path fill="#182843" d="M0 1L24 4l31 1v21l-16 4 -18 -3 -21 1z"/>
<path fill="#344865" d="M1 4l20 4 16 -2 17 3v6l-31 3 -16 -6z"/>
<path fill="#566b85" d="M15 10l24 -2 -10 4z"/>
<path fill="#efaf71" d="M44 6h5v20h-5z"/>
"##;

const ARM: &str = r##"
<path fill="#f35839" d="M0 5Q6 -2 21 2l23 2v21l-18 -1 -14 3 -12 -7z"/>
<path fill="#ac2132" d="M0 11q9 8 21 6l22 -6 1 13 -24 -1 -9 4 -11 -7z"/>
<path fill="#ffb667" d="M5 5l13 -4 17 3 -15 1z"/>
<path fill="#ffe4ba" d="M15 1l8 1 -2 21 -7 3z"/>
"##;

fn specks(mut seed: u32, n: u32, mut particle: impl FnMut(f64, f64, f64) -> String) -> String {
  let mut out = String::new();
  let mut unit = || {
    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    f64::from(seed >> 8) / 16777216.
  };
  for _ in 0..n {
    out.push_str(&particle(unit(), unit(), unit()));
  }
  out
}

fn ice(s: &str) -> String {
  s.replace("#f35839", "#24a4ae")
    .replace("#ac2132", "#185678")
    .replace("#fca454", "#89e0cd")
    .replace("#ffb667", "#a8eee7")
}

pub(super) fn create(dir: &Path, root: &MediaRoot, batch: &mut Vec<Edit>) -> Result<()> {
  let mut trail = SNOW.to_owned();
  trail.push_str(&specks(877, 450, |u, v, r| {
    let (x, y) = (u * 2200., 670. + 0.16 * (u * 2200. - 1100.) + 420. * v);
    let (w, h) = (4. + 28. * r, 1. + 2. * r);
    format!(r##"<path fill="#fff9e6" opacity=".56" d="M{x:.1} {y:.1}l{w:.1} {h:.1} -3 1z"/>"##)
  }));
  let mut spray = String::from(
    r##"<path fill="#fffaf0" opacity=".82" d="M0 27l70 17 49 4 -20 -7 106 22 -60 3 -86 -9 13 -3z"/>"##,
  );
  write!(
    &mut spray,
    "{}",
    specks(981, 138, |u, v, r| {
      let x = 200. * u;
      let y = 63. - (1. - u) * v * 60.;
      let radius = 0.58 + 1.9 * r;
      format!(r##"<circle fill="#fffef7" cx="{x:.1}" cy="{y:.1}" r="{radius:.1}"/>"##)
    })
  )?;
  let teal = ice(JACKET);
  let teal_arm = ice(ARM);
  for (key, name, w, h, paint) in [
    ("trail", "Sunlit piste", 2200, 1238, trail.as_str()),
    ("boards", "Pair of skis", 288, 30, SKIS),
    ("boots", "Boots and bindings", 79, 35, BOOTS),
    ("poppy", "Vermilion jacket", 76, 102, JACKET),
    ("glacier", "Glacier jacket", 76, 102, &teal),
    ("helmet", "Amber goggles", 67, 64, HEAD),
    ("thigh", "Trousers", 56, 34, PANTS),
    ("calf", "Gaiter", 55, 30, CALF),
    ("sun-arm", "Vermilion shoulder", 44, 27, ARM),
    ("ice-arm", "Glacier shoulder", 44, 27, &teal_arm),
    ("powder", "Snow spray", 205, 69, &spray),
    (
      "knee",
      "Knee pad",
      29,
      29,
      r##"<circle cx="14.5" cy="14.5" r="14.5" fill="#1b2c45"/><path fill="#3a5070" d="M3 12Q14 -4 26 10L24 18 15 15z"/>"##,
    ),
    (
      "shadow-limb",
      "Far leg",
      55,
      25,
      r##"<path fill="#15253e" d="M0 0l27 2 28 2v20H0z"/>"##,
    ),
    (
      "glove",
      "Mittens",
      30,
      30,
      r##"<path fill="#192942" d="M1 13l6 -5 7 1 4 -6 8 2 4 9 -4 9 -10 5 -14 -3z"/><path fill="#e9984b" d="M11 10l8 -6 6 2 1 6 -11 4z"/>"##,
    ),
    (
      "pole",
      "Ski pole",
      160,
      11,
      r##"<path stroke="#1c3047" stroke-width="2.6" d="M0 5.5H160 M150 0v11"/><path stroke="#ffd999" stroke-width="3.2" d="M20 5.5h50"/>"##,
    ),
    (
      "elbow",
      "Elbow guard",
      22,
      22,
      r##"<circle cx="11" cy="11" r="11" fill="#203451"/>"##,
    ),
    (
      "sleeve",
      "Lower sleeve",
      43,
      23,
      r##"<path fill="#1a304b" d="M0 1l43 2v17L0 23z"/><path fill="#426486" d="M0 2h36v7L3 11z"/><path fill="#ffc775" d="M32 2h5v18h-5z"/>"##,
    ),
  ] {
    let scale = if w >= 1000 { 1 } else { 4 };
    let body = format!(r#"<g transform="scale({scale})">{paint}</g>"#);
    art::paint(dir, key, w * scale, h * scale, &body)?;
    batch.push(media(root, key, name, &format!("{key}.png"))?);
  }
  Ok(())
}
