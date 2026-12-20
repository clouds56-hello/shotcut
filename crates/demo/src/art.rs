//! Small vector paintings used to inspect parallax, cut timing and transparency.
use anyhow::{Context, Result};
use std::{fmt::Write, path::Path};

const SKY: &str = r##"
<defs>
 <linearGradient id="sky" x2="0" y2="1">
  <stop stop-color="#394778"/>
  <stop offset=".23" stop-color="#a87795"/>
  <stop offset=".42" stop-color="#ffac88"/>
  <stop offset=".62" stop-color="#ffda9f"/>
  <stop offset="1" stop-color="#bec3d1"/>
 </linearGradient>
 <radialGradient id="sun">
  <stop stop-color="#fff3bc" stop-opacity=".95"/>
  <stop offset=".43" stop-color="#ffbc74" stop-opacity=".60"/>
  <stop offset="1" stop-color="#ff9772" stop-opacity="0"/>
 </radialGradient>
</defs>
<rect width="1600" height="900" fill="url(#sky)"/>
<circle cx="1095" cy="254" r="351" fill="url(#sun)"/>
<circle cx="1095" cy="254" r="108" fill="#fff0b3"/>
<circle cx="1095" cy="254" r="103" fill="#fff7ce"/>
<path d="M0 244l181 4 38 -4 238 14 -265 -2 -192 1z M980 275l103 0 65 6 301 6 -312 3z M740 323l67 -3 335 7 -29 7z" fill="#fed1a8" opacity=".65"/>
<g stroke="#ffe9c8" stroke-width="2" stroke-linecap="round" opacity=".65">
 <path d="M68 141l140 3m13 0h81M878 131h198m-42 6h93m57 51h206M96 323h280m-126 5h198"/>
</g>
"##;

const CLOUDS: &str = r##"
<path fill="#ffd2a7" opacity=".64" d="M27 143l122 -15 88 5 98 -18 117 7 77 20 300 14 -258 14 -283 -14z M950 215l180 -20 79 4 98 -22 158 16 135 2v42l-157 -2 -139 -22 -184 15z"/>
<path fill="#f69787" opacity=".75" d="M0 125l238 8 45 4 183 2 -100 6 -280 -1 -86 -7z M1224 201l178 -12 198 2v9z M615 232l156 -20 94 10 292 15 -340 1z"/>
<path fill="#e28389" opacity=".54" d="M0 190l146 22 117 2 116 16 -379 -7z M1055 311l230 -12 237 19 -385 -2z"/>
"##;

const PEAKS: &str = r##"
<defs>
 <linearGradient id="far" x2="0" y2="1"><stop stop-color="#d89a99"/><stop offset="1" stop-color="#f9c897"/></linearGradient>
 <linearGradient id="ridge" x2=".13" y2="1"><stop stop-color="#74688b"/><stop offset=".55" stop-color="#8c86a2"/><stop offset="1" stop-color="#c5babe"/></linearGradient>
 <linearGradient id="snow" x2="0" y2="1"><stop stop-color="#fff4d6"/><stop offset=".5" stop-color="#ffcfba"/><stop offset="1" stop-color="#f2b4a9"/></linearGradient>
</defs>
<path fill="url(#far)" d="M0 362l163 -31 77 18 38 -26 73 20 49 -20 138 80 80 -10 81 -29 25 9 133 -72 34 16 25 -2 52 49 108 -40 57 14 115 -75 125 31 127 -56v662H0Z"/>
<path fill="#ffdfbd" d="M695 371l132 -61 30 -9 34 16 25 -2 52 49 -71 -24 -5 10 -26 -24 8 11 -23 -12 -83 33 23 -19z M1173 338l115 -75 89 23 -62 -2 7 21 -37 -17 -46 30 -5 -7z"/>
<path fill="url(#ridge)" d="M0 346L107 307 162 333 230 320 323 258 370 249 440 178 485 217 522 224 583 294 611 290 704 387 746 376 838 436 910 391 944 407 1060 368 1141 410 1269 350 1330 300 1420 314 1471 265 1600 242V900H0Z"/>
<path fill="#59577e" d="M0 382L107 307 167 336 233 323 371 249 440 178 374 330 339 357 218 557 101 601 174 480 0 545Z"/>
<path fill="#aa98ae" d="M0 477l196 -103 -45 53 48 -9 -114 73z M174 480l102 -108 48 -45 -78 129z M275 465l105 -108 -43 67 35 -11 -73 116 -96 38z M370 369l62 -156 -23 138 -48 89z"/>
<path fill="url(#snow)" d="M440 178l45 39 37 7 61 70 28 -4 93 97 42 -11 92 60 -61 -11 -24 -18 1 11 -55 -11 52 56 -91 -49 -37 -43 -42 -12 -61 -67 10 61 -50 -64 -12 -44 -35 59 22 -73 -47 85 2 -64 -55 54 15 -35 -65 47 -87 95 58 -83 -29 1 75 -63 47 -9z"/>
<path fill="#fff6dc" d="M440 178l15 30 -21 34 5 -37 -44 43 14 -26z M519 231l62 77 -32 -19z M603 302l68 70 -26 -5z M366 256l-63 63 -36 12z"/>
<path fill="#f8bda9" d="M455 266l31 51 18 8 51 70 -72 -53z M556 327l71 49 84 110 -54 -32 -45 -69 -21 6z M464 351l77 89 -30 -11 -8 -26z"/>
<path fill="#6d6b91" d="M1600 242l-129 23 -51 49 -90 -14 -61 50 -128 60 -81 -42 -98 34 -113 111 104 -40 114 16 94 80 439 -42z"/>
<path fill="url(#snow)" d="M1600 242l-129 23 -51 49 -90 -14 -61 50 -128 60 93 -23 104 -54 -14 41 48 -34 84 8 -44 -18 72 -27 50 -35z M1060 368l-95 36 -100 85 99 -57 38 3 -26 -17 59 -18 51 36 -13 -42 68 16z"/>
<path fill="#c8b6bc" d="M0 603l135 -43 104 -1 88 -39 158 -12 116 -38 99 60 72 -12 144 27 102 -51 65 22 109 -3 111 -61 297 -44v492H0z"/>
"##;

const CAR: &str = r##"
<defs>
  <linearGradient id="paint" x2=".15" y2="1"><stop stop-color="#ff754f"/><stop offset=".3" stop-color="#f44431"/><stop offset=".82" stop-color="#c92026"/><stop offset="1" stop-color="#8a1927"/></linearGradient>
  <linearGradient id="glass" x2="0" y2="1"><stop stop-color="#172e4b"/><stop offset=".45" stop-color="#325773"/><stop offset="1" stop-color="#7192a1"/></linearGradient>
</defs>
<path d="M133 11l117 13 -4 13 -41 -4 -15 42 0 25" stroke="#132b40" stroke-linejoin="round" fill="none" stroke-width="13"/>
<path d="M191 39l-10 34v31" stroke="#63718a" stroke-width="3" fill="none"/>
<g fill="#172c40"><circle cx="150" cy="12" r="11"/><circle cx="234" cy="21" r="11"/><rect x="159" y="82" width="73" height="27" rx="7"/></g>
<path fill="#1d283a" d="M50 118l22 -15 210 -9 56 9 17 19 -2 14 -303 5z M61 328l237 1 27 -47 11 58 -27 28 -226 7 -29 -24z"/>
<path fill="url(#paint)" stroke="#93192a" stroke-width="4" d="M54 119L276 108 342 120Q373 143 372 244L355 327Q347 354 308 358L86 364Q56 357 49 331L31 244Q29 139 54 119Z"/>
<path fill="#f97850" d="M54 123l219 -11 65 10 -64 1 -225 12z"/>
<path fill="#122c40" d="M56 144Q42 154 46 250L55 280 279 274 350 254Q360 156 336 136L277 128Z"/>
<path fill="url(#glass)" d="M64 153l45 -3 -1 116 -47 2Q47 180 64 153z M120 149l66 -4 -1 119 -65 2z M198 144l69 -4 2 120 -71 4z M286 139l47 8q19 14 11 102l-54 10z"/>
<path fill="#ffcf9a" opacity=".85" d="M282 137l53 13 7 21 -19 32 -5 -18 -31 22z"/>
<path fill="#e4f4ee" opacity=".28" d="M65 157l42 -3 -46 75 -6 -22z M126 151l33 -2 -39 64v-44z M200 149l55 -3 -57 90z M266 164l-49 95 18 -1 32 -67z"/>
<path fill="#162b3b" d="M120 267l2 -26 9 -29 17 -6 4 -28 20 1 2 29 11 9 1 48z M212 263l-2 -35 16 -12 -2 -22 16 -7 9 8 -1 21 21 10 1 34z"/>
<circle cx="161" cy="191" r="17" fill="#1b3145"/>
<circle cx="235" cy="202" r="14" fill="#1b3145"/>
<path d="M116 144l-1 208m76 -212l3 212m82 -222l9 218" stroke="#621526" stroke-width="5" fill="none"/>
<path d="M52 283l223 -6 81 -15 -2 8 -77 17 -223 6Z" fill="#fff1cf"/>
<path d="M130 305l41 -2m41 -1l44 -2" stroke="#232b39" stroke-width="7" stroke-linecap="round"/>
<path fill="none" stroke="#fbe8c2" stroke-width="5" d="M301 299l6 -10 8 6 7 -12 15 10 M302 302l34 -5"/>
<path fill="#74152a" d="M56 327l14 19 208 -3 62 -14 8 -11 -36 31 -227 8z"/>
<path d="M38 236l13 79m298 -173l8 36" stroke="#ffae7b" stroke-width="4" stroke-linecap="round"/>
"##;

struct Rand(u32);
impl Rand {
  fn next(&mut self) -> f32 {
    self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
    (self.0 >> 12) as f32 / 1048576.
  }
}

fn forest() -> String {
  let mut s = String::new();
  let mut rng = Rand(7921);
  for (layer, color) in ["#807e9a", "#536783", "#304b67", "#1b364d", "#12283d"]
    .iter()
    .enumerate()
  {
    let t = layer as f32;
    let count = 240 - layer * 41;
    let mut path = String::new();
    write!(path, "M-80 980").unwrap();
    for i in 0..=count {
      let x = (i as f32 / count as f32) * 1720. - 60.;
      let u = x / 1600.;
      let y =
        545. + t * 95. + 68. * (u * 5.1 + t).sin() - 220. * (u - 0.5).abs() + rng.next() * 11.;
      write!(path, "L{x:.1} {y:.1}").unwrap();
      let h = (12. + t * t * 8.) * (0.4 + rng.next() * 1.15);
      let w = h * (0.13 + 0.1 * rng.next());
      write!(s,r#"<path fill="{color}" transform="translate({x:.1} {y:.1}) scale({w:.2} {h:.2})" d="M0 -1l0.38 .32 -.15 -.03 .45 .36 -.22 -.04 .54 .37 -2 0 .52 -.35 -.21 .04 .48 -.41 -.15 .05z"/>"#).unwrap();
    }
    write!(s, r#"<path fill="{color}" d="{path}L1680 980Z"/>"#).unwrap();
  }
  s
}

fn cables() -> String {
  String::from(
    r##"<path d="M-20 154.8L1620 335.2" fill="none" stroke="#16293d" stroke-width="6"/>
  <path d="M-20 150L1620 330.4" fill="none" stroke="#5d4053" stroke-width="1.4"/>
  <path d="M-20 223L1620 381" fill="none" stroke="#3c394f" stroke-width="2.5"/>
  <g transform="translate(166 175)">
    <path fill="#29354c" d="M-21 3h37L41 471h-87z"/>
    <path fill="#62728b" d="M-13 3h12L-10 460h-21z"/>
    <path fill="#1a324a" d="M-72 -8l122 13 25 62 -128 -12z"/>
    <path d="M-54 0l98 12 20 44 -110 -10z" fill="none" stroke="#a38b96" stroke-width="7"/>
    <path fill="#1a324a" d="M-65 -11l132 14 -1 11 -134 -15z"/>
    <path stroke="#27374f" stroke-width="9" d="M-59 4l44 43 47 -31 32 40" fill="none"/>
  </g>"##,
  )
}

pub fn generate(root: &Path, lift: bool) -> Result<()> {
  let mut sky = SKY.to_string();
  let mut rand = Rand(100);
  for _ in 0..145 {
    let x = rand.next() * 1600.;
    let y = rand.next() * 260.;
    let r = 0.4 + rand.next() * 1.35;
    write!(
      sky,
      r##"<circle fill="#fff5de" opacity=".61" cx="{x}" cy="{y}" r="{r}"/>"##
    )?;
  }
  for (name, w, h, body) in [
    ("sky", 1600, 900, sky),
    ("clouds", 1600, 900, CLOUDS.to_owned()),
    ("peaks", 1600, 900, PEAKS.to_owned()),
    ("forest", 1600, 900, forest()),
  ] {
    paint(root, name, w, h, &body)?;
  }
  if lift {
    paint(root, "cables", 1600, 900, &cables())?;
    paint(root, "cabin", 400, 380, CAR)?;
  }
  Ok(())
}

pub(super) fn paint(root: &Path, name: &str, w: u32, h: u32, body: &str) -> Result<()> {
  let xml = format!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#
  );
  let tree = resvg::usvg::Tree::from_str(&xml, &resvg::usvg::Options::default())?;
  let mut map = tiny_skia::Pixmap::new(w, h).context("cannot allocate the painting")?;
  resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
  map.save_png(root.join(format!("{name}.png")))?;
  Ok(())
}
