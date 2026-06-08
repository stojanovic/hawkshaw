//! Diff post-processing: pairing raw rows into side-by-side `Modified` rows
//! with intra-line highlighting.

mod pairing;

pub use pairing::pair_rows;
