//! Binding records of Rust modules (`rust-packages`): the format `#[prism::export]` writes (D13),
//! read from a built library without loading it (D14), sorted and hashed per item (D3), and the
//! Prism declarations a module gives (D11).

pub mod object_file;
pub mod spawn;
pub mod umbrella;

use prism_abi::{ContentHash, DeterministicHasher};
use prism_object::foreign::{ForeignType, RECORD_HEADER_SIZE, RECORD_MAGIC, RECORD_VERSION};
use std::fmt::Write as _;
use std::path::Path;

/// One exported function, as its record describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingItem {
    pub rust_name: String,
    /// Its name in Prism: the Rust name in `camelCase`.
    pub prism_name: String,
    /// The symbol of its shim.
    pub symbol: String,
    pub parameters: Vec<(String, ForeignType)>,
    pub result: ForeignType,
    /// The record's bytes, which the loaded library's exported record must equal (D16).
    pub record: Vec<u8>,
}

impl BindingItem {
    /// The item's hash (D3): its Prism name, its parameters' names and types, its result and
    /// its shim's symbol, which is what a file that names it is checked and compiled against.
    pub fn hash(&self) -> ContentHash {
        let mut hasher = DeterministicHasher::new();
        hasher.write_str("prism-binding-item");
        hasher.write_str(&self.prism_name);
        hasher.write_str(&self.symbol);
        hasher.write_u64(self.parameters.len() as u64);
        for (name, ty) in &self.parameters {
            hasher.write_str(name);
            hasher.write_u8(*ty as u8);
        }
        hasher.write_u8(self.result as u8);
        hasher.finish()
    }

    /// The symbol of the item's exported record.
    pub fn record_symbol(&self) -> String {
        match self
            .symbol
            .strip_prefix(prism_object::foreign::SHIM_SYMBOL_PREFIX)
        {
            Some(rest) => format!("{}{}", prism_object::foreign::RECORD_SYMBOL_PREFIX, rest),
            None => String::new(),
        }
    }

    /// The parameters as Prism writes them: `name: String, count: Int`.
    fn parameter_list(&self) -> String {
        let parameters: Vec<String> = self
            .parameters
            .iter()
            .map(|(name, ty)| format!("{}: {}", name, ty.prism_name()))
            .collect();
        parameters.join(", ")
    }

    /// The declaration a file that imports the module sees, without a body.
    pub fn declaration(&self) -> String {
        let mut text = format!("public fun {}({})", self.prism_name, self.parameter_list());
        if self.result != ForeignType::Unit {
            let _ = write!(text, ": {}", self.result.prism_name());
        }
        text
    }
}

/// Why a library's records could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordError(pub String);

impl std::fmt::Display for RecordError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A reader of one record's body.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, RecordError> {
        let byte = *self
            .bytes
            .get(self.at)
            .ok_or_else(|| RecordError("a binding record ends early".to_string()))?;
        self.at += 1;
        Ok(byte)
    }

    fn text(&mut self) -> Result<String, RecordError> {
        let length = self.byte()? as usize;
        let bytes = self
            .bytes
            .get(self.at..self.at + length)
            .ok_or_else(|| RecordError("a binding record ends early".to_string()))?;
        self.at += length;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| RecordError("a binding record holds a name that is not UTF-8".to_string()))
    }

    fn ty(&mut self) -> Result<ForeignType, RecordError> {
        let code = self.byte()?;
        ForeignType::from_code(code)
            .ok_or_else(|| RecordError(format!("a binding record holds the unknown type {}", code)))
    }
}

/// The items of a records' section, in the order the section holds them. The linker may pad
/// between the statics of different objects, with zeros, which are skipped.
pub fn parse_records(section: &[u8]) -> Result<Vec<BindingItem>, RecordError> {
    let mut items = Vec::new();
    let mut at = 0;
    while at < section.len() {
        if section[at] == 0 {
            at += 1;
            continue;
        }
        let header = section
            .get(at..at + RECORD_HEADER_SIZE)
            .ok_or_else(|| RecordError("a binding record ends early".to_string()))?;
        if header[..3] != RECORD_MAGIC {
            return Err(RecordError(
                "the records' section holds bytes that are no binding record".to_string(),
            ));
        }
        if header[3] != RECORD_VERSION {
            return Err(RecordError(format!(
                "a binding record has format version {}, and this compiler reads version {}: \
                 build the crate against the `prism` crate of this compiler",
                header[3], RECORD_VERSION
            )));
        }
        let length = u16::from_le_bytes([header[4], header[5]]) as usize;
        let end = at + RECORD_HEADER_SIZE + length;
        let record = section
            .get(at..end)
            .ok_or_else(|| RecordError("a binding record ends early".to_string()))?;
        let mut reader = Reader {
            bytes: &record[RECORD_HEADER_SIZE..],
            at: 0,
        };
        let rust_name = reader.text()?;
        let prism_name = reader.text()?;
        let symbol = reader.text()?;
        let count = reader.byte()? as usize;
        let mut parameters = Vec::with_capacity(count);
        for _ in 0..count {
            let name = reader.text()?;
            let ty = reader.ty()?;
            if ty == ForeignType::Unit {
                return Err(RecordError(format!(
                    "the binding record of '{}' has a parameter of type Unit",
                    rust_name
                )));
            }
            parameters.push((name, ty));
        }
        let result = reader.ty()?;
        if reader.at != length {
            return Err(RecordError(format!(
                "the binding record of '{}' is longer than its contents",
                rust_name
            )));
        }
        items.push(BindingItem {
            rust_name,
            prism_name,
            symbol,
            parameters,
            result,
            record: record.to_vec(),
        });
        at = end;
    }
    Ok(items)
}

/// A Rust module's binding record: its items sorted by Prism name, each named once (D3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BindingModule {
    pub items: Vec<BindingItem>,
}

impl BindingModule {
    /// The module of `items`: sorted, and refused when two share a Prism name or one's name is
    /// a keyword of Prism, which no file could call.
    pub fn new(mut items: Vec<BindingItem>) -> Result<Self, RecordError> {
        items.sort_by(|a, b| a.prism_name.cmp(&b.prism_name));
        for pair in items.windows(2) {
            if pair[0].prism_name == pair[1].prism_name {
                return Err(RecordError(format!(
                    "the Rust functions '{}' and '{}' are both '{}' in Prism",
                    pair[0].rust_name, pair[1].rust_name, pair[0].prism_name
                )));
            }
        }
        for item in &items {
            if !is_valid_prism_identifier(&item.symbol) {
                return Err(RecordError(format!(
                    "the Rust function '{}' has shim symbol '{}', which is not a valid Prism identifier",
                    item.rust_name, item.symbol
                )));
            }
            let names = std::iter::once(&item.prism_name)
                .chain(item.parameters.iter().map(|(name, _)| name));
            for name in names {
                if prism_lexer::TokenKind::keyword_from_str(name).is_some() {
                    return Err(RecordError(format!(
                        "the Rust function '{}' uses the name '{}', a keyword of Prism",
                        item.rust_name, name
                    )));
                }
                if !is_valid_prism_identifier(name) {
                    return Err(RecordError(format!(
                        "the Rust function '{}' uses the name '{}', which is not a valid Prism identifier",
                        item.rust_name, name
                    )));
                }
            }
            let mut seen_parameters =
                std::collections::HashSet::with_capacity(item.parameters.len());
            for (name, _) in &item.parameters {
                if !seen_parameters.insert(name.as_str()) {
                    return Err(RecordError(format!(
                        "the Rust function '{}' has duplicate parameter name '{}' in Prism",
                        item.rust_name, name
                    )));
                }
            }
        }
        Ok(Self { items })
    }

    /// The module of the records in the library at `path`, read without loading it.
    pub fn read_library(path: &Path) -> Result<Self, RecordError> {
        let file = std::fs::read(path)
            .map_err(|error| RecordError(format!("cannot read {}: {}", path.display(), error)))?;
        Self::from_library_bytes(&file)
            .map_err(|RecordError(reason)| RecordError(format!("{}: {}", path.display(), reason)))
    }

    /// The module of the records in the library file `file`.
    pub fn from_library_bytes(file: &[u8]) -> Result<Self, RecordError> {
        Self::new(read_library_items(file)?)
    }
}

/// All raw binding items in the records section of the library file `file`, before per-module
/// sorting and duplicate-name checks.
pub fn read_library_items(file: &[u8]) -> Result<Vec<BindingItem>, RecordError> {
    let section = object_file::records_section(file).map_err(RecordError)?;
    parse_records(section.unwrap_or_default())
}

impl BindingModule {
    /// The item named `name` in Prism.
    pub fn item(&self, name: &str) -> Option<&BindingItem> {
        self.items
            .binary_search_by(|item| item.prism_name.as_str().cmp(name))
            .ok()
            .map(|index| &self.items[index])
    }

    /// The Prism source a file that imports the module is checked against (D11): for each item
    /// an external named by its shim's symbol, and the public function that calls it, both
    /// `@TrackCaller`, so that the shim gets the location of the Prism call.
    pub fn prism_source(&self) -> String {
        let mut source = String::from(
            "// The binding record of a Rust module, as the compiler checks it: no file holds it.\n",
        );
        for item in &self.items {
            let parameters = item.parameter_list();
            let result = item.result.prism_name();
            let arguments: Vec<&str> = item
                .parameters
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            // The external borrows each string (`&String`): the caller lends it, with no count,
            // and the shim reads the reference from the place it is given.
            let borrowed: Vec<String> = item
                .parameters
                .iter()
                .map(|(name, ty)| match ty {
                    ForeignType::String => format!("{}: &String", name),
                    other => format!("{}: {}", name, other.prism_name()),
                })
                .collect();
            let _ = writeln!(
                source,
                "@TrackCaller private external fun {}({}): {}",
                item.symbol,
                borrowed.join(", "),
                result
            );
            let _ = writeln!(
                source,
                "@TrackCaller public fun {}({}): {} = {}({})",
                item.prism_name,
                parameters,
                result,
                item.symbol,
                arguments.join(", ")
            );
        }
        source
    }

    /// What `prism bindings` prints: each item's declaration, one per line.
    pub fn declarations(&self) -> String {
        let mut text = String::new();
        for item in &self.items {
            text.push_str(&item.declaration());
            text.push('\n');
        }
        text
    }

    /// The hash of the items whose names `names` gives: what a file whose text names them
    /// takes into its key (D3).
    pub fn hash_for(&self, names: impl Fn(&str) -> bool) -> ContentHash {
        let mut hasher = DeterministicHasher::new();
        hasher.write_str("prism-binding-module");
        for item in self.items.iter().filter(|item| names(&item.prism_name)) {
            hasher.write_hash(&item.hash());
        }
        hasher.finish()
    }

    /// The module's records, concatenated in order: what the build cache keeps.
    pub fn encode(&self) -> Vec<u8> {
        self.items
            .iter()
            .flat_map(|item| item.record.iter().copied())
            .collect()
    }
}

/// Whether `name` is a lexically valid Prism identifier (non-empty ASCII `[A-Za-z_][A-Za-z0-9_]*`).
fn is_valid_prism_identifier(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

/// The identifiers of `source`, each once: a cheap over-approximation of the names a file uses,
/// which is all a key needs (an identifier in a comment or a string only costs a check).
pub fn identifiers(source: &str) -> std::collections::HashSet<&str> {
    let mut names = std::collections::HashSet::new();
    let bytes = source.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = at;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            names.insert(&source[start..at]);
        } else if byte.is_ascii_digit() {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    names
}

#[cfg(test)]
mod tests;
