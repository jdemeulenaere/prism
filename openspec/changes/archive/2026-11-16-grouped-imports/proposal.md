# Proposal

## Why

A file imports every file it depends on, one line each (D-013), and the library is small files named after Compose's own (one component each), so a UI file's header is long: the counter example has 10 import lines, the todo screen 18 and the tour 39, most of them repeating one directory (`/prism/compose/ui/...`). The user decided on 2026-11-16 (D-022) that `import /prism/compose/material3/{button, text}` is shorthand for one import line per name of one directory. Each name is still one file, so a file's dependencies are still read from its text.

## What Changes

- **Grouped import lines.** `import /a/b/{c, d}` imports `/a/b/c` and `/a/b/d`; `import /{a, b}` imports two files of the workspace root; `import {model, screen}` imports two files beside the importing file. The braces hold one or more file names, separated by commas, with an optional trailing comma, over one line or several. A group means exactly its expansion, in order: every rule of an import line (a missing file, a directory, an import of the file itself, a file imported twice, two imports giving one name) applies to each name.
- **Malformed groups are syntax errors** (`E2001`): an empty group, a name with `/`, `.`, `..` or `*`, a nested group, a group after a sibling path (`import a/{b}`, as `import a/b` is today), anything after the closing brace on its line, and `as`.
- **Import errors name their place.** `E1002`, `E1005` and `E1006` show the importing file, line and column of the import (of the name, in a group), for every import: a grouped name's expanded path is not written in the file.
- **`prism fmt`** prints a group as a comma list (joined when it fits, one name per line when it does not or when written with a trailing comma), sorts the names inside it and sorts import lines by their text, prints a group of one as a plain import line, and never merges or splits import lines otherwise.
- **The examples and the bundled library** use a group where a file imports three or more files of one directory.
- Not changed: no star imports, no aliases, no default imports, no import of a directory (D-013, D-021 stand). Help texts that name an import to add still suggest one plain line.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: "Import Declarations" admits the group form; a new requirement states the grouped form and its malformed shapes.
- `package-resolution`: a grouped import is one import per name; import errors name their place.
- `formatting`: how a group is printed; "Imports Are Sorted" sorts lines by their text and the names of a group.
- `build-cache`: a grouped line gives its importers the keys of its expansion (only the file's own source text changes).
- `system-invariants`: "Zero Mandatory Build Files and Zero Marker Files" names the grouped form among the import lines a file's dependencies are read from.

## Impact

- Code: `prism-ast` (`ImportDecl` records the group it was written in), `prism-parser` (the group form and its errors), `prism-resolver` (the place of an import error), `prism-pipeline` (rendering it), `prism-formatter` (printing, sorting, the corpus test's comparison of imports), `prism-cli` (fixtures, a `compile_timing` shape).
- Nothing downstream of the parser changes: the resolver, the ABI, the build cache, the precompiled library and the watch session read the expanded imports, so the graph, the keys and the ABI hash inputs of a grouped line are those of its lines.
- Sources: `examples/`, `library/` (rebuilt into the precompiled image), `docs/guide/prism-for-kotlin-developers.md`, `AGENTS.md` section 2.
