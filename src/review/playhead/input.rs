//! Source time is elapsed recording time. Output time is a frame address.
//! Keep relative arithmetic on the appropriate clock until the final seek.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) enum Scale {
  Source,
  Output,
}

fn signed(text: &str) -> (&str, &str) {
  if text.starts_with(['+', '-']) {
    text.split_at(1)
  } else {
    ("", text)
  }
}

fn field(text: &str, max: Option<u64>) -> Option<u64> {
  if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
    return None;
  }
  let value = text.parse().ok()?;
  (max.is_none_or(|limit| value < limit)).then_some(value)
}

fn source_value(text: &str) -> Option<u64> {
  let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
  if fraction.len() > 3 || whole.is_empty() && fraction.is_empty() {
    return None;
  }
  let mut parts = whole.rsplit(':');
  let seconds = parts.next()?;
  let minutes = parts.next();
  let hours = parts.next();
  if parts.next().is_some()
    || minutes.is_some() && seconds.len() != 2
    || hours.is_some() && minutes?.len() != 2
  {
    return None;
  }
  let h = field(hours.unwrap_or("0"), None)?;
  let m = field(minutes.unwrap_or("0"), Some(60))?;
  let s = if whole.is_empty() {
    0
  } else {
    field(seconds, Some(60))?
  };
  let ms = field(&format!("{fraction:0<3}"), None)?;
  h.checked_mul(3_600_000)?
    .checked_add(m * 60_000 + s * 1_000 + ms)
}

impl Scale {
  pub(super) fn display(self, ms: u64) -> String {
    match self {
      Self::Output => format(ms),
      Self::Source => format_time(ms),
    }
  }

  // Like a timecode keypad, an unpunctuated entry fills from the right.
  // Preserve separators when typing or pasting a formatted clock reading.
  pub(super) fn expand(self, text: &str) -> String {
    let (sign, digits) = signed(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
      return text.to_owned();
    }
    match self {
      Self::Output => {
        let s = format!("{digits:0>8}");
        let h = s.len() - 6;
        format!(
          "{sign}{}:{}:{}:{}",
          &s[..h],
          &s[h..h + 2],
          &s[h + 2..h + 4],
          &s[h + 4..]
        )
      }
      Self::Source => {
        let s = format!("{digits:0>7}");
        let h = s.len() - 7;
        let hours = if h > 0 {
          format!("{}:", &s[..h])
        } else {
          String::new()
        };
        format!(
          "{sign}{hours}{}:{}.{}",
          &s[h..h + 2],
          &s[h + 2..h + 4],
          &s[h + 4..]
        )
      }
    }
  }

  pub(in crate::review) fn resolve(self, value: &str, origin: u64) -> Option<u64> {
    let (sign, time) = signed(value);
    let offset = match self {
      Self::Output => parse(time)?,
      Self::Source => source_value(time)?,
    };
    if sign.is_empty() {
      return Some(offset);
    }
    let shift = |base: u64, delta| {
      if sign == "+" {
        base.checked_add(delta)
      } else {
        base.checked_sub(delta)
      }
    };
    match self {
      Self::Source => shift(origin, offset),
      // One frame after 66 ms at 30 fps is 100 ms, not 99 ms.
      Self::Output => {
        let frame = shift(frame_at(origin), frame_at(offset))?;
        let ms = frame_start(frame);
        (frame_at(ms) == frame).then_some(ms)
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::Scale::*;

  #[test]
  fn source_clock_round_trips_milliseconds_and_hour_boundaries() {
    for ms in [
      0,
      1,
      39,
      59_999,
      60_000,
      3_599_999,
      3_600_000,
      36_222_456,
      u64::MAX,
    ] {
      let text = Source.display(ms);
      assert_eq!(Source.resolve(&text, 0), Some(ms));
      let digits: String = text.chars().filter(char::is_ascii_digit).collect();
      assert_eq!(Source.expand(&digits), text);
    }
    assert_eq!(Source.expand("123"), "00:00.123");
    assert_eq!(Output.expand("123"), "00:00:01:23");
    assert_eq!(Source.resolve("1:02.3", 0), Some(62_300));
    assert_eq!(Source.resolve("2.05", 0), Some(2050));
    assert_eq!(Source.resolve("+.05", 900), Some(950));
    assert_eq!(Source.resolve("-0.5", 900), Some(400));
    for text in [
      "",
      ".",
      "+",
      "--0.1",
      "60:00.000",
      "00:60.000",
      "1:2:00.000",
      "00:00:00:20",
      "2..1",
      "2.0000",
      "00:1",
      "01:00.2x",
      "18446744073709551615:00:00.000",
    ] {
      assert_eq!(Source.resolve(text, 0), None, "{text}");
    }
    assert_eq!(Source.resolve("-0.1", 99), None);
    assert_eq!(Source.resolve("+0.1", u64::MAX), None);
  }

  #[test]
  fn signed_output_seeks_move_in_frames_from_the_displayed_frame() {
    assert_eq!(Output.resolve(&Output.expand("+1"), 66), Some(100));
    assert_eq!(Output.resolve(&Output.expand("-1"), 100), Some(66));
    assert_eq!(Output.resolve(&Output.expand("-1"), 32), None);
    assert_eq!(Output.resolve("+00:00:01:00", 189), Some(1166));
    assert_eq!(Output.resolve("+00:00:00:30", 0), None);
    assert_eq!(Output.resolve("+00:00:00:01", u64::MAX), None);
  }
}
