// Scratch model for `strings-as-objects`: what a string object costs to make, copy, compare,
// hash, and whether short strings should live in the word.
// Standalone: rustc --edition 2021 -O object_model.rs && ./object_model
//
// The allocator is a model of the runtime's pool: one free list per 16-byte size class, popped
// and pushed with no thread-local access (the program thread's fast path).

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

// ---------- the pool model ----------

const CLASSES: usize = 17; // 16, 32, ... 256, and one for larger blocks kept by size
struct Pool { free: [*mut u8; CLASSES] }

impl Pool {
    fn new() -> Pool { Pool { free: [std::ptr::null_mut(); CLASSES] } }

    #[inline(always)]
    unsafe fn allocate(&mut self, size: usize) -> *mut u8 {
        let class = (size + 15) / 16;
        if class < CLASSES {
            let head = self.free[class];
            if !head.is_null() {
                self.free[class] = *(head as *mut *mut u8);
                return head;
            }
        }
        self.allocate_slowly(size)
    }

    #[inline(never)]
    unsafe fn allocate_slowly(&mut self, size: usize) -> *mut u8 {
        let layout = std::alloc::Layout::from_size_align((size + 15) / 16 * 16, 16).unwrap();
        std::alloc::alloc(layout)
    }

    #[inline(always)]
    unsafe fn free(&mut self, block: *mut u8, size: usize) {
        let class = (size + 15) / 16;
        if class < CLASSES {
            *(block as *mut *mut u8) = self.free[class];
            self.free[class] = block;
        } else {
            let layout = std::alloc::Layout::from_size_align((size + 15) / 16 * 16, 16).unwrap();
            std::alloc::dealloc(block, layout);
        }
    }
}

// ---------- the string object ----------
//
//   -16  count word          (65536 per reference; bit 0: static)
//    -8  descriptor
//     0  byte length (u32)
//     4  UTF-16 length (u32)
//     8  bytes ...                     then, for long text that is not ASCII, the breadcrumbs

const HEADER: usize = 16;
const FIELDS: usize = 8;
const ONE: u64 = 1 << 16;
const STRIDE: usize = 64;
const LOW: u64 = 0x0101_0101_0101_0101;

#[inline(always)]
fn units_in_word(w: u64) -> u32 {
    let continuation = (w >> 7) & !(w >> 6) & LOW;
    let four = (w >> 7) & (w >> 6) & (w >> 5) & (w >> 4) & LOW;
    8 - continuation.count_ones() + four.count_ones()
}

#[inline(always)]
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

#[inline(always)]
fn width(lead: u8) -> usize {
    if lead < 0x80 { 1 } else if lead < 0xE0 { 2 } else if lead < 0xF0 { 3 } else { 4 }
}

fn crumb_count(units: usize, ascii: bool) -> usize {
    if ascii || units <= STRIDE { 0 } else { (units - 1) / STRIDE }
}

unsafe fn fill_crumbs(bytes: &[u8], crumbs: *mut u32) {
    // One pass: words whose units all fit before the next crumb are skipped whole.
    let mut unit = 0usize;
    let mut next = STRIDE;
    let mut p = 0usize;
    let mut k = 0usize;
    while p < bytes.len() {
        if p + 8 <= bytes.len() && bytes[p] & 0xC0 != 0x80 {
            let w = u64::from_le_bytes(bytes[p..p + 8].try_into().unwrap());
            let u = units_in_word(w) as usize;
            if unit + u < next {
                unit += u;
                p += 8;
                while p < bytes.len() && bytes[p] & 0xC0 == 0x80 { p += 1; }
                continue;
            }
        }
        let w = width(bytes[p]);
        let u = if w == 4 { 2 } else { 1 };
        if unit + u > next {
            *crumbs.add(k) = p as u32 | if unit < next { 0x8000_0000 } else { 0 };
            k += 1;
            next += STRIDE;
        }
        unit += u;
        p += w;
    }
}

/// 0: copy only (lengths unknown), 1: copy and count, 2: copy, count and breadcrumbs.
unsafe fn create(pool: &mut Pool, text: &[u8], level: u32) -> (*mut u8, usize) {
    let (units, ascii) = if level >= 1 { count_units(text) } else { (0, true) };
    let crumbs = if level >= 2 { crumb_count(units, ascii) } else { 0 };
    let padded = (text.len() + 3) & !3;
    let size = HEADER + FIELDS + padded + 4 * crumbs;
    let block = pool.allocate(size);
    let reference = block.add(HEADER);
    *(block as *mut u64) = ONE;
    *(block.add(8) as *mut u64) = 0xDE5C;
    *(reference as *mut u32) = text.len() as u32;
    *(reference.add(4) as *mut u32) = units as u32;
    std::ptr::copy_nonoverlapping(text.as_ptr(), reference.add(FIELDS), text.len());
    if crumbs > 0 {
        fill_crumbs(text, reference.add(FIELDS + padded) as *mut u32);
    }
    (reference, size)
}

fn creation() {
    println!("\ncreation from UTF-8: ns per string (copy / +count / +count+crumbs), and the last two against the first");
    let mut pool = Pool::new();
    for kind in ["ascii", "latin", "cjk", "emoji"] {
        for units in [16usize, 100, 2_000, 200_000] {
            let source = make_text(kind, units);
            let bytes = source.as_bytes();
            let operations = (40_000_000 / (bytes.len() + 40)).max(20);
            let mut results = [0.0f64; 3];
            for level in 0..3u32 {
                results[level as usize] = time(|| {
                    let mut sum = 0u64;
                    for _ in 0..operations {
                        unsafe {
                            let (reference, size) = create(&mut pool, black_box(bytes), level);
                            sum += *(reference.add(4) as *const u32) as u64;
                            pool.free(reference.sub(HEADER), size);
                        }
                    }
                    sum
                }, operations);
            }
            println!("{:<6} {:>7} units {:>7} bytes  {:>10.1} {:>10.1} {:>10.1}   x{:.2} x{:.2}  index {} B",
                kind, units, bytes.len(), results[0], results[1], results[2],
                results[1] / results[0], results[2] / results[0], 4 * crumb_count(count_units(bytes).0, count_units(bytes).1));
        }
    }
}

// ---------- copies ----------

#[repr(C)]
#[derive(Clone, Copy)]
struct Inline4 { pointer: *const u8, bytes: usize, characters: usize, capacity: usize }

#[inline(never)]
unsafe fn release_slowly(_reference: *mut u8) {}

fn copies() {
    println!("\ncopying a string, ns per copy");
    const N: usize = 1024;
    // Today's move: four words from one slot to another.
    let source: Vec<Inline4> = (0..N).map(|i| Inline4 { pointer: i as *const u8, bytes: i, characters: i, capacity: 0 }).collect();
    let mut destination = source.clone();
    let rounds = 20_000;
    let moved = time(|| {
        for _ in 0..rounds {
            for i in 0..N {
                destination[i] = black_box(source[i]);
            }
            black_box(&mut destination);
        }
        destination[7].bytes as u64
    }, rounds * N);
    // A share: load the reference, count it, store it; later the old holder gives its reference up.
    let mut pool = Pool::new();
    let objects: Vec<*mut u8> = (0..N).map(|_| unsafe { create(&mut pool, b"sixteen byte txt", 1).0 }).collect();
    let mut slots: Vec<*mut u8> = objects.clone();
    let shared = time(|| {
        for _ in 0..rounds {
            for i in 0..N {
                unsafe {
                    let reference = black_box(objects[i]);
                    let count = reference.sub(HEADER) as *mut u64;
                    *count = (*count).wrapping_add(ONE);
                    slots[i] = reference;
                }
            }
            black_box(&mut slots);
            for i in 0..N {
                unsafe {
                    let reference = slots[i];
                    let count = reference.sub(HEADER) as *mut u64;
                    let word = (*count).wrapping_sub(ONE);
                    *count = word;
                    if word < ONE { release_slowly(reference); }
                }
            }
        }
        slots[7] as u64
    }, rounds * N);
    // Today's clone: a new buffer and a copy of the bytes, freed when the clone is dropped.
    let text = b"sixteen byte txt";
    let cloned = time(|| {
        let mut sum = 0u64;
        for _ in 0..rounds {
            for _ in 0..N {
                unsafe {
                    let buffer = pool.allocate(black_box(text.len()));
                    std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
                    sum += *buffer as u64;
                    pool.free(buffer, text.len());
                }
            }
        }
        sum
    }, rounds * N);
    println!("move of four words (today) {:.2}   share taken and given up {:.2}   clone of a 16-byte text (today, pool model) {:.2}", moved, shared, cloned);
}

// ---------- equality ----------

fn equality() {
    println!("\n==, ns per comparison");
    let mut pool = Pool::new();
    for length in [8usize, 16, 64, 256] {
        let text: Vec<u8> = (0..length).map(|i| b'a' + (i % 26) as u8).collect();
        let a = unsafe { create(&mut pool, &text, 1).0 };
        let b = unsafe { create(&mut pool, &text, 1).0 };
        let operations = 20_000_000;
        let compare = |x: *mut u8, y: *mut u8, pointer_first: bool| -> bool {
            unsafe {
                if pointer_first && x == y { return true; }
                let n = *(x as *const u32);
                if n != *(y as *const u32) { return false; }
                std::slice::from_raw_parts(x.add(FIELDS), n as usize) == std::slice::from_raw_parts(y.add(FIELDS), n as usize)
            }
        };
        let same = time(|| { let mut s = 0u64; for _ in 0..operations { s += compare(black_box(a), black_box(a), true) as u64; } s }, operations);
        let equal = time(|| { let mut s = 0u64; for _ in 0..operations { s += compare(black_box(a), black_box(b), true) as u64; } s }, operations);
        let bytes_only = time(|| { let mut s = 0u64; for _ in 0..operations { s += compare(black_box(a), black_box(a), false) as u64; } s }, operations);
        println!("{:>4} bytes: same object {:.2}   two equal objects {:.2}   same object without the pointer test {:.2}", length, same, equal, bytes_only);
    }
}

// ---------- hash ----------

#[inline(never)]
fn kotlin_hash_ascii(bytes: &[u8]) -> i32 {
    let mut h = 0i32;
    for &b in bytes { h = h.wrapping_mul(31).wrapping_add(b as i32); }
    h
}

#[inline(never)]
fn kotlin_hash_ascii_unrolled(bytes: &[u8]) -> i32 {
    // Four bytes per step: h * 31^4 + b0 * 31^3 + b1 * 31^2 + b2 * 31 + b3.
    let mut h = 0i32;
    let mut chunks = bytes.chunks_exact(4);
    for c in &mut chunks {
        h = h.wrapping_mul(923521)
            .wrapping_add((c[0] as i32).wrapping_mul(29791))
            .wrapping_add((c[1] as i32).wrapping_mul(961))
            .wrapping_add((c[2] as i32).wrapping_mul(31))
            .wrapping_add(c[3] as i32);
    }
    for &b in chunks.remainder() { h = h.wrapping_mul(31).wrapping_add(b as i32); }
    h
}

fn hashing() {
    println!("\nKotlin's hashCode of ASCII text, ns per call (simple loop / four bytes per step)");
    for length in [8usize, 16, 32, 64, 256] {
        let text: Vec<u8> = (0..length).map(|i| b'a' + (i % 26) as u8).collect();
        assert_eq!(kotlin_hash_ascii(&text), kotlin_hash_ascii_unrolled(&text));
        let operations = 10_000_000;
        let simple = time(|| { let mut s = 0u64; for _ in 0..operations { s = s.wrapping_add(kotlin_hash_ascii(black_box(&text)) as u64); } s }, operations);
        let unrolled = time(|| { let mut s = 0u64; for _ in 0..operations { s = s.wrapping_add(kotlin_hash_ascii_unrolled(black_box(&text)) as u64); } s }, operations);
        println!("{:>4} bytes: {:.2}  {:.2}", length, simple, unrolled);
    }
}

// ---------- small strings in the word ----------
//
// An inline string: bit 0 and bit 1 set (a wide immediate), its length in bits 4 to 7, and up to
// seven bytes of ASCII text in the seven high bytes.

#[inline(always)]
fn digits(value: u32, out: &mut [u8; 10]) -> usize {
    let mut v = value;
    let mut start = 10;
    loop {
        start -= 1;
        out[start] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 { break; }
    }
    start
}

#[inline(always)]
unsafe fn object_of_int(pool: &mut Pool, value: u32) -> u64 {
    let mut buffer = [0u8; 10];
    let start = digits(value, &mut buffer);
    let length = 10 - start;
    let block = pool.allocate(HEADER + FIELDS + length);
    *(block as *mut u64) = ONE;
    *(block.add(8) as *mut u64) = 0xDE5C;
    let reference = block.add(HEADER);
    *(reference as *mut u32) = length as u32;
    *(reference.add(4) as *mut u32) = length as u32;
    std::ptr::copy_nonoverlapping(buffer.as_ptr().add(start), reference.add(FIELDS), length);
    reference as u64
}

#[inline(always)]
unsafe fn inline_or_object_of_int(pool: &mut Pool, value: u32) -> u64 {
    let mut buffer = [0u8; 10];
    let start = digits(value, &mut buffer);
    let length = 10 - start;
    if length <= 7 {
        let mut word = 3u64 | ((length as u64) << 4);
        for i in 0..length { word |= (buffer[start + i] as u64) << (8 * (i + 1)); }
        return word;
    }
    object_of_int(pool, value)
}

#[inline(always)]
unsafe fn length_of_object(word: u64) -> u32 { *(word as *const u32).add(1) }

#[inline(always)]
unsafe fn length_of_either(word: u64) -> u32 {
    if word & 1 != 0 { ((word >> 4) & 15) as u32 } else { *(word as *const u32).add(1) }
}

fn small_strings() {
    println!("\nshort strings: the text of an Int below 10,000 made, its length read, then dropped; ns per string");
    let mut pool = Pool::new();
    let operations = 20_000_000usize;
    let object = time(|| {
        let mut sum = 0u64;
        let mut seed = 5u64;
        for _ in 0..operations {
            unsafe {
                let word = object_of_int(&mut pool, (lcg(&mut seed) % 10_000) as u32);
                sum += length_of_object(black_box(word)) as u64;
                let count = (word as *mut u8).sub(HEADER) as *mut u64;
                let left = (*count).wrapping_sub(ONE);
                *count = left;
                if left < ONE { pool.free((word as *mut u8).sub(HEADER), HEADER + FIELDS + *(word as *const u32) as usize); }
            }
        }
        sum
    }, operations);
    let inline = time(|| {
        let mut sum = 0u64;
        let mut seed = 5u64;
        for _ in 0..operations {
            unsafe {
                let word = inline_or_object_of_int(&mut pool, (lcg(&mut seed) % 10_000) as u32);
                sum += length_of_either(black_box(word)) as u64;
                if word & 1 == 0 {
                    let count = (word as *mut u8).sub(HEADER) as *mut u64;
                    let left = (*count).wrapping_sub(ONE);
                    *count = left;
                    if left < ONE { pool.free((word as *mut u8).sub(HEADER), HEADER + FIELDS + *(word as *const u32) as usize); }
                }
            }
        }
        sum
    }, operations);
    let baseline = time(|| {
        let mut sum = 0u64;
        let mut seed = 5u64;
        for _ in 0..operations {
            let mut buffer = [0u8; 10];
            sum += digits((lcg(&mut seed) % 10_000) as u32, black_box(&mut buffer)) as u64;
        }
        sum
    }, operations);
    println!("as an object {:.2}   inline in the word {:.2}   (the digits alone {:.2})", object, inline, baseline);

    // What every other string pays for the inline form: a test before each length read and each
    // count update. A mix of long strings only (the common case), in an array walked in order.
    const N: usize = 1024;
    let objects: Vec<u64> = (0..N).map(|_| unsafe { create(&mut pool, b"a string of thirty-two bytes....", 1).0 as u64 }).collect();
    let rounds = 20_000;
    let plain = time(|| {
        let mut sum = 0u64;
        for _ in 0..rounds {
            for i in 0..N {
                unsafe {
                    let word = black_box(objects[i]);
                    sum += length_of_object(word) as u64;
                    let count = (word as *mut u8).sub(HEADER) as *mut u64;
                    *count = (*count).wrapping_add(ONE);
                    *count = black_box(*count).wrapping_sub(ONE);
                }
            }
        }
        sum
    }, rounds * N);
    let tested = time(|| {
        let mut sum = 0u64;
        for _ in 0..rounds {
            for i in 0..N {
                unsafe {
                    let word = black_box(objects[i]);
                    sum += length_of_either(word) as u64;
                    if word & 1 == 0 {
                        let count = (word as *mut u8).sub(HEADER) as *mut u64;
                        *count = (*count).wrapping_add(ONE);
                    }
                    if black_box(word) & 1 == 0 {
                        let count = (word as *mut u8).sub(HEADER) as *mut u64;
                        *count = black_box(*count).wrapping_sub(ONE);
                    }
                }
            }
        }
        sum
    }, rounds * N);
    println!("a long string's length read and a count pair: always an object {:.2}   with the inline test {:.2}", plain, tested);
}

fn main() {
    creation();
    copies();
    equality();
    hashing();
    small_strings();
}
