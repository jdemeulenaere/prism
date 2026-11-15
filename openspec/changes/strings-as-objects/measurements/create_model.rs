// Scratch model for `strings-as-objects`: what creating a string from UTF-8 costs when its
// UTF-16 length and its breadcrumbs are computed at creation, against a plain copy.
// Standalone: rustc --edition 2021 -O create_model.rs && ./create_model
// The object is written into a buffer allocated once, so that only the passes are timed.

use std::hint::black_box;
use std::time::Instant;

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
            "ascii" => if r % 6 == 0 { ' ' } else { (b'a' + (r % 26) as u8) as char },
            "latin" => if r % 6 == 0 { ' ' } else if r % 100 < 8 { latin[(r % 8) as usize] } else { (b'a' + (r % 26) as u8) as char },
            "cjk" => if r % 12 == 0 { ' ' } else { char::from_u32(0x4E00 + (r % 0x5000) as u32).unwrap() },
            "emoji" => if r % 3 == 0 { ' ' } else { char::from_u32(0x1F600 + (r % 0x40) as u32).unwrap() },
            _ => unreachable!(),
        };
        let n = c.len_utf16();
        if count + n > units { s.push(' '); count += 1; } else { s.push(c); count += n; }
    }
    s
}

fn time(mut f: impl FnMut() -> u64, operations: usize) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..9 {
        let start = Instant::now();
        black_box(f());
        let elapsed = start.elapsed().as_nanos() as f64 / operations as f64;
        if elapsed < best { best = elapsed; }
    }
    best
}

const LOW: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x8080_8080_8080_8080;
const STRIDE: usize = 64;

#[inline(always)]
fn word_units(w: u64) -> (u64, u64) {
    let leads = !((w >> 7) & !(w >> 6)) & LOW;
    let four = (w >> 7) & (w >> 6) & (w >> 5) & (w >> 4) & LOW;
    (leads, four)
}

/// The UTF-16 length of `bytes` and whether they are ASCII: one pass, eight bytes at a time.
#[inline(never)]
fn count(bytes: &[u8]) -> (usize, bool) {
    let mut units = 0usize;
    let mut high = 0u64;
    let mut chunks = bytes.chunks_exact(32);
    for chunk in &mut chunks {
        let mut local = 0u32;
        for k in 0..4 {
            let w = u64::from_le_bytes(chunk[8 * k..8 * k + 8].try_into().unwrap());
            high |= w;
            let (leads, four) = word_units(w);
            local += leads.count_ones() + four.count_ones();
        }
        units += local as usize;
    }
    for &b in chunks.remainder() {
        high |= b as u64;
        units += (b & 0xC0 != 0x80) as usize + (b >= 0xF0) as usize;
    }
    (units, high & HIGH == 0)
}

/// The breadcrumbs of `bytes`, which are not ASCII: the byte offset of the scalar holding each
/// unit `k * STRIDE`, with bit 31 set when that unit is the scalar's low surrogate. One pass,
/// eight bytes at a time; a word in which a crumb falls is walked by scalar.
#[inline(never)]
fn crumbs(bytes: &[u8], out: &mut [u32]) -> usize {
    let mut unit = 0usize;
    let mut next = STRIDE;
    let mut k = 0usize;
    let mut p = 0usize;
    let n = bytes.len();
    while p + 8 <= n {
        let w = u64::from_le_bytes(bytes[p..p + 8].try_into().unwrap());
        let (leads, four) = word_units(w);
        let units = (leads.count_ones() + four.count_ones()) as usize;
        if unit + units <= next {
            // The crumb, if it is exactly here, is the first lead after this word.
            unit += units;
            p += 8;
            continue;
        }
        // A crumb falls in this word.
        if four == 0 {
            let need = (next - unit) as u64;
            let prefix = leads.wrapping_mul(LOW);
            let reached = ((prefix | HIGH) - (need + 1) * LOW) & HIGH;
            out[k] = (p + (reached.trailing_zeros() / 8) as usize) as u32;
            k += 1;
            next += STRIDE;
            unit += units;
            p += 8;
            continue;
        }
        let end = p + 8;
        while p < n && bytes[p] & 0xC0 == 0x80 { p += 1; }
        while p < end && p < n {
            let b = bytes[p];
            let width = if b < 0x80 { 1 } else if b < 0xE0 { 2 } else if b < 0xF0 { 3 } else { 4 };
            let u = if width == 4 { 2 } else { 1 };
            if unit + u > next {
                out[k] = p as u32 | if unit < next { 0x8000_0000 } else { 0 };
                k += 1;
                next += STRIDE;
            }
            unit += u;
            p += width;
        }
    }
    while p < n {
        let b = bytes[p];
        if b & 0xC0 == 0x80 { p += 1; continue; }
        let width = if b < 0x80 { 1 } else if b < 0xE0 { 2 } else if b < 0xF0 { 3 } else { 4 };
        let u = if width == 4 { 2 } else { 1 };
        if unit + u > next {
            out[k] = p as u32 | if unit < next { 0x8000_0000 } else { 0 };
            k += 1;
            next += STRIDE;
        }
        unit += u;
        p += width;
    }
    k
}

/// The crumbs by the definition, one scalar at a time: the reference `crumbs` is checked against.
fn crumbs_reference(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut unit = 0usize;
    let mut next = STRIDE;
    for (p, c) in text.char_indices() {
        let u = c.len_utf16();
        if unit + u > next {
            out.push(p as u32 | if unit < next { 0x8000_0000 } else { 0 });
            next += STRIDE;
        }
        unit += u;
    }
    out
}

fn main() {
    println!("creation from UTF-8 into a ready block, ns per string: copy | copy + length and ASCII test | copy + length + breadcrumbs");
    for kind in ["ascii", "latin", "cjk", "emoji"] {
        for units in [16usize, 100, 2_000, 200_000] {
            let source = make_text(kind, units);
            let bytes = source.as_bytes();
            let (length, ascii) = count(bytes);
            assert_eq!(length, source.encode_utf16().count());
            assert_eq!(ascii, source.is_ascii());
            let reference = crumbs_reference(&source);
            let mut index = vec![0u32; reference.len() + 2];
            if !ascii {
                let made = crumbs(bytes, &mut index);
                // The reference emits a crumb for the unit `length` itself when the text ends on a boundary; the object keeps (length - 1) / STRIDE.
                let kept = (length - 1) / STRIDE;
                assert!(made >= kept, "{} {}: {} crumbs, {} kept", kind, units, made, kept);
                assert_eq!(&index[..kept], &reference[..kept], "{} {}", kind, units);
            }
            let mut block = vec![0u8; bytes.len() + 64];
            let operations = (60_000_000 / (bytes.len() + 60)).max(30);
            let copy = time(|| {
                let mut sum = 0u64;
                for _ in 0..operations {
                    let b = black_box(bytes);
                    block[8..8 + b.len()].copy_from_slice(b);
                    sum += block[8] as u64;
                }
                sum
            }, operations);
            let counted = time(|| {
                let mut sum = 0u64;
                for _ in 0..operations {
                    let b = black_box(bytes);
                    let (length, ascii) = count(b);
                    block[8..8 + b.len()].copy_from_slice(b);
                    sum += length as u64 + ascii as u64 + block[8] as u64;
                }
                sum
            }, operations);
            let indexed = time(|| {
                let mut sum = 0u64;
                for _ in 0..operations {
                    let b = black_box(bytes);
                    let (length, ascii) = count(b);
                    block[8..8 + b.len()].copy_from_slice(b);
                    if !ascii && length > STRIDE {
                        sum += crumbs(b, &mut index) as u64;
                    }
                    sum += length as u64 + block[8] as u64;
                }
                sum
            }, operations);
            let kept = if ascii || length <= STRIDE { 0 } else { (length - 1) / STRIDE };
            println!("{:<6} {:>7} units {:>7} bytes  {:>9.1} {:>9.1} {:>9.1}   +{:.3} and +{:.3} ns per byte   index {} B ({:.1} %)",
                kind, units, bytes.len(), copy, counted, indexed,
                (counted - copy) / bytes.len() as f64, (indexed - copy) / bytes.len() as f64,
                4 * kept, 400.0 * kept as f64 / bytes.len() as f64);
        }
    }
}
