//! Stream pieces hidden behind a fake picture (fix round T-15, owner 2026-12-29). Some streaming sites put a picture
//! header (BMP, PNG, JPEG, GIF, WebP) in front of every HLS piece so blockers and download tools take it for an
//! image; the site's player skips it. WinDM finds where the real media starts from the data itself, never from the
//! site's name: an MPEG-TS sync byte (0x47) that repeats every 188 bytes (ISO/IEC 13818-1 §2.4.3), a chain of MP4
//! boxes (ISO/IEC 14496-12 §4.2), or AAC frames in ADTS (ISO/IEC 13818-7 §6.2) / an ID3 tag in front (RFC 8216
//! §3.4). A piece that doesn't start with a picture is never touched, so clean pieces stay byte for byte the same.
//!
//! `media_start` cleans one piece while it downloads; `clean_file` cleans a stream file that was already joined from
//! such pieces (a download that failed to join before this fix), without downloading it again.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const TS: usize = 188;

/// The data starts like a picture file.
pub fn picture_at_start(d: &[u8]) -> bool {
    d.starts_with(b"BM")
        || d.starts_with(&[0x89, b'P', b'N', b'G'])
        || d.starts_with(&[0xFF, 0xD8, 0xFF])
        || d.starts_with(b"GIF8")
        || (d.len() >= 12 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ts,
    Mp4,
    Aac,
}

/// MPEG-TS starts at `o`: the sync byte there and every 188 bytes after it, up to five packets (fewer only when the
/// data ends; at least two when there's room for two).
fn ts_at(d: &[u8], o: usize) -> bool {
    if d.get(o) != Some(&0x47) || o + TS > d.len() {
        return false;
    }
    (1..5).map(|k| o + k * TS).take_while(|&p| p < d.len()).all(|p| d[p] == 0x47)
}

const BOXES: &[&[u8; 4]] = &[b"ftyp", b"styp", b"moov", b"moof", b"mdat", b"sidx", b"free", b"skip", b"emsg", b"prft", b"mfra", b"uuid", b"pdin", b"meta"];

/// An MP4 box header at `o`: (whole box length, or None = "to the end"), when its name is one a stream uses.
fn box_at(d: &[u8], o: usize) -> Option<Option<u64>> {
    let h = d.get(o..o + 8)?;
    if !BOXES.iter().any(|b| &h[4..8] == *b) {
        return None;
    }
    match u32::from_be_bytes(h[..4].try_into().ok()?) as u64 {
        0 => Some(None),
        1 => {
            let big = u64::from_be_bytes(d.get(o + 8..o + 16)?.try_into().ok()?);
            (big >= 16).then_some(Some(big))
        }
        n if n >= 8 => Some(Some(n)),
        _ => None,
    }
}

/// MP4 starts at `o`: a box whose end is the data's end, another box, or another fake picture (when the data
/// reaches that far).
fn mp4_at(d: &[u8], o: usize) -> bool {
    match box_at(d, o) {
        None => false,
        Some(None) => true,
        Some(Some(n)) => {
            let next = o as u64 + n;
            next >= d.len() as u64 || {
                let next = next as usize;
                box_at(d, next).is_some() || picture_at_start(&d[next..]) || d.len() - next < 8
            }
        }
    }
}

/// An ADTS frame header at `o`: its length.
fn adts_len(d: &[u8], o: usize) -> Option<usize> {
    let h = d.get(o..o + 7)?;
    if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
        return None;
    }
    let n = ((h[3] as usize & 3) << 11) | ((h[4] as usize) << 3) | (h[5] as usize >> 5);
    (n >= 7).then_some(n)
}

/// An ID3 tag at `o` (packed audio's timestamp, RFC 8216 §3.4): its length.
fn id3_len(d: &[u8], o: usize) -> Option<usize> {
    let h = d.get(o..o + 10)?;
    if &h[..3] != b"ID3" || h[3] == 0xFF || h[4] == 0xFF || h[6..10].iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let size = h[6..10].iter().fold(0usize, |a, &b| (a << 7) | b as usize);
    Some(10 + size + if h[5] & 0x10 != 0 { 10 } else { 0 })
}

/// AAC audio starts at `o`: two ADTS frames in a row (or one that ends the data), maybe after an ID3 tag.
fn aac_at(d: &[u8], o: usize) -> bool {
    let o = match id3_len(d, o) {
        Some(n) => o + n,
        None => o,
    };
    match adts_len(d, o) {
        Some(n) => o + n == d.len() || adts_len(d, o + n).is_some(),
        None => false,
    }
}

fn kind_at(d: &[u8], o: usize) -> Option<Kind> {
    if ts_at(d, o) {
        Some(Kind::Ts)
    } else if mp4_at(d, o) {
        Some(Kind::Mp4)
    } else if aac_at(d, o) {
        Some(Kind::Aac)
    } else {
        None
    }
}

/// Where the real media of one stream piece starts: 0 when the piece doesn't start with a picture, or when no media
/// follows one (then it's kept as it came).
pub fn media_start(d: &[u8]) -> usize {
    if !picture_at_start(d) || kind_at(d, 0).is_some() {
        return 0;
    }
    (1..d.len()).find(|&o| kind_at(d, o).is_some()).unwrap_or(0)
}

/// A file read through a window (stream files are hundreds of MB).
struct Window<R: Read> {
    r: R,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
}

const LOOK: usize = 5 * TS + 16;

impl<R: Read> Window<R> {
    /// At least `n` bytes from `pos` on (fewer only at the end of the file).
    fn fill(&mut self, n: usize) -> std::io::Result<()> {
        if self.pos > 8 << 20 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        while !self.eof && self.buf.len() - self.pos < n {
            let at = self.buf.len();
            self.buf.resize(at + (1 << 20), 0);
            let k = self.r.read(&mut self.buf[at..])?;
            self.buf.truncate(at + k);
            if k == 0 {
                self.eof = true;
            }
        }
        Ok(())
    }
    fn rest(&self) -> &[u8] {
        &self.buf[self.pos..]
    }
    /// Writes the next `n` bytes to `w`.
    fn copy(&mut self, mut n: u64, w: &mut impl Write) -> std::io::Result<()> {
        while n > 0 {
            self.fill(1 << 20)?;
            let k = (self.buf.len() - self.pos).min(n.min(usize::MAX as u64) as usize);
            if k == 0 {
                return Ok(()); // the file ends inside the box
            }
            w.write_all(&self.buf[self.pos..self.pos + k])?;
            self.pos += k;
            n -= k as u64;
        }
        Ok(())
    }
}

/// The length of the media unit at the start of `d` when it belongs to a stream of `kind` (None = not media: a fake
/// picture or anything else between pieces). `d` holds `LOOK` bytes or the rest of the file.
fn unit(kind: Kind, d: &[u8]) -> Option<u64> {
    match kind {
        Kind::Ts => {
            // The last packet of a piece is followed by the next piece's picture, so one more sync byte isn't
            // needed there; a picture that starts with 0x47 itself ("GIF8") needs five packets in a row.
            if d.first() != Some(&0x47) || d.len() < TS || (picture_at_start(d) && !ts_at(d, 0)) {
                return None;
            }
            let ok = d.len() == TS || d[TS] == 0x47 || picture_at_start(&d[TS..]);
            ok.then_some(TS as u64)
        }
        Kind::Mp4 => box_at(d, 0).map(|n| n.unwrap_or(u64::MAX)),
        Kind::Aac => id3_len(d, 0).or_else(|| adts_len(d, 0)).map(|n| n as u64),
    }
}

/// `path` cleaned into `<path>.clean` when it starts with a fake picture: every picture between the pieces is left
/// out. Returns the clean file and how many bytes were left out; None when the file doesn't start with a picture or
/// no media was found (nothing written). The original file is never changed.
pub fn clean_file(path: &Path) -> std::io::Result<Option<(PathBuf, u64)>> {
    let mut w = Window { r: std::fs::File::open(path)?, buf: Vec::new(), pos: 0, eof: false };
    w.fill(16 << 20)?;
    let start = media_start(w.rest());
    let Some(kind) = (start > 0).then(|| kind_at(w.rest(), start)).flatten() else { return Ok(None) };
    let out = path.with_extension(match path.extension() {
        Some(e) => format!("{}.clean", e.to_string_lossy()),
        None => "clean".into(),
    });
    let mut f = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut dropped = start as u64;
    w.pos = start;
    let r = (|| -> std::io::Result<()> {
        loop {
            w.fill(LOOK)?;
            if w.rest().is_empty() {
                break;
            }
            match unit(kind, w.rest()) {
                Some(n) => w.copy(n, &mut f)?,
                None => {
                    // Not media: skip up to where the stream goes on (checked strictly, like the first start).
                    w.pos += 1;
                    dropped += 1;
                    loop {
                        w.fill(LOOK)?;
                        let d = w.rest();
                        if d.is_empty() || kind_at(d, 0) == Some(kind) {
                            break;
                        }
                        if d.len() < LOOK && w.eof && unit(kind, d).is_some() {
                            break; // the file's last unit
                        }
                        w.pos += 1;
                        dropped += 1;
                    }
                }
            }
        }
        f.flush()
    })();
    if let Err(e) = r {
        drop(f);
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    Ok(Some((out, dropped)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TS piece of `n` packets (sync byte, then a pattern).
    pub(crate) fn ts_piece(n: usize, seed: u8) -> Vec<u8> {
        (0..n).flat_map(|p| (0..TS).map(move |j| if j == 0 { 0x47 } else { (p as u8).wrapping_mul(7).wrapping_add(j as u8).wrapping_add(seed) | 1 })).collect()
    }

    fn bmp() -> Vec<u8> {
        let mut v = b"BM".to_vec();
        v.extend((0..60u8).map(|i| i.wrapping_mul(13)));
        v
    }

    fn png() -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(b"\0\0\0\x0DIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0");
        v.extend((0..300u32).map(|i| (i * 37 % 251) as u8));
        v
    }

    fn jpg() -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        v.extend((0..500u32).map(|i| (i * 11 % 241) as u8));
        v.extend([0xFF, 0xD9]);
        v
    }

    fn gif() -> Vec<u8> {
        let mut v = b"GIF89a".to_vec();
        v.extend((0..400u32).map(|i| (i * 5 % 199) as u8 | 0x80));
        v
    }

    fn mp4_piece(seed: u8) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(24u32.to_be_bytes());
        v.extend(b"moof");
        v.extend([seed; 16]);
        v.extend(1008u32.to_be_bytes());
        v.extend(b"mdat");
        v.extend((0..1000u32).map(|i| (i as u8).wrapping_add(seed)));
        v
    }

    fn adts_piece(frames: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for f in 0..frames {
            let len = 100 + f;
            v.extend([0xFF, 0xF1, 0x50, 0x80 | ((len >> 11) as u8 & 3), (len >> 3) as u8, ((len & 7) << 5) as u8 | 0x1F, 0xFC]);
            v.extend((0..len - 7).map(|i| (i as u8) & 0x7F));
        }
        v
    }

    #[test]
    fn finds_media_behind_every_kind_of_picture() {
        let ts = ts_piece(40, 3);
        for pic in [bmp(), png(), jpg(), gif()] {
            let mut d = pic.clone();
            d.extend(&ts);
            assert_eq!(media_start(&d), pic.len());
        }
        let mut d = png();
        d.extend(mp4_piece(9));
        assert_eq!(media_start(&d), png().len());
        let mut d = jpg();
        d.extend(adts_piece(5));
        assert_eq!(media_start(&d), jpg().len());
    }

    #[test]
    fn clean_pieces_are_left_alone() {
        assert_eq!(media_start(&ts_piece(10, 1)), 0);
        assert_eq!(media_start(&mp4_piece(1)), 0);
        assert_eq!(media_start(&adts_piece(3)), 0);
        // A real picture with no media after it is kept as it is (an image download, a thumbnail).
        assert_eq!(media_start(&png()), 0);
        assert_eq!(media_start(&[]), 0);
    }

    #[test]
    fn cleans_a_joined_file_of_covered_pieces() {
        let dir = crate::test_dir::TempDir::new("windm-cover-file");
        let pics = [bmp(), png(), jpg(), gif()];
        let (mut joined, mut want): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
        for i in 0..30 {
            let piece = ts_piece(50 + i, i as u8);
            joined.extend(&pics[i % 4]);
            joined.extend(&piece);
            want.extend(&piece);
        }
        let path = dir.join("video.stream");
        std::fs::write(&path, &joined).unwrap();
        let (out, dropped) = clean_file(&path).unwrap().expect("cleaned");
        assert_eq!(std::fs::read(&out).unwrap(), want);
        assert_eq!(dropped as usize, joined.len() - want.len());
        assert_eq!(std::fs::read(&path).unwrap(), joined, "the original stays as it was");

        // fMP4 pieces the same way.
        let (mut joined, mut want): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
        for i in 0..10u8 {
            joined.extend(&pics[i as usize % 4]);
            joined.extend(mp4_piece(i));
            want.extend(mp4_piece(i));
        }
        let path = dir.join("audio.stream");
        std::fs::write(&path, &joined).unwrap();
        let (out, _) = clean_file(&path).unwrap().expect("cleaned");
        assert_eq!(std::fs::read(&out).unwrap(), want);

        // A clean file: nothing written.
        let path = dir.join("clean.stream");
        std::fs::write(&path, ts_piece(100, 0)).unwrap();
        assert!(clean_file(&path).unwrap().is_none());
        assert!(!dir.join("clean.stream.clean").exists());
    }

    #[test]
    fn cleans_a_file_bigger_than_the_window() {
        let dir = crate::test_dir::TempDir::new("windm-cover-big");
        let (mut joined, mut want): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
        // ~40 MB: crosses the 8 MB window several times.
        for i in 0..40 {
            let piece = ts_piece(5_500, i as u8);
            joined.extend(if i % 2 == 0 { bmp() } else { png() });
            joined.extend(&piece);
            want.extend(&piece);
        }
        let path = dir.join("video.stream");
        std::fs::write(&path, &joined).unwrap();
        let (out, _) = clean_file(&path).unwrap().expect("cleaned");
        assert!(std::fs::read(&out).unwrap() == want);
    }
}
