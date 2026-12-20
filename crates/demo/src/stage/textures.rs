use super::*;
use std::fmt::Write;

pub(super) fn make(dir: &Path) -> Result<()> {
  let mut sky = String::from(
    r##"
    <defs>
      <linearGradient id="night" x2="0" y2="1">
        <stop stop-color="#070e33"/>
        <stop offset=".38" stop-color="#192d5d"/>
        <stop offset=".55" stop-color="#345384"/>
        <stop offset=".68" stop-color="#745f92"/>
        <stop offset=".76" stop-color="#c27b93"/>
        <stop offset=".87" stop-color="#494978"/>
        <stop offset="1" stop-color="#1a2744"/>
      </linearGradient>
      <radialGradient id="glow">
        <stop stop-color="#ffa480" stop-opacity=".88"/>
        <stop offset="1" stop-color="#f68984" stop-opacity="0"/>
      </radialGradient>
    </defs>
    <rect width="2440" height="1440" fill="url(#night)"/>
    <ellipse cx="1510" cy="965" rx="750" ry="440" fill="url(#glow)"/>
  "##,
  );
  let mut state = 2277_u32;
  let mut next = || {
    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    f64::from(state) / f64::from(u32::MAX)
  };
  for _ in 0..1250 {
    let (x, y, r, opacity) = (
      next() * 2440.,
      next() * 1260.,
      next().powi(5) * 1.82 + 0.48,
      next() * 0.74 + 0.12,
    );
    write!(
      sky,
      r##"<circle cx="{x}" cy="{y}" r="{r}" opacity="{opacity}" fill="#fff4d1"/>"##
    )?;
    if r > 2.1 {
      write!(
        sky,
        r##"<path d="M{x} {y}m0 -6v12m-5 -6h10" opacity="{opacity}" stroke="#fff0b4"/>"##
      )?;
    }
  }
  art::paint(dir, "dusk", 2440, 1440, &sky)?;
  music::generate(dir)?;
  Ok(())
}
