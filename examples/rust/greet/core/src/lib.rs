//! The Rust side of `examples/rust/greet`: functions a Prism program calls after
//! `import /core`, with no binding written by hand.

/// A greeting for `name`.
#[prism::export]
pub fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}

/// The number of Unicode scalar values of `text`, which Prism's `length` (UTF-16 units) is not.
#[prism::export]
pub fn count_characters(text: &str) -> usize {
    text.chars().count()
}

/// The `n`-th Fibonacci number, computed in Rust.
#[prism::export]
pub fn fibonacci(n: i32) -> i64 {
    let (mut previous, mut current) = (0i64, 1i64);
    for _ in 0..n {
        (previous, current) = (current, previous.wrapping_add(current));
    }
    previous
}

/// The user of `id`; panics for an unknown one, which Prism reports as a run-time error.
#[prism::export]
pub fn user_name(id: i32) -> String {
    match id {
        1 => "Ada".to_string(),
        2 => "Grace".to_string(),
        _ => panic!("no such user: {id}"),
    }
}
