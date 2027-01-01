//! Films and series: the `player`, and the `library` of what there is to watch.
//! They are parts of one module: `library` asks `player` (its `Films`, and what is
//! pure in `episodes`), never the other way round. Depends only on `core`.

pub mod library;
mod names;
pub mod player;
