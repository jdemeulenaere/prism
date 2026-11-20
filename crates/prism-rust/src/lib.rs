//! Exporting Rust functions to Prism (`rust-packages`).
//!
//! A crate in a Prism workspace depends on this crate and marks the functions a Prism file may
//! call:
//!
//! ```ignore
//! #[prism::export]
//! pub fn greet(name: &str) -> String {
//!     format!("Hello, {name}!")
//! }
//! ```
//!
//! and a Prism file that declares `import /core` (the crate's directory) calls `greet("Ada")`.
//! The attribute keeps the function as it is and adds a C shim and a binding record, the
//! signature Prism checks calls against. Nothing else is written by hand: no `unsafe`, no
//! declaration on the Prism side.
//!
//! A function may take `i8`, `i16`, `i32`, `i64`, `isize`, `usize`, `f32`, `f64`, `bool`, `&str`
//! and `String`, and return any of them but `&str`, or nothing. A panic does not cross: it
//! becomes a Prism run-time error at the call.

pub use prism_macros::export;

mod library;

#[doc(hidden)]
pub mod __private;

pub use library::prism_library_init;
