// Scratch model for `strings-as-objects`: how a UTF-16 position is found in UTF-8 text.
// Standalone: rustc -O index_model.rs && ./index_model
//
// Designs:
//   scan      no index: walk from the start (what `prism_rt_string_character` does today, in scalars)
//   crumbsN   byte offsets every N UTF-16 units, stored after the text (built at creation)
//   cursor    a one-entry cache of the last (string, unit, byte) position, walked from the nearest
//             of the start, the cursor and the end
//   both      crumbs64 with the cursor in front
// Workloads: sequential `s[i]`, random `s[i]`, sequential 8-unit `substring`s, random 16-unit ones.
// Texts: ASCII, Latin (French-like, 8% two-byte letters), CJK (three-byte), emoji (four-byte, pairs).

use std::hint::black_box;
use std::time::Instant;

// ---------- text ----------

fn lcg(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state >> 33
}

fn make_text(kind: &str, units: usize) -> String {
    let mut s = String::new();
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut count = 0usize;
    let latin = ['é', 'è', 'à', 'ç', 'ö', 'ü', 'ß', 'ñ'];
    while count < units {
        let r = lcg(&mut seed);
        let c: char = match kind {
            "ascii" => {
                if r % 6 == 0 { ' ' } else { (b'a' + (r % 26) as u8) as char }
            }
            "latin" => {
                if r % 6 == 0 { ' ' } else if r % 100 < 8 { latin[(r % 8) as usize] } else { (b'a' + (r % 26) as u8) as char }
            }
            "cjk" => {
                if r % 12 == 0 { ' ' } else { char::from_u32(0x4E00 + (r % 0x5000) as u32).unwrap() }
            }
            "emoji" => {
                if r % 3 == 0 { ' ' } else { char::from_u32(0x1F600 + (r % 0x40) as u32).unwrap() }
            }
            _ => unreachable!(),
        };
        let n = c.len_utf16();
        if count + n > units { s.push(' '); count += 1; } else { s.push(c); count += n; }
    }
    s
}

// ---------- the string model ----------

struct Text {
    bytes: Vec<u8>,      // UTF-8 (padded with 8 zero bytes so that word reads stay in bounds)
    byte_length: usize,
    units: usize,        // UTF-16 length
    ascii: bool,
    crumbs: Vec<u32>,    // crumbs[k] = byte offset of unit (k + 1) * stride
    stride: usize,
}

#[inline(always)]
fn width(lead: u8) -> usize {
    if lead < 0x80 { 1 } else if lead < 0xE0 { 2 } else if lead < 0xF0 { 3 } else { 4 }
}

const LOW: u64 = 0x0101_0101_0101_0101;

#[inline(always)]
fn units_in_word(w: u64) -> u32 {
    // Lead bytes (not 10xxxxxx) start one unit; leads >= 0xF0 start two.
    let continuation = (w >> 7) & !(w >> 6) & LOW;
    let four = (w >> 7) & (w >> 6) & (w >> 5) & (w >> 4) & LOW;
    8 - continuation.count_ones() + four.count_ones()
}

fn count_units(bytes: &[u8]) -> (usize, bool) {
    let mut units = 0usize;
    let mut high = 0u64;
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let w = u64::from_le_bytes(chunk.try_into().unwrap());
        high |= w;
        units += units_in_word(w) as usize;
    }
    for &b in chunks.remainder() {
        high |= b as u64;
        if b & 0xC0 != 0x80 { units += 1; }
        if b >= 0xF0 { units += 1; }
    }
    (units, high & 0x8080_8080_8080_8080 == 0)
}

impl Text {
    fn new(s: &str, stride: usize) -> Text {
        let (units, ascii) = count_units(s.as_bytes());
        let mut bytes = s.as_bytes().to_vec();
        let byte_length = bytes.len();
        bytes.extend_from_slice(&[0u8; 16]);
        let mut text = Text { bytes, byte_length, units, ascii, crumbs: Vec::new(), stride };
        if !ascii && stride > 0 {
            text.fill_crumbs();
        }
        text
    }

    fn fill_crumbs(&mut self) {
        let stride = self.stride;
        let mut unit = 0usize;
        let mut next = stride;
        let mut p = 0usize;
        while p < self.byte_length {
            let w = width(self.bytes[p]);
            let u = if w == 4 { 2 } else { 1 };
            // A crumb is the scalar that holds the unit: a pair across the boundary is its own start.
            if unit + u > next {
                self.crumbs.push(p as u32 | if unit < next { 0x8000_0000 } else { 0 });
                next += stride;
            } else if unit == next {
                self.crumbs.push(p as u32);
                next += stride;
            }
            unit += u;
            p += w;
        }
    }

    /// Walks forward from the scalar start `p`, which is at unit `unit`, to the unit `target`:
    /// the byte offset of the scalar that holds it and whether it is that scalar's low surrogate.
    #[inline(always)]
    fn walk_scalar(&self, mut p: usize, unit: usize, target: usize) -> (usize, bool) {
        let mut need = target - unit;
        while need > 0 {
            let w = width(self.bytes[p]);
            let u = if w == 4 { 2 } else { 1 };
            if u > need { return (p, true); }
            need -= u;
            p += w;
        }
        (p, false)
    }

    /// The same walk, eight bytes at a time: whole words while their units fit, then the lead
    /// that holds the unit, found in its word without a loop (a prefix sum of the lead bits) when
    /// the word holds no pair, and one scalar at a time otherwise.
    #[inline(always)]
    fn walk_words(&self, mut p: usize, unit: usize, target: usize) -> (usize, bool) {
        let mut need = (target - unit) as u64;
        loop {
            let w = u64::from_le_bytes(self.bytes[p..p + 8].try_into().unwrap());
            let leads = !((w >> 7) & !(w >> 6)) & LOW;
            let four = (w >> 7) & (w >> 6) & (w >> 5) & (w >> 4) & LOW;
            let units = (leads.count_ones() + four.count_ones()) as u64;
            if units <= need {
                need -= units;
                p += 8;
                continue;
            }
            if four == 0 {
                // Byte i of the product holds the number of leads in bytes 0..=i.
                let prefix = leads.wrapping_mul(LOW);
                let reached = ((prefix | 0x8080_8080_8080_8080) - (need + 1) * LOW) & 0x8080_8080_8080_8080;
                return (p + (reached.trailing_zeros() / 8) as usize, false);
            }
            // The unit is in a word that holds a pair: one scalar at a time through it.
            while self.bytes[p] & 0xC0 == 0x80 { p += 1; }
            loop {
                let width = width(self.bytes[p]);
                let units = if width == 4 { 2 } else { 1 };
                if need == 0 { return (p, false); }
                if units > need { return (p, true); }
                need -= units;
                p += width;
            }
        }
    }

    #[inline(always)]
    fn crumb_start(&self, target: usize) -> (usize, usize, bool) {
        let block = target / self.stride;
        if block == 0 { return (0, 0, false); }
        let crumb = self.crumbs[block - 1];
        let split = crumb & 0x8000_0000 != 0;
        let byte = (crumb & 0x7FFF_FFFF) as usize;
        // A split crumb is a pair whose low surrogate is the block's first unit.
        (byte, block * self.stride - split as usize, split)
    }

    #[inline(always)]
    fn locate_crumbs(&self, target: usize, words: bool) -> (usize, bool) {
        if self.ascii { return (target, false); }
        let (byte, unit, _) = self.crumb_start(target);
        // A block of only ASCII: as many bytes as units, so the position is an addition.
        let block = target / self.stride;
        let end = if block < self.crumbs.len() { (self.crumbs[block] & 0x7FFF_FFFF) as usize } else { self.byte_length };
        let end_unit = if block < self.crumbs.len() { (block + 1) * self.stride - (self.crumbs[block] >> 31) as usize } else { self.units };
        if end - byte == end_unit - unit {
            return (byte + (target - unit), false);
        }
        if words { self.walk_words(byte, unit, target) } else { self.walk_scalar(byte, unit, target) }
    }

    #[inline(always)]
    fn unit_at_position(&self, byte: usize, low: bool) -> u16 {
        let b0 = self.bytes[byte];
        if b0 < 0x80 { return b0 as u16; }
        let w = width(b0);
        if w == 2 {
            (((b0 & 0x1F) as u16) << 6) | (self.bytes[byte + 1] & 0x3F) as u16
        } else if w == 3 {
            (((b0 & 0x0F) as u16) << 12) | (((self.bytes[byte + 1] & 0x3F) as u16) << 6) | (self.bytes[byte + 2] & 0x3F) as u16
        } else {
            let scalar = (((b0 & 0x07) as u32) << 18)
                | (((self.bytes[byte + 1] & 0x3F) as u32) << 12)
                | (((self.bytes[byte + 2] & 0x3F) as u32) << 6)
                | (self.bytes[byte + 3] & 0x3F) as u32;
            let v = scalar - 0x10000;
            if low { 0xDC00 | (v & 0x3FF) as u16 } else { 0xD800 | (v >> 10) as u16 }
        }
    }
}

// ---------- the cursor ----------

struct Cursor { text: *const u8, unit: usize, byte: usize }
static mut CURSOR: Cursor = Cursor { text: std::ptr::null(), unit: 0, byte: 0 };

impl Text {
    #[inline(always)]
    fn walk_back(&self, mut p: usize, unit: usize, target: usize) -> (usize, bool) {
        let mut unit = unit;
        while unit > target {
            p -= 1;
            while self.bytes[p] & 0xC0 == 0x80 { p -= 1; }
            unit -= if self.bytes[p] >= 0xF0 { 2 } else { 1 };
        }
        // Stepping over a pair may pass the target by one: it is then the pair's low surrogate.
        (p, unit < target)
    }

    #[inline(always)]
    fn locate_cursor(&self, target: usize, crumbs: bool) -> (usize, bool) {
        if self.ascii { return (target, false); }
        #[allow(static_mut_refs)]
        let cursor = unsafe { &mut CURSOR };
        let (byte, low) = if cursor.text == self.bytes.as_ptr() {
            let (cu, cb) = (cursor.unit, cursor.byte);
            if target >= cu {
                let forward = target - cu;
                if crumbs && forward > self.stride {
                    self.locate_crumbs(target, true)
                } else if !crumbs && self.units - target < forward {
                    self.walk_back(self.byte_length, self.units, target)
                } else {
                    self.walk_words(cb, cu, target)
                }
            } else {
                let back = cu - target;
                if crumbs && back > self.stride {
                    self.locate_crumbs(target, true)
                } else if !crumbs && target < back {
                    self.walk_words(0, 0, target)
                } else {
                    self.walk_back(cb, cu, target)
                }
            }
        } else if crumbs {
            self.locate_crumbs(target, true)
        } else if target < self.units / 2 {
            self.walk_words(0, 0, target)
        } else {
            self.walk_back(self.byte_length, self.units, target)
        };
        cursor.text = self.bytes.as_ptr();
        // The cursor is a scalar start: for a low surrogate, the unit of its high one.
        cursor.unit = target - low as usize;
        cursor.byte = byte;
        (byte, low)
    }
}

// ---------- designs ----------

#[derive(Clone, Copy, PartialEq)]
enum Design { Scan, Crumbs, CrumbsWords, Cursor, Both }

impl Text {
    #[inline(always)]
    fn locate(&self, design: Design, target: usize) -> (usize, bool) {
        match design {
            Design::Scan => if self.ascii { (target, false) } else { self.walk_scalar(0, 0, target) },
            Design::Crumbs => self.locate_crumbs(target, false),
            Design::CrumbsWords => self.locate_crumbs(target, true),
            Design::Cursor => self.locate_cursor(target, false),
            Design::Both => self.locate_cursor(target, true),
        }
    }
}

// ---------- reference ----------

fn check(text: &Text, source: &str, design: Design) {
    let units: Vec<u16> = source.encode_utf16().collect();
    assert_eq!(units.len(), text.units);
    let mut seed = 7u64;
    for i in 0..units.len().min(5000) {
        let (byte, low) = text.locate(design, i);
        assert_eq!(text.unit_at_position(byte, low), units[i], "sequential {}", i);
    }
    for _ in 0..5000 {
        let i = (lcg(&mut seed) as usize) % units.len();
        let (byte, low) = text.locate(design, i);
        assert_eq!(text.unit_at_position(byte, low), units[i], "random {}", i);
    }
    for i in (0..units.len().min(5000)).rev() {
        let (byte, low) = text.locate(design, i);
        assert_eq!(text.unit_at_position(byte, low), units[i], "backward {}", i);
    }
}

// ---------- timing ----------

fn time(mut f: impl FnMut() -> u64, operations: usize) -> f64 {
    // The best of seven runs, in nanoseconds per operation.
    let mut best = f64::MAX;
    for _ in 0..7 {
        let start = Instant::now();
        black_box(f());
        let elapsed = start.elapsed().as_nanos() as f64 / operations as f64;
        if elapsed < best { best = elapsed; }
    }
    best
}

fn sequential(text: &Text, design: Design, rounds: usize) -> f64 {
    time(|| {
        let mut sum = 0u64;
        for _ in 0..rounds {
            for i in 0..text.units {
                let (byte, low) = text.locate(design, black_box(i));
                sum += text.unit_at_position(byte, low) as u64;
            }
        }
        sum
    }, rounds * text.units)
}

fn random(text: &Text, design: Design, operations: usize) -> f64 {
    time(|| {
        let mut sum = 0u64;
        let mut seed = 42u64;
        for _ in 0..operations {
            let i = (lcg(&mut seed) as usize) % text.units;
            let (byte, low) = text.locate(design, i);
            sum += text.unit_at_position(byte, low) as u64;
        }
        sum
    }, operations)
}

/// `substring(start, end)` without the allocation: the two positions and a copy of the bytes.
#[inline(always)]
fn substring(text: &Text, design: Design, start: usize, end: usize, out: &mut [u8; 256]) -> usize {
    let (from, _) = text.locate(design, start);
    let (to, _) = if end == text.units { (text.byte_length, false) } else { text.locate(design, end) };
    let n = (to - from).min(256);
    out[..n].copy_from_slice(&text.bytes[from..from + n]);
    n
}

fn tokens(text: &Text, design: Design, rounds: usize) -> f64 {
    let count = text.units / 8;
    time(|| {
        let mut out = [0u8; 256];
        let mut sum = 0u64;
        for _ in 0..rounds {
            let mut i = 0;
            while i + 8 <= text.units {
                sum += substring(text, design, black_box(i), i + 8, &mut out) as u64 + out[0] as u64;
                i += 8;
            }
        }
        sum
    }, rounds * count)
}

fn random_substrings(text: &Text, design: Design, operations: usize) -> f64 {
    time(|| {
        let mut out = [0u8; 256];
        let mut sum = 0u64;
        let mut seed = 99u64;
        for _ in 0..operations {
            let i = (lcg(&mut seed) as usize) % (text.units - 16);
            sum += substring(text, design, i, i + 16, &mut out) as u64 + out[0] as u64;
        }
        sum
    }, operations)
}

fn main() {
    let designs: [(&str, Design, usize); 5] = [
        ("scan", Design::Scan, 64),
        ("crumbs64w", Design::CrumbsWords, 64),
        ("crumbs32w", Design::CrumbsWords, 32),
        ("cursor", Design::Cursor, 0),
        ("both64", Design::Both, 64),
    ];
    let sizes = [100usize, 2_000, 200_000];
    println!("ns per operation, best of 7 (seq = sequential s[i], rnd = random s[i], tok = sequential 8-unit substring, sub = random 16-unit substring)");
    for kind in ["ascii", "latin", "cjk", "emoji"] {
        for &units in &sizes {
            let source = make_text(kind, units);
            println!("\n{} {} units, {} bytes", kind, units, source.len());
            println!("{:<10} {:>8} {:>8} {:>8} {:>8} {:>10}", "design", "seq", "rnd", "tok", "sub", "index B");
            for (name, design, stride) in designs {
                let text = Text::new(&source, stride);
                check(&text, &source, design);
                // Keep slow designs bounded.
                let slow = matches!(design, Design::Scan) || (matches!(design, Design::Cursor));
                if design == Design::Scan && units >= 200_000 && kind != "ascii" {
                    // Quadratic: one random run only, to show the order of magnitude.
                    let rnd = random(&text, design, 300);
                    println!("{:<10} {:>8} {:>8.0} {:>8} {:>8} {:>10}", name, "-", rnd, "-", "-", 0);
                    continue;
                }
                let budget = if slow && units >= 200_000 && kind != "ascii" { 2_000 } else { 2_000_000 };
                let seq_rounds = (if design == Design::Scan && kind != "ascii" { (2_000_000 / (units * units / 2 + 1)).max(1) } else { 4_000_000 / units }).max(1);
                let seq = sequential(&text, design, seq_rounds);
                let rnd = random(&text, design, budget);
                let tok = tokens(&text, design, seq_rounds);
                let sub = random_substrings(&text, design, budget);
                println!("{:<10} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>10}", name, seq, rnd, tok, sub, text.crumbs.len() * 4);
            }
        }
    }
}
