## ADDED Requirements

### Requirement: Rust Module Errors Have Codes
A Rust module whose crate does not build, whose library holds no readable records, or whose records give two items one Prism name or a keyword as a name MUST be reported as `E1011` (`RustModule`) at the import that names it. A library that `prism run` refuses to load MUST be reported as `E6006` (`ForeignLibraryRefused`), naming the reason. Both MUST be added to the catalog.

#### Scenario: The catalog lists them
- **WHEN** the catalog is read
- **THEN** it lists `E1011` under `E1xxx` and `E6006` under `E6xxx`, with their meanings
