//! The clock in a camera filename is a local reading with no offset.
//! Keep it separate from the embedded creation timestamp, even if the
//! two appear to agree. A copy or edit can change either independently.
use time::Date;

/// Accept one complete, unambiguous date and time, delimited by non-digits.
/// Reject malformed dates and long serial numbers instead of taking a prefix.
pub(super) fn read(name: &str) -> Option<String> {
  let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
  let mut stamps = stem
    .match_indices(|c: char| c.is_ascii_digit())
    .filter(|(i, _)| *i == 0 || !stem.as_bytes()[i - 1].is_ascii_digit())
    .filter_map(|(i, _)| parse(&stem[i..]));
  let stamp = stamps.next()?;
  stamps.next().is_none().then_some(stamp)
}

fn parse(s: &str) -> Option<String> {
  let bytes = s.as_bytes();
  let date_split = bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-');
  let date_end = if date_split { 10 } else { 8 };
  let clock = match bytes.get(date_end)? {
    b'T' | b'_' | b'-' | b' ' => date_end + 1,
    b'0'..=b'9' if !date_split => date_end,
    _ => return None,
  };
  let step = match bytes.get(clock + 2)? {
    b':' | b'-' | b'.' if bytes.get(clock + 5) == bytes.get(clock + 2) => 3,
    b'0'..=b'9' => 2,
    _ => return None,
  };
  let end = clock + 2 * step + 2;
  if bytes.get(end).is_some_and(u8::is_ascii_digit) {
    return None;
  }
  let pair = |at| {
    let digits = s.get(at..at + 2)?;
    if !digits.bytes().all(|d| d.is_ascii_digit()) {
      return None;
    }
    digits.parse::<u8>().ok()
  };
  let year = i32::from(pair(0)?) * 100 + i32::from(pair(2)?);
  if year == 0 {
    return None;
  }
  let month = pair(if date_split { 5 } else { 4 })?.try_into().ok()?;
  let date = Date::from_calendar_date(year, month, pair(date_end - 2)?).ok()?;
  let t = date
    .with_hms(pair(clock)?, pair(clock + step)?, pair(clock + step * 2)?)
    .ok()?;
  Some(format!(
    "{} {:02}:{:02}:{:02}",
    date,
    t.hour(),
    t.minute(),
    t.second()
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parses_camera_names_without_converting_to_a_time_zone() {
    for name in [
      "CAM_20240229143205_003.MP4",
      "20240229_143205.mov",
      "take-2024-02-29T14:32:05.mp4",
      "video 2024-02-29 14.32.05.MOV",
      "🌄_20240229-14-32-05.mp4",
    ] {
      assert_eq!(read(name).as_deref(), Some("2024-02-29 14:32:05"), "{name}");
    }
  }

  #[test]
  fn invalid_incomplete_or_ambiguous_values_are_unknown() {
    for name in [
      "camera.mp4",
      "cam_00000101000000.mp4",
      "sequence_12345.mov",
      "cam_20230229_123456.mov",
      "cam_20240101246000.mp4",
      "case_20240101123059999.mp4",
      "0020240101123059.mov",
      "file_20240101_12-30.mp4",
      "20240229143205_20240229143105.mov",
      "clip_20240101_🌄.mp4",
      "cam_20240101_take_123456.mov",
      "20240101_+30000.m4v",
    ] {
      assert!(read(name).is_none(), "{name}");
    }
  }
}
