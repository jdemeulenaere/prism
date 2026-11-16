## ADDED Requirements

### Requirement: Library Files Are Never Reloaded
A watch session MUST take the library files its program reaches from the executable, precompiled or not, MUST NOT watch any library file, and MUST NOT reload one. A file on disk under a directory named `prism`, the compiler repository's `library/prism/` included, MUST NOT change what a session runs; a library edit takes effect when `prism` is built again and the session started again.

#### Scenario: Editing the library's sources on disk does nothing
- **WHEN** a Rust test of the watch session runs `app/main.prism`, which imports `/prism/core` and prints `1`, in a workspace that also holds `prism/core.prism` declaring `public fun println(x: Int) {}`, then changes that file, then saves `app/main.prism` printing `2`
- **THEN** stdout is `1` then `2`, the save reloads `app/main.prism` alone, and the session never reads or names the workspace's `prism/core.prism`
