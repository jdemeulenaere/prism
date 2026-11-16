//! `prism-library-image`: the precompiled library, embedded (D4 of `precompiled-library`).
//!
//! The bytes are what the build script wrote: the image `prism_pipeline::image` reads, or no
//! bytes when the library could not be built at all, which every program then reads as no
//! image.

/// The precompiled library of the bundled library, for the target of the machine that built
/// it.
pub static IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/library.image"));
