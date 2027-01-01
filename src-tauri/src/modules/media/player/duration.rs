//! How long a film is, read from the few bytes of it that say so: before it
//! was ever opened, and while most of it is still on its way. Pure, but for [`reader`].
//!
//! Matroska/WebM: `Segment/Info` (`TimecodeScale`, `Duration`), near the start.
//! MP4/MOV: `moov/mvhd`, at the start or the end. The file is untrusted: every
//! read is small, every loop is counted, nothing recurses.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Elements or boxes looked at on one level.
const MOST: usize = 64;
/// A film longer than that is a broken number.
const LONGEST: f64 = 100.0 * 3600.0;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const INFO: u32 = 0x1549_A966;
const TIMECODE_SCALE: u32 = 0x002A_D7B1;
const DURATION: u32 = 0x4489;

/// `read(at, len)`: exactly these bytes, or `None` when they are not there (yet).
/// Seconds; `None` = nobody can tell (yet).
pub fn of(bytes: u64, mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<f64> {
    let start = read(0, 12)?;
    let found = if number(start.get(..4)?) == u64::from(EBML) { matroska(bytes, &mut read) } else { mp4(bytes, &mut read) };
    found.filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds <= LONGEST)
}

/// What [`of`] reads from: opened at the first read, and closed with it.
pub fn reader(path: &Path) -> impl FnMut(u64, usize) -> Option<Vec<u8>> + use<> {
    let (path, mut file) = (path.to_path_buf(), None);
    move |at, len| {
        if file.is_none() {
            file = File::open(&path).ok();
        }
        let file: &mut File = file.as_mut()?;
        let mut bytes = vec![0; len];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().take(8).fold(0, |number, byte| (number << 8) | u64::from(*byte))
}

// ── Matroska ──────────────────────────────────────────────────────────────

/// An element: its id, where its content starts, how long that is (`None`: to
/// the end of what holds it).
struct Element {
    id: u32,
    content: u64,
    len: Option<u64>,
}

/// How many bytes a number starting with `first` takes.
fn width(first: u8) -> Option<usize> {
    let width = first.leading_zeros() as usize + 1;
    (width <= 8).then_some(width)
}

fn element(at: u64, end: u64, read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<Element> {
    let head = read(at, usize::try_from(end.checked_sub(at)?.min(12)).ok()?)?;
    let id_width = width(*head.first()?).filter(|width| *width <= 4)?;
    let id = u32::try_from(number(head.get(..id_width)?)).ok()?;
    let len_width = width(*head.get(id_width)?)?;
    let raw = number(head.get(id_width..id_width + len_width)?);
    let mask = (1_u64 << (7 * len_width)) - 1;
    let len = raw & mask;
    Some(Element { id, content: at + (id_width + len_width) as u64, len: (len != mask).then_some(len) })
}

fn matroska(bytes: u64, read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<f64> {
    let header = element(0, bytes, read)?;
    let segment = element(header.content.checked_add(header.len?)?, bytes, read).filter(|element| element.id == SEGMENT)?;
    let end = segment.len.and_then(|len| segment.content.checked_add(len)).map_or(bytes, |end| end.min(bytes));
    let mut at = segment.content;
    for _ in 0..MOST {
        let child = element(at, end, read)?;
        if child.id == CLUSTER {
            return None;
        }
        if child.id == INFO {
            let content = read(child.content, usize::try_from(child.len?.min(64 * 1024)).ok()?)?;
            return info(&content);
        }
        at = child.content.checked_add(child.len?)?;
    }
    None
}

fn info(content: &[u8]) -> Option<f64> {
    let end = content.len() as u64;
    let mut slice = |at: u64, len: usize| content.get(usize::try_from(at).ok()?..)?.get(..len).map(<[u8]>::to_vec);
    let (mut scale, mut length) = (1_000_000, None);
    let mut at = 0;
    for _ in 0..MOST {
        if at >= end {
            break;
        }
        let Some(child) = element(at, end, &mut slice) else { break };
        let Some(next) = child.len.and_then(|len| child.content.checked_add(len)).filter(|next| *next <= end) else { break };
        let value = slice(child.content, usize::try_from(next - child.content).ok()?)?;
        match (child.id, value.len()) {
            (TIMECODE_SCALE, 1..=8) => scale = number(&value),
            (DURATION, 4) => length = Some(f64::from(f32::from_be_bytes(value.try_into().ok()?))),
            (DURATION, 8) => length = Some(f64::from_be_bytes(value.try_into().ok()?)),
            _ => {}
        }
        at = next;
    }
    #[expect(clippy::cast_precision_loss, reason = "nanoseconds of a tick, a million as a rule")]
    length.map(|length| length * scale as f64 / 1e9)
}

// ── MP4 ───────────────────────────────────────────────────────────────────

/// A box between `at` and `end`: its kind, its content and where the next one starts.
fn block(at: u64, end: u64, read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<([u8; 4], u64, u64)> {
    let head = read(at, usize::try_from(end.checked_sub(at)?.min(16)).ok()?)?;
    let kind = head.get(4..8)?.try_into().ok()?;
    let (len, content) = match number(head.get(..4)?) {
        // To the end of the file.
        0 => (end - at, 8),
        1 => (number(head.get(8..16)?), 16),
        len => (len, 8),
    };
    let next = at.checked_add(len).filter(|_| len >= content)?;
    Some((kind, at + content, next))
}

fn mp4(bytes: u64, read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<f64> {
    let (moov, end) = child(b"moov", 0, bytes, read)?;
    let (at, end) = child(b"mvhd", moov, end, read)?;
    let head = read(at, usize::try_from(end.checked_sub(at)?.min(32)).ok()?)?;
    let (scale, length) = match head.first()? {
        0 => (number(head.get(12..16)?), number(head.get(16..20)?)),
        _ => (number(head.get(20..24)?), number(head.get(24..32)?)),
    };
    // All ones: nobody knew when it was written.
    if scale == 0 || length == u64::MAX || length == u64::from(u32::MAX) {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "a duration")]
    Some(length as f64 / scale as f64)
}

fn child(wanted: &[u8; 4], from: u64, end: u64, read: &mut impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<(u64, u64)> {
    let mut at = from;
    for number in 0..MOST {
        let (kind, content, next) = block(at, end, read)?;
        if number == 0 && from == 0 && !kind.iter().all(u8::is_ascii_alphanumeric) {
            return None;
        }
        if kind == *wanted {
            return Some((content, next.min(end)));
        }
        at = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(file: &[u8]) -> impl FnMut(u64, usize) -> Option<Vec<u8>> + '_ {
        move |at, len| file.get(usize::try_from(at).ok()?..)?.get(..len).map(<[u8]>::to_vec)
    }

    fn read(file: &[u8]) -> Option<f64> {
        of(file.len() as u64, whole(file))
    }

    /// `id`, a length of eight bytes, `content`.
    fn long(id: &[u8], content: &[u8]) -> Vec<u8> {
        let len = (1_u64 << 56) | content.len() as u64;
        [id, &len.to_be_bytes(), content].concat()
    }

    fn short(id: &[u8], content: &[u8]) -> Vec<u8> {
        [id, &[0x80 | content.len() as u8], content].concat()
    }

    fn mkv(segment_len: Option<&[u8]>, scale: Option<&[u8]>, duration: &[u8]) -> Vec<u8> {
        let scale = scale.map(|scale| short(&[0x2A, 0xD7, 0xB1], scale)).unwrap_or_default();
        let info = long(&[0x15, 0x49, 0xA9, 0x66], &[short(&[0x4D, 0x80], b"muxer"), scale, short(&[0x44, 0x89], duration)].concat());
        let children = [long(&[0x11, 0x4D, 0x9B, 0x74], &[0; 40]), long(&[0xEC], &[0; 300]), info, long(&[0x1F, 0x43, 0xB6, 0x75], &[7; 99])].concat();
        let segment = match segment_len {
            Some(len) => [&[0x18, 0x53, 0x80, 0x67][..], len, &children].concat(),
            None => long(&[0x18, 0x53, 0x80, 0x67], &children),
        };
        [short(&[0x1A, 0x45, 0xDF, 0xA3], &[0; 20]), segment].concat()
    }

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        [&(content.len() as u32 + 8).to_be_bytes()[..], kind, content].concat()
    }

    #[test]
    fn a_matroska_film_says_how_long_it_is() {
        assert_eq!(read(&mkv(None, None, &3_423_000.0_f64.to_be_bytes())), Some(3423.0), "milliseconds unless it says otherwise");
        assert_eq!(read(&mkv(None, Some(&[0x01, 0x86, 0xA0]), &10_000.0_f32.to_be_bytes())), Some(1.0));
        let unknown = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(read(&mkv(Some(&unknown), None, &60_000.0_f64.to_be_bytes())), Some(60.0), "written live: the length was never filled in");
    }

    #[test]
    fn an_mp4_film_says_it_at_either_end() {
        let v0 = [&[0; 12][..], &1000_u32.to_be_bytes(), &90_500_u32.to_be_bytes(), &[0; 80]].concat();
        let v1 = [&[1, 0, 0, 0][..], &[0; 16], &48_000_u32.to_be_bytes(), &(48_000_u64 * 7200).to_be_bytes(), &[0; 80]].concat();
        let media = boxed(b"mdat", &[9; 5000]);
        assert_eq!(read(&[boxed(b"ftyp", b"isom"), boxed(b"moov", &boxed(b"mvhd", &v0)), media.clone()].concat()), Some(90.5));
        let wide = [&1_u32.to_be_bytes()[..], b"mdat", &5016_u64.to_be_bytes(), &[9; 5000]].concat();
        assert_eq!(read(&[boxed(b"ftyp", b"isom"), wide, boxed(b"moov", &boxed(b"mvhd", &v1))].concat()), Some(7200.0));
        let live = [&[0; 12][..], &1000_u32.to_be_bytes(), &[0xFF; 4], &[0; 80]].concat();
        assert_eq!(read(&boxed(b"moov", &boxed(b"mvhd", &live))), None);
    }

    #[test]
    fn what_is_not_there_yet_or_broken_is_unknown() {
        let film = mkv(None, None, &60_000.0_f64.to_be_bytes());
        let bytes = film.len() as u64;
        for there in 0..film.len() {
            let answer = of(bytes, |at, len| film.get(..there)?.get(usize::try_from(at).ok()?..)?.get(..len).map(<[u8]>::to_vec));
            assert!(answer.is_none() || answer == Some(60.0), "{there}");
        }
        // No number in a file takes the reader anywhere it cannot come back from.
        for at in 0..film.len().min(500) {
            for value in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut broken = film.clone();
                if let Some(byte) = broken.get_mut(at) {
                    *byte = value;
                }
                let _ = read(&broken);
            }
        }
        assert_eq!(read(&mkv(None, None, &f64::NAN.to_be_bytes())), None);
        assert_eq!(read(&mkv(None, None, &(-5.0_f64).to_be_bytes())), None);
        assert_eq!(read(&[0; 4096]), None);
        assert_eq!(read(&boxed(b"free", &[0; 4])), None);
        assert_eq!(read(b"RIFF....AVI LIST"), None);
        assert_eq!(read(&[]), None);
    }
}
