//! Finished files are kept as gzip (RFC 1952), so `gzcat` reads them too.
//! Both directions work in small pieces: a day of minutes takes megabytes,
//! and the recorder must stay small.

use std::io::{self, BufRead, Read, Write};

use miniz_oxide::deflate::core::{CompressorOxide, create_comp_flags_from_zip_params};
use miniz_oxide::deflate::stream::deflate;
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

/// Deflate, no name, no time, "unknown" system.
const HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
/// The checksum and the length at the end of a member.
pub(super) const TRAILER: usize = 8;
/// Level 9 takes twice as long to save another 6 %.
const LEVEL: i32 = 6;
const PIECE: usize = 32 * 1024;

/// The end of a gzip member: what it must unpack to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Sum {
    crc: u32,
    /// Modulo 2³².
    length: u32,
}

impl Sum {
    pub(super) fn add(&mut self, bytes: &[u8]) {
        self.crc = crc32(self.crc, bytes);
        // Wrapping is what the format asks for.
        self.length = self.length.wrapping_add(bytes.len() as u32);
    }

    pub(super) fn of(mut from: impl Read) -> io::Result<Self> {
        let mut sum = Self::default();
        let mut piece = vec![0; PIECE];
        loop {
            match from.read(&mut piece)? {
                0 => return Ok(sum),
                n => sum.add(&piece[..n]),
            }
        }
    }

    pub(super) fn from_trailer(bytes: [u8; TRAILER]) -> Self {
        let [a, b, c, d, e, f, g, h] = bytes;
        Self {
            crc: u32::from_le_bytes([a, b, c, d]),
            length: u32::from_le_bytes([e, f, g, h]),
        }
    }

    fn trailer(self) -> [u8; TRAILER] {
        let mut bytes = [0; TRAILER];
        bytes[..4].copy_from_slice(&self.crc.to_le_bytes());
        bytes[4..].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }
}

/// Writes all of `from` as one gzip member. Members can follow each other.
pub(super) fn compress(from: &mut impl Read, to: &mut impl Write) -> io::Result<Sum> {
    to.write_all(&HEADER)?;
    // No window bits: the bare format, without zlib's own header.
    let flags = create_comp_flags_from_zip_params(LEVEL, 0, 0);
    let mut state = Box::new(CompressorOxide::new(flags));
    let mut sum = Sum::default();
    let (mut input, mut output) = (vec![0; PIECE], vec![0; PIECE]);
    loop {
        let read = from.read(&mut input)?;
        sum.add(&input[..read]);
        let flush = if read == 0 {
            MZFlush::Finish
        } else {
            MZFlush::None
        };
        let mut left = &input[..read];
        loop {
            let done = deflate(&mut state, left, &mut output, flush);
            left = &left[done.bytes_consumed..];
            to.write_all(&output[..done.bytes_written])?;
            match done.status {
                Ok(MZStatus::StreamEnd) => {
                    to.write_all(&sum.trailer())?;
                    return Ok(sum);
                }
                // It keeps what it was given until it has more.
                Ok(_) | Err(MZError::Buf) if left.is_empty() && read > 0 => break,
                Ok(_) => {}
                Err(e) => return Err(io::Error::other(format!("can't compress: {e:?}"))),
            }
        }
    }
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("damaged gzip: {what}"))
}

/// Unpacks one member after the other.
pub(super) struct Decoder<R> {
    from: R,
    state: Box<InflateState>,
    /// The member being read; `None` between members.
    member: Option<Sum>,
}

impl<R: BufRead> Decoder<R> {
    pub(super) fn new(from: R) -> Self {
        Self {
            from,
            state: InflateState::new_boxed(DataFormat::Raw),
            member: None,
        }
    }

    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.from.read_exact(&mut bytes).map(|()| bytes)
    }

    /// False at the end of the file.
    fn next_member(&mut self) -> io::Result<bool> {
        if self.from.fill_buf()?.is_empty() {
            return Ok(false);
        }
        let header: [u8; HEADER.len()] = self.take()?;
        // Only what Metron writes: without a name or other extras.
        if header[..4] != HEADER[..4] {
            return Err(damaged("not from Metron"));
        }
        self.state.reset(DataFormat::Raw);
        self.member = Some(Sum::default());
        Ok(true)
    }
}

impl<R: BufRead> Read for Decoder<R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if to.is_empty() {
            return Ok(0);
        }
        loop {
            if self.member.is_none() && !self.next_member()? {
                return Ok(0);
            }
            let from = self.from.fill_buf()?;
            let is_over = from.is_empty();
            let done = inflate(&mut self.state, from, to, MZFlush::None);
            self.from.consume(done.bytes_consumed);
            let sum = self.member.as_mut().expect("begun above");
            sum.add(&to[..done.bytes_written]);
            match done.status {
                Ok(MZStatus::StreamEnd) => {
                    let sum = self.member.take().expect("begun above");
                    if Sum::from_trailer(self.take()?) != sum {
                        return Err(damaged("wrong checksum"));
                    }
                }
                Ok(_) | Err(MZError::Buf) if is_over && done.bytes_written == 0 => {
                    return Err(damaged("cut short"));
                }
                Ok(_) | Err(MZError::Buf) => {}
                Err(_) => return Err(damaged("not deflate")),
            }
            if done.bytes_written > 0 {
                return Ok(done.bytes_written);
            }
        }
    }
}

/// Eight bytes at a time ("slicing by 8"): five times as fast as one, and a
/// month of history is 200 MB.
const TABLES: [[u32; 256]; 8] = {
    let mut t = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            bit += 1;
        }
        t[0][i] = crc;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 {
            let before = t[n - 1][i];
            t[n][i] = (before >> 8) ^ t[0][(before & 0xff) as usize];
            i += 1;
        }
        n += 1;
    }
    t
};

/// The checksum of gzip, going on from `crc` (0 at the start).
fn crc32(crc: u32, bytes: &[u8]) -> u32 {
    let mut crc = !crc;
    let (pieces, rest) = bytes.as_chunks::<8>();
    for p in pieces {
        let low = crc ^ u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        let [a, b, c, d] = low.to_le_bytes();
        crc = TABLES[7][usize::from(a)]
            ^ TABLES[6][usize::from(b)]
            ^ TABLES[5][usize::from(c)]
            ^ TABLES[4][usize::from(d)]
            ^ TABLES[3][usize::from(p[4])]
            ^ TABLES[2][usize::from(p[5])]
            ^ TABLES[1][usize::from(p[6])]
            ^ TABLES[0][usize::from(p[7])];
    }
    for &b in rest {
        crc = (crc >> 8) ^ TABLES[0][usize::from(crc as u8 ^ b)];
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let sum = compress(&mut &bytes[..], &mut out).unwrap();
        assert_eq!(sum, Sum::of(bytes).unwrap());
        out
    }

    fn unpacked(bytes: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        Decoder::new(bytes).read_to_end(&mut out).map(|_| out)
    }

    /// Lines that look like records, and bytes that can't be made smaller.
    fn contents() -> Vec<Vec<u8>> {
        let lines: String = (0..20_000).map(|i| format!("{{\"t\":{i}}}\n")).collect();
        let mut x = 1_u32;
        let noise = std::iter::repeat_with(|| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        });
        vec![
            Vec::new(),
            b"x".to_vec(),
            lines.into_bytes(),
            noise.take(100_001).collect(),
        ]
    }

    #[test]
    fn everything_comes_back() {
        for bytes in contents() {
            assert_eq!(unpacked(&packed(&bytes)).unwrap(), bytes);
        }
        let lines = &contents()[2];
        assert!(packed(lines).len() * 4 < lines.len());
    }

    #[test]
    fn members_follow_each_other() {
        let mut both = packed(b"one\n");
        both.extend(packed(b""));
        both.extend(packed(b"two\n"));
        assert_eq!(unpacked(&both).unwrap(), b"one\ntwo\n");
    }

    #[test]
    fn the_checksum_is_the_usual_one() {
        assert_eq!(crc32(0, b"123456789"), 0xcbf4_3926);
        let (a, b) = b"any two pieces, of any length".split_at(11);
        assert_eq!(crc32(crc32(0, a), b), crc32(0, &[a, b].concat()));
    }

    #[test]
    fn damage_is_noticed() {
        let good = packed(&contents()[2]);
        for cut in [5, 10, 500, good.len() - TRAILER, good.len() - 1] {
            assert!(unpacked(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong = good.clone();
        *wrong.last_mut().unwrap() ^= 1;
        assert!(unpacked(&wrong).is_err());
        let mut wrong = good.clone();
        let middle = good.len() / 2;
        wrong[middle] ^= 1;
        assert!(unpacked(&wrong).is_err());
        assert!(unpacked(b"{\"t\":5}\n").is_err());
        assert_eq!(unpacked(b"").unwrap(), b"");
    }
}
