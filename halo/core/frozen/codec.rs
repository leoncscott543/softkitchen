//! Fixed-cost scalar access. A page chooses the narrowest supported
//! unsigned delta or keeps the original width for high-entropy values.
use super::{Field, ROWS};
use std::io::{self, Write};

pub(super) const FIELDS: [Field; 9] = [
    Field::Kind,
    Field::Evidence,
    Field::Relation,
    Field::Name,
    Field::Type,
    Field::X,
    Field::Y,
    Field::Z,
    Field::Nanos,
];
const RAMP: u8 = 255;
const TWO: u8 = 254;
pub(super) const NEXT: usize = FIELDS.len();

pub(super) fn encode(
    out: &mut impl Write,
    rows: usize,
    value: impl Fn(usize) -> u64,
) -> io::Result<()> {
    debug_assert!((1..=ROWS).contains(&rows));
    let first = value(0);
    let (mut lo, mut hi) = (first, first);
    let mut consecutive = true;
    let second = value(1.min(rows - 1));
    let mut alternating = true;
    let mut split = 0;
    let mut other = first;
    let mut two_runs = true;
    for i in 1..rows {
        let v = value(i);
        lo = lo.min(v);
        hi = hi.max(v);
        consecutive &= first.checked_add(i as u64) == Some(v);
        alternating &= v == if i % 2 == 0 { first } else { second };
        if split == 0 && v != first {
            split = i;
            other = v;
        }
        two_runs &= v == other;
    }
    let width: u8 = match hi - lo {
        0 => 0,
        _ if consecutive => RAMP,
        1 => 1,
        2..=3 => 2,
        4..=15 => 4,
        16..=255 => 8,
        256..=65535 => 16,
        65536..=0xffff_ffff => 32,
        _ => 64,
    };
    let n = (rows * width as usize).div_ceil(8);
    // A series batch may straddle a page. An instruction often alternates
    // with its range link. Preserve both patterns without expanding a bitmap.
    if !matches!(width, 0 | RAMP) && n > 10 && (two_runs || alternating) {
        out.write_all(&first.to_le_bytes())?;
        out.write_all(&[TWO])?;
        let (turn, b) = if alternating {
            (0, second)
        } else {
            (split as u16, other)
        };
        out.write_all(&turn.to_le_bytes())?;
        return out.write_all(&b.to_le_bytes());
    }
    out.write_all(&lo.to_le_bytes())?;
    out.write_all(&[width])?;
    if matches!(width, 0 | RAMP) {
        return Ok(());
    }
    let mut scratch = [0u8; ROWS * 8];
    let dst = &mut scratch[..n];
    match width {
        1 | 2 | 4 => {
            let group = 8 / width as usize;
            for i in 0..rows {
                dst[i / group] |= ((value(i) - lo) as u8) << (i % group * width as usize);
            }
        }
        8 => {
            for (i, d) in dst.iter_mut().enumerate() {
                *d = (value(i) - lo) as u8;
            }
        }
        _ => {
            for (i, chunk) in dst.chunks_exact_mut(width as usize / 8).enumerate() {
                chunk.copy_from_slice(&(value(i) - lo).to_le_bytes()[..chunk.len()]);
            }
        }
    }
    out.write_all(dst)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Column<'a> {
    base: u64,
    width: u8,
    bytes: &'a [u8],
}
impl<'a> Column<'a> {
    fn read(src: &mut &'a [u8], rows: usize) -> Option<Self> {
        let (header, tail) = src.split_at_checked(9)?;
        let base = u64::from_le_bytes(header[..8].try_into().ok()?);
        let width = header[8];
        let len = match width {
            0 | RAMP => 0,
            TWO => 10,
            1 | 2 | 4 | 8 | 16 | 32 | 64 => (rows * width as usize).div_ceil(8),
            _ => return None,
        };
        let (bytes, rest) = tail.split_at_checked(len)?;
        if width == TWO && u16::from_le_bytes(bytes[..2].try_into().ok()?) as usize >= rows {
            return None;
        }
        *src = rest;
        Some(Self { base, width, bytes })
    }

    #[inline]
    pub fn value(self, i: usize) -> u64 {
        let b = self.bytes;
        let delta = match self.width {
            0 => 0,
            RAMP => i as u64,
            TWO => {
                let split = self.split();
                let second = if split == 0 { i % 2 == 1 } else { i >= split };
                return if second { self.other() } else { self.base };
            }
            1 | 2 | 4 => {
                let w = self.width as usize;
                u64::from((b[i * w / 8] >> (i * w % 8)) & ((1 << w) - 1))
            }
            8 => b[i].into(),
            16 => u16::from_le_bytes(b[2 * i..][..2].try_into().unwrap()).into(),
            32 => u32::from_le_bytes(b[4 * i..][..4].try_into().unwrap()).into(),
            64 => u64::from_le_bytes(b[8 * i..][..8].try_into().unwrap()),
            _ => unreachable!(),
        };
        self.base.wrapping_add(delta)
    }

    pub fn admits(self, want: u64, rows: usize) -> bool {
        let limit = match self.width {
            RAMP => rows as u64 - 1,
            TWO => return want == self.base || want == self.other(),
            64 => u64::MAX,
            w => (1u64 << w) - 1,
        };
        want >= self.base && want - self.base <= limit
    }

    fn split(self) -> usize {
        u16::from_le_bytes(self.bytes[..2].try_into().unwrap()) as usize
    }
    fn other(self) -> u64 {
        u64::from_le_bytes(self.bytes[2..].try_into().unwrap())
    }
    pub fn periodic(self) -> bool {
        self.width == 0 || self.width == TWO && self.split() == 0
    }
    pub fn mask(self, want: u64) -> u8 {
        debug_assert!(self.periodic());
        u8::from(self.base == want) | (u8::from(self.value(1) == want) << 1)
    }
}

pub(super) struct Page<'a>(pub [Column<'a>; NEXT + 1]);

impl<'a> Page<'a> {
    pub fn open(mut src: &'a [u8], rows: usize) -> Option<Self> {
        let mut columns = [Column::default(); NEXT + 1];
        for col in &mut columns {
            *col = Column::read(&mut src, rows)?;
        }
        src.is_empty().then_some(Self(columns))
    }
    #[inline]
    pub fn at(&self, f: Field, i: usize) -> u64 {
        self.0[f as usize].value(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_distinct_values_keep_their_physical_order() {
        for turn in [0, 1, 525, 1023] {
            let value = |i| {
                if (turn == 0 && i % 2 == 1) || (turn != 0 && i >= turn) {
                    7u64
                } else {
                    u64::MAX
                }
            };
            let mut bytes = Vec::new();
            encode(&mut bytes, ROWS, value).unwrap();
            assert_eq!(bytes.len(), 19);
            let c = Column::read(&mut &*bytes, ROWS).unwrap();
            assert_eq!(c.periodic(), turn == 0);
            for i in 0..ROWS {
                assert_eq!(c.value(i), value(i));
            }
        }
    }

    #[test]
    fn all_widths_random_access_and_tails() {
        for rows in [1, 2, 7, 8, 9, 211, 1024] {
            for mask in [0u64, 1, 3, 7, 15, 31, 255, 65535, 0xffff_ffff, u64::MAX] {
                for f in [0u64, u64::MAX - mask] {
                    let value =
                        |i: usize| f + ((i as u64).wrapping_mul(0xa553_5ac4_9523_332d) & mask);
                    let mut bytes = Vec::new();
                    encode(&mut bytes, rows, value).unwrap();
                    let mut data = bytes.as_slice();
                    let c = Column::read(&mut data, rows).unwrap();
                    assert!(data.is_empty());
                    for i in (0..rows).rev() {
                        assert_eq!(c.value(i), value(i));
                        assert!(c.admits(value(i), rows));
                    }
                }
            }
        }
        let mut bytes = Vec::new();
        encode(&mut bytes, 1024, |i| 200 + i as u64).unwrap();
        assert_eq!(bytes.len(), 9);
        assert_eq!(Column::read(&mut &*bytes, 1024).unwrap().value(1023), 1223);
    }
}
