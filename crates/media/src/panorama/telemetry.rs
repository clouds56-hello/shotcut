//! Read only the camera geometry and orientation fields of DJI messages.
//! Unknown fields (including device identity and location) stay opaque.
use anyhow::{Context, Result, bail, ensure};
use review_render::Fisheye;

fn take<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
  let (value, tail) = rest.split_at_checked(n).context("truncated OSV metadata")?;
  *rest = tail;
  Ok(value)
}

fn varint(rest: &mut &[u8]) -> Result<u64> {
  let mut n = 0;
  for shift in (0..64).step_by(7) {
    let byte = take(rest, 1)?[0];
    ensure!(shift != 63 || byte <= 1, "invalid OSV metadata integer");
    n |= u64::from(byte & 127) << shift;
    if byte < 128 {
      return Ok(n);
    }
  }
  bail!("invalid OSV metadata integer")
}

#[derive(Clone, Copy)]
struct Message<'a>(&'a [u8]);
impl<'a> Message<'a> {
  /// Borrow one field, including repeated pose samples. Wire-zero payloads
  /// retain the encoded integer until the caller asks for the clock.
  fn next(rest: &mut &'a [u8]) -> Result<(u64, u64, &'a [u8])> {
    let tag = varint(rest)?;
    ensure!(tag >> 3 != 0, "invalid OSV metadata tag");
    let ty = tag & 7;
    let data = match ty {
      0 => {
        let before = *rest;
        varint(rest)?;
        &before[..before.len() - rest.len()]
      }
      1 => take(rest, 8)?,
      2 => {
        let n = usize::try_from(varint(rest)?)?;
        take(rest, n)?
      }
      5 => take(rest, 4)?,
      _ => bail!("unknown OSV metadata encoding"),
    };
    Ok((tag >> 3, ty, data))
  }

  fn find(self, id: u64, wire: u64) -> Result<Option<&'a [u8]>> {
    let mut rest = self.0;
    while !rest.is_empty() {
      let (field, ty, data) = Self::next(&mut rest)?;
      if field == id {
        ensure!(ty == wire, "unexpected OSV metadata field type");
        return Ok(Some(data));
      }
    }
    Ok(None)
  }
  fn node(self, id: u64) -> Result<Self> {
    Ok(Self(
      self
        .find(id, 2)?
        .context("missing OSV calibration or attitude")?,
    ))
  }
  fn scalar(self, id: u64) -> Result<f32> {
    let Some(bytes) = self.find(id, 5)? else {
      return Ok(0.);
    };
    Ok(f32::from_le_bytes(bytes.try_into()?))
  }
  fn quat(self) -> Result<[f32; 4]> {
    let q = [
      self.scalar(1)?,
      self.scalar(2)?,
      self.scalar(3)?,
      self.scalar(4)?,
    ];
    let length = q.iter().map(|x| x * x).sum::<f32>();
    ensure!((0.8..1.2).contains(&length), "invalid OSV orientation");
    Ok(q)
  }
  fn packed<const N: usize>(self, id: u64) -> Result<Option<[f32; N]>> {
    let Some(mut data) = self.find(id, 2)? else {
      return Ok(None);
    };
    ensure!(data.len() == N * 4, "invalid OSV calibration vector");
    let mut result = [0.; N];
    for n in &mut result {
      *n = f32::from_le_bytes(take(&mut data, 4)?.try_into()?);
    }
    Ok(Some(result))
  }
  fn lens(self) -> Result<Fisheye> {
    let w = self.scalar(10)?;
    let h = self.scalar(11)?;
    ensure!(
      w > 0. && h == w && w.is_finite(),
      "expected square OSV lens calibration"
    );
    let lens = Fisheye {
      focal: [self.scalar(1)? / w, self.scalar(2)? / h],
      center: [self.scalar(3)? / w, self.scalar(4)? / h],
      radial: [
        self.scalar(5)?,
        self.scalar(6)?,
        self.scalar(7)?,
        self.scalar(8)?,
        self.scalar(15)?,
      ],
      tangential: self.packed(20)?.unwrap_or_default(),
      rotation: match self.find(28, 2)? {
        Some(raw) => Message(raw).quat()?,
        None => self.packed(21)?.context("missing OSV lens rotation")?,
      },
    };
    lens.validate()?;
    Ok(lens)
  }
}

fn samples(data: &[u8]) -> Result<Message<'_>> {
  Message(data).node(3)?.node(3)?.node(2)?.node(1)
}

pub(super) fn motion_time(data: &[u8]) -> Result<u64> {
  let mut timestamp = samples(data)?
    .find(1, 0)?
    .context("missing OSV motion timestamp")?;
  varint(&mut timestamp)
}

pub(super) fn motion(data: &[u8]) -> Result<Vec<[f32; 4]>> {
  let mut rest = samples(data)?.0;
  let mut rotations = vec![];
  while !rest.is_empty() {
    let (id, wire, bytes) = Message::next(&mut rest)?;
    if id == 3 {
      ensure!(wire == 2, "invalid OSV motion sample");
      rotations.push(Message(bytes).quat()?);
    }
  }
  ensure!(rotations.len() >= 2, "missing high-rate OSV motion samples");
  Ok(rotations)
}

pub(super) fn attitude(data: &[u8]) -> Result<[f32; 4]> {
  Message(data).node(3)?.node(2)?.node(9)?.quat()
}

pub(super) fn optics(data: &[u8]) -> Result<[Fisheye; 2]> {
  let calibration = Message(data).node(2)?.node(6)?;
  let pair = |i| -> Result<_> {
    Ok([
      calibration.node(i)?.lens()?,
      calibration.node(i + 1)?.lens()?,
    ])
  };
  pair(1)
    .or_else(|_| pair(11))
    .context("missing OSV lens calibration")
}
