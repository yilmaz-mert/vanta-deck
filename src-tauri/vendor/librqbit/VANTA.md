# librqbit 9.1.0, with a few changed lines

This is `librqbit` 9.1.0 from crates.io (https://github.com/ikatson/rqbit, Apache-2.0, by Igor Katson),
without its examples, its web page and its test torrents. `src-tauri/Cargo.toml` puts it in the place
of the released one (`[patch.crates-io]`). Every change is marked with `Vanta:` in the source.

Films are watched while they arrive, and some things in the release stand in the way. None of them can
be changed from outside. Other downloads are paused for a film more often too, so a fault of the release
around pausing is mended as well.

| Where | Change | Without it |
|---|---|---|
| `piece_tracker.rs`, `acquire_piece` | A priority piece is handed out only when it is queued | While the hash of a piece is checked it is "not in-flight and not have", and it is handed to another peer again. It is downloaded twice, and the second copy is written over the checked one without a check |
| `piece_tracker.rs`, `try_take_urgent` | One of the first two missing priority pieces goes to a peer that is 2x as fast | It stays with a slow or silent peer for ten times as long as a fast one needs, and the film stands still |
| `piece_tracker.rs`, `too_slow` | A peer such a piece was taken from fetches the last pieces for 20 seconds, or until the peer that took it is gone | It is given the next piece the reader waits for, again and again, and the film stands still each time |
| `torrent_state/live/mod.rs`, requester | A peer stops asking for a piece that was taken from it | It asks for all the rest; that is thrown away when it comes, and is charged to the speed limit |
| `piece_tracker.rs`, `into_chunks`; `live/mod.rs`, `write_to_disk` | A piece whose hash is being checked when a pause comes, or cannot be checked, goes back to the queue | It is neither in-flight nor have nor queued. Nobody fetches it again until the program starts anew, and the download stops just before its end |
| `torrent_state/streaming.rs` | 256 MiB from the reader's place come first, not 32 | With large pieces only a few peers work near the reader; the others go on at the start of the torrent |

Without a stream there are no priority pieces. Then only the two rows about a piece that was taken and
about a pause make a difference.

A new version of librqbit: look first whether these are solved there. If they are, delete this
folder, the `[patch.crates-io]` section and the `exclude` in `src-tauri/Cargo.toml`. Its own tests need the
files that are left out: unpack the released crate somewhere else, copy `src/` over it and run
`cargo test --lib --no-default-features --features rust-tls`.
