## ADDED Requirements

### Requirement: A Rust Panic Is a Run-Time Error
A panic caught by a shim MUST be raised at the Prism call as the run-time error `RustPanicException: <message>`, where the message is the panic's `&str` or `String` payload, or `Box<dyn Any>` for any other, and MUST unwind and be reported like any other run-time error ("Runtime Errors End the Program"). Rust's own panic report MUST NOT be written.

#### Scenario: A panic with a formatted message
- **WHEN** an exported function runs `panic!("no user {}", 7)` from `main`
- **THEN** stderr is exactly `panic: RustPanicException: no user 7` and `  at <the call's location>`, and the status is 101

#### Scenario: A panic whose payload is not text
- **WHEN** an exported function runs `std::panic::panic_any(7)`
- **THEN** the message is `Box<dyn Any>`
