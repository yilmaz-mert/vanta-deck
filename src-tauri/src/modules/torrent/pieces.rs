//! The piece map of a download, folded into a fixed number of bins for the
//! UI: thousands of pieces never cross IPC, only [`BINS`] small numbers.
//!
//! Pure: the service reads the engine's "have" bitfield and passes it here.
//! Bin `b` covers pieces `[b·n/BINS, (b+1)·n/BINS)`; with fewer pieces than
//! bins, neighbouring bins show the same piece. A bin is `0` only when none
//! of its pieces is here, `100` only when all are — partial is `1..=99`.
//!
//! With only some files chosen, the map is of *their* pieces ([`chosen`]):
//! the others are never fetched and would stay holes for good.

use std::ops::Range;

/// Bins on the map.
pub const BINS: usize = 96;

/// Fill of each of [`BINS`] bins (`0..=100`) for `total` pieces, `have(i)`
/// telling whether piece `i` is downloaded and verified. Empty when the
/// torrent has no pieces.
pub fn bins(total: usize, have: impl Fn(usize) -> bool) -> Vec<u8> {
    if total == 0 {
        return Vec::new();
    }
    (0..BINS)
        .map(|bin| {
            let (start, end) = range(bin, total);
            let done = (start..end).filter(|&piece| have(piece)).count();
            fill(done, end - start)
        })
        .collect()
}

/// The pieces the chosen files touch, in order, each once. `ranges`: the
/// pieces of every chosen file, in the torrent's order; a piece two files
/// share belongs to both.
pub fn chosen(ranges: impl IntoIterator<Item = Range<usize>>, total: usize) -> Vec<usize> {
    let mut pieces = Vec::new();
    let mut next = 0;
    for range in ranges {
        let end = range.end.min(total);
        pieces.extend(range.start.max(next)..end);
        next = next.max(end);
    }
    pieces
}

/// The pieces `[start, end)` bin `bin` covers (never empty while `total > 0`).
/// Mirrored by `pieceRange` in `PieceMapBar.tsx` for the hover text.
pub fn range(bin: usize, total: usize) -> (usize, usize) {
    let start = bin * total / BINS;
    let end = ((bin + 1) * total / BINS).max(start + 1).min(total);
    (start, end)
}

/// `done` of `count` as a percentage that is never rounded into a lie:
/// `0` and `100` mean exactly none and all.
fn fill(done: usize, count: usize) -> u8 {
    if count == 0 || done == 0 {
        return 0;
    }
    if done >= count {
        return 100;
    }
    let percent = done * 100 / count;
    u8::try_from(percent.clamp(1, 99)).unwrap_or(99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_cover_every_piece_in_order() {
        for total in [1, 7, 95, 96, 97, 1000, 12_345] {
            let mut next = 0;
            for bin in 0..BINS {
                let (start, end) = range(bin, total);
                assert!(start < end && end <= total, "{total} pieces, bin {bin}");
                // With fewer pieces than bins a piece repeats; otherwise none is skipped or shared.
                assert!(start <= next && next <= end, "{total} pieces, bin {bin}");
                next = next.max(end);
            }
            assert_eq!(next, total);
        }
    }

    #[test]
    fn nothing_downloaded_is_all_empty_bins() {
        let map = bins(10_000, |_| false);
        assert_eq!(map.len(), BINS);
        assert!(map.iter().all(|&b| b == 0));
    }

    #[test]
    fn everything_downloaded_is_all_full_bins() {
        let map = bins(10_000, |_| true);
        assert!(map.iter().all(|&b| b == 100));
    }

    #[test]
    fn a_torrent_without_pieces_has_no_map() {
        assert!(bins(0, |_| true).is_empty());
    }

    #[test]
    fn a_single_piece_fills_every_bin_alike() {
        assert!(bins(1, |_| true).iter().all(|&b| b == 100));
        assert!(bins(1, |_| false).iter().all(|&b| b == 0));
    }

    #[test]
    fn fewer_pieces_than_bins_repeat_each_piece() {
        // 3 pieces, the middle one here: bins 32..64 are full, the rest empty.
        let map = bins(3, |p| p == 1);
        assert_eq!(map.len(), BINS);
        assert!(map[..32].iter().all(|&b| b == 0));
        assert!(map[32..64].iter().all(|&b| b == 100));
        assert!(map[64..].iter().all(|&b| b == 0));
    }

    #[test]
    fn partial_bins_are_never_shown_as_empty_or_full() {
        // 960 pieces → 10 per bin. Bin 0 has 1 of 10, bin 1 has 9 of 10, bin 2 all.
        let map = bins(960, |p| p == 0 || (11..20).contains(&p) || (20..30).contains(&p));
        assert_eq!(&map[..3], &[10, 90, 100]);
        // 1 of 1000 pieces in a bin still shows as partial, not empty.
        let map = bins(96_000, |p| p == 0);
        assert_eq!(map[0], 1);
        // 999 of 1000 is partial too.
        let map = bins(96_000, |p| p != 0);
        assert_eq!(map[0], 99);
    }

    #[test]
    fn a_selection_maps_only_the_pieces_of_its_files() {
        // The second file shares piece 3 with the first; the third is empty.
        assert_eq!(chosen([0..4, 3..5, 5..5], 1000), [0, 1, 2, 3, 4]);
        assert_eq!(chosen([0..2, 899..1000], 900), [0, 1, 899], "never past the last piece");
        assert!(chosen([], 1000).is_empty());

        // 200 of 10 000 pieces are wanted and all here: a full map, not holes.
        let wanted = chosen([100..200, 9_900..10_000], 10_000);
        assert_eq!(wanted.len(), 200);
        let have = |piece: usize| (100..200).contains(&piece) || piece >= 9_900;
        assert!(bins(10_000, have).contains(&0), "the whole torrent's map would never fill");
        assert!(bins(wanted.len(), |i| have(wanted[i])).iter().all(|&b| b == 100));
        // A piece of a file left out does not count.
        assert!(bins(wanted.len(), |i| wanted[i] == 5_000).iter().all(|&b| b == 0));
    }

    #[test]
    fn every_piece_lands_in_exactly_one_bin_when_there_are_many() {
        // 97 pieces: one bin gets two of them; the counts add up.
        let total = 97;
        let covered: usize = (0..BINS).map(|b| ((b + 1) * total / BINS) - (b * total / BINS)).sum();
        assert_eq!(covered, total);
        let map = bins(total, |p| p == total - 1);
        assert_eq!(map[BINS - 1], 50, "the last bin holds pieces 95 and 96");
    }
}
