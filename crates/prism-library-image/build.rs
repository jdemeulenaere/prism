//! Builds the precompiled library (D4 of `precompiled-library`): every module of the bundled
//! library compiled by the compiler's own pipeline (`prism-pipeline`, built in this `cargo
//! build` from the sources `prism` is built from, and shared with it), for the build machine's
//! target, written to `$OUT_DIR/library.image`, which `src/lib.rs` embeds.
//!
//! A library file that does not compile is left out with every file that imports it, and named
//! in a build warning; when nothing can be built the image is empty and every library file is
//! compiled at run time, as before. The build never fails for the library, so that the compiler
//! can still be built to see why (D11): the library's tests fail instead.

#![allow(clippy::result_large_err)]

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../library");
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("library.image");
    let built = std::panic::catch_unwind(|| {
        prism_pipeline::image::build_library_image(prism_library::Library::bundled())
    });
    let image = match built {
        Ok(Ok((image, left_out))) => {
            for file in left_out {
                println!(
                    "cargo:warning=the precompiled library leaves out prism module {}: {}",
                    file.module, file.reason
                );
            }
            image
        }
        Ok(Err(error)) => {
            let rendered = error.render();
            println!(
                "cargo:warning=the precompiled library is empty, so programs compile every \
                 library file: {}",
                rendered.lines().next().unwrap_or_default()
            );
            Vec::new()
        }
        Err(_) => {
            println!(
                "cargo:warning=the precompiled library is empty, so programs compile every \
                 library file: its builder panicked"
            );
            Vec::new()
        }
    };
    std::fs::write(&output, image).expect("the build script writes the image");
}
