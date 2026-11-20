# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), and ends with `cold_start_timing` and `compile_timing` run with `PRISM_ASSERT_TIMING=1` (D8's first row).

## 1. Reconciliation
- [x] 1.1 Reread `docs/design/interop.md` sections 1, 2, 5 and 6 and `design.md` against `main`; write the MODIFIED deltas the proposal lists; verify `openspec validate rust-packages --strict`

## 2. The Rust crates
- [x] 2.1 `crates/prism-rust` (the conversion traits with their record constants, the runtime table's handle) and `crates/prism-rust-macros` (`#[export]` on a `pub fn` over D2's types; an unsupported type is a compile error that names it)
- [x] 2.2 Rust tests: a crate's records read back from its own section; a shim called by hand with numbers, a lent string, a returned `String`, a panic

## 3. Records in the compiler
- [x] 3.1 `crates/prism-bindings`: the record's format with a version, the object-file reader, the canonical record and the per-item hashes
- [x] 3.2 `prism bindings <directory>` prints the module as Prism declarations

## 4. The Rust module
- [x] 4.1 The resolver: a directory with a `Cargo.toml` as an import's target (D1), its errors shown at the import
- [x] 4.2 The pipeline: a file checked against a binding record; its key over the hashes of the items it names; the cache test of D3 (a body edit, a changed signature, an added function)

## 5. The build
- [x] 5.1 Fingerprints, the umbrella crate, `cargo build` and its output, the cache entry (D4); the shared fixture build of D9

## 6. Loading and calling
- [x] 6.1 The library loaded, the runtime table handed over, the record's hash checked, slots filled; the call's lowering (D5)
- [ ] 6.2 Panics (D6); `panic = "abort"` refused. Partial: a panic in `main` and every payload are CLI tests; the refusal is a unit test of the load check (`rust::accept`), not a crate built with `panic = "abort"`; the click-handler scenario is not yet a test
- [x] 6.3 `examples/rust/greet` (a command-line program, so it has no event session; `rust_modules.rs` runs it)

## 7. The restart
- [ ] 7.1 A `--watch` session watches the crates' files, rebuilds in the background, restarts or reports (D7)

## 8. Measurements
- [ ] 8.1 D8's table in `design.md`; the guide's page on Rust
