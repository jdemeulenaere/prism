//! The fixture crate of `rust_modules.rs` (D9 of `rust-packages`): a function of every type a
//! value crosses as, and panics. Edition 2024, so that the macro's expansion is checked under
//! the newer edition's rules too.

#[prism::export]
pub fn echo(text: &str) -> String {
    text.to_string()
}

#[prism::export]
pub fn echo_owned(text: String) -> String {
    text
}

#[prism::export]
pub fn add(a: i32, b: i64) -> i64 {
    i64::from(a) + b
}

#[prism::export]
pub fn mix(byte: i8, short: i16, float: f32, double: f64, flag: bool, size: isize) -> f64 {
    let sign = if flag { 1.0 } else { -1.0 };
    sign * (f64::from(byte) + f64::from(short) + f64::from(float) + double + size as f64)
}

#[prism::export]
pub fn negate(flag: bool) -> bool {
    !flag
}

#[prism::export]
pub fn count(text: &str) -> usize {
    text.len()
}

#[prism::export]
pub fn take_size(n: usize) -> usize {
    n
}

#[prism::export]
pub fn nothing() {}

#[prism::export]
pub fn fail(message: &str) {
    panic!("{message}");
}

#[prism::export]
pub fn fail_with_number() -> i32 {
    std::panic::panic_any(7)
}

/// Two `Int`s added: what `rust_modules.rs` and D8 measure a foreign call with.
#[prism::export]
pub fn add_ints(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}
