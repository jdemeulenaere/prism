// A scratch model of method dispatch for the `interfaces-and-inheritance` proposal.
// Objects have the 16-byte header of `prism-object` (count word, descriptor), descriptors are
// 120 bytes with the method-table word at offset 56, and every call loads its code from a
// function-table slot, as generated code does today. Built with `rustc -O`, no vectorizer.
#![allow(clippy::missing_safety_doc)]
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

type Method = extern "C" fn(*mut u8, u64) -> u64;

macro_rules! method {
    ($name:ident, $k:expr) => {
        #[inline(never)]
        extern "C" fn $name(this: *mut u8, x: u64) -> u64 {
            unsafe { (*(this as *const u64)).wrapping_add(x).wrapping_add($k) }
        }
    };
}
method!(m0, 1);
method!(m1, 2);
method!(m2, 3);
method!(m3, 4);

const SLOT_COUNT: usize = 64;
#[allow(clippy::declare_interior_mutable_const)]
const UNSET: AtomicUsize = AtomicUsize::new(0);
static SLOTS: [AtomicUsize; SLOT_COUNT] = [UNSET; SLOT_COUNT];
// An inline cache of one call site: the descriptor last seen and the table found for it.
static CACHE: [AtomicUsize; 2] = [UNSET; 2];
// The cell a unit would load a registry id from.
static ID_CELL: AtomicUsize = AtomicUsize::new(0);
static MISSES: AtomicUsize = AtomicUsize::new(0);

// Word offsets in a tables record (the record `methods` points at, and the tail copy).
const W_LINEAR_LEN: usize = 1;
const W_MASK: usize = 2; // the mask of the hashed directory
const W_SHIFTED: usize = 3; // shift in bits 0..6, mask from bit 8
const W_DEPTH: usize = 4;
const W_DISPLAY: usize = 5; // 8 entries
const W_DENSE: usize = 13; // base in the low half, length in the high half
const W_DENSE_TABLE: usize = 14;
const W_VTABLE: usize = 16; // 8 slot addresses (positive offsets, both layouts)
const W_VCODE: usize = 24; // 8 code addresses: the table without slots
const W_HASHED: usize = 32; // 16 entries of (id, table)
const W_LINEAR: usize = 64; // 16 entries of (id, table)
const TABLE_WORDS: usize = 96;
const DESCRIPTOR_WORDS: usize = 15; // 120 bytes
const METHODS_WORD: usize = 7; // offset 56
const FLAGS_BYTE: usize = 12;
const CLASS_FLAG: u32 = 1 << 3;

const TARGET: u64 = 0x9E37_79B9_7F4A_7C10; // the interface called; its low bits pick entry 0
const ABSENT: u64 = 0x1234_5678_9ABC_DEF7; // an interface no class implements
const TARGET_DENSE: u64 = 37;
const CLASS_ID: u64 = 0xC1A5_5000_0000_0000;

fn leak(words: Vec<u64>) -> *mut u64 {
    Box::leak(words.into_boxed_slice()).as_mut_ptr()
}

struct Class {
    descriptor: *mut u64,
}

// A class `k` at depth `depth` implementing `interfaces` interfaces, the target at `position`
// of the searched directory.
unsafe fn class(k: usize, depth: usize, interfaces: usize, position: usize) -> Class {
    let itable = leak(vec![0u64; 8]);
    for j in 0..8 {
        *itable.add(j) = &SLOTS[8 + k * 8 + j] as *const AtomicUsize as u64;
    }
    let mut t = vec![0u64; TABLE_WORDS];
    t[W_LINEAR_LEN] = interfaces as u64;
    t[W_MASK] = 15;
    t[W_SHIFTED] = 15 << 8; // shift 0
    t[W_DEPTH] = depth as u64;
    for d in 0..=depth.min(7) {
        t[W_DISPLAY + d] = CLASS_ID + d as u64;
    }
    t[W_DENSE] = 30 | (16 << 32);
    let dense = leak(vec![0u64; 16]);
    *dense.add((TARGET_DENSE - 30) as usize) = itable as u64;
    t[W_DENSE_TABLE] = dense as u64;
    for i in 0..8 {
        t[W_VTABLE + i] = &SLOTS[8 + k * 8 + i] as *const AtomicUsize as u64;
        t[W_VCODE + i] = SLOTS[8 + k * 8 + i].load(Relaxed) as u64;
    }
    // The hashed directory: the target and other interfaces, each at the entry its low bits
    // name (the ids are chosen without collisions, as the compiler would choose the size).
    let slot = (TARGET & 15) as usize;
    t[W_HASHED + 2 * slot] = TARGET;
    t[W_HASHED + 2 * slot + 1] = itable as u64;
    for i in 1..interfaces {
        let id = TARGET.wrapping_add(i as u64);
        t[W_HASHED + 2 * (id & 15) as usize] = id;
        t[W_HASHED + 2 * (id & 15) as usize + 1] = itable as u64;
    }
    // The searched directory: the target at `position`.
    let mut other = 0u64;
    for i in 0..interfaces {
        let id = if i == position {
            TARGET
        } else {
            other += 1;
            TARGET.wrapping_add(other)
        };
        t[W_LINEAR + 2 * i] = id;
        t[W_LINEAR + 2 * i + 1] = itable as u64;
    }
    let tables = leak(t.clone());
    let mut d = vec![0u64; DESCRIPTOR_WORDS + TABLE_WORDS];
    d[1] = (CLASS_FLAG as u64) << 32 | 8;
    d[METHODS_WORD] = tables as u64;
    d[DESCRIPTOR_WORDS..].copy_from_slice(&t);
    Class { descriptor: leak(d) }
}

unsafe fn object(class: &Class, field: u64) -> *mut u8 {
    let words = leak(vec![1 << 16, class.descriptor as u64, field, 0]);
    words.add(2) as *mut u8
}

#[inline(always)]
unsafe fn descriptor(object: *mut u8) -> *const u64 {
    *(object.sub(8) as *const *const u64)
}
#[inline(always)]
unsafe fn tables(descriptor: *const u64) -> *const u64 {
    *descriptor.add(METHODS_WORD) as *const u64
}
#[inline(always)]
unsafe fn tail(descriptor: *const u64) -> *const u64 {
    descriptor.add(DESCRIPTOR_WORDS)
}
#[inline(always)]
unsafe fn call_slot(slot: *const AtomicUsize, object: *mut u8, x: u64) -> u64 {
    let code = (*slot).load(Relaxed);
    let f: Method = std::mem::transmute(code);
    f(object, x)
}
#[cold]
#[inline(never)]
fn miss() -> ! {
    MISSES.fetch_add(1, Relaxed);
    std::process::abort()
}

macro_rules! bench {
    ($name:ident, |$object:ident, $x:ident| $body:expr) => {
        #[inline(never)]
        unsafe fn $name(objects: &[*mut u8], passes: usize) -> u64 {
            let mut sum = 0u64;
            for pass in 0..passes {
                let $x = pass as u64;
                for &$object in objects {
                    sum = sum.wrapping_add($body);
                }
            }
            sum
        }
    };
}

// A call of a final member: the slot is a constant of the code, as today.
bench!(direct, |o, x| call_slot(&SLOTS[9], o, x));
// A virtual call, the table after the descriptor: object, descriptor, slot, code.
bench!(virtual_tail, |o, x| {
    let t = tail(descriptor(o));
    call_slot(*t.add(W_VTABLE + 1) as *const AtomicUsize, o, x)
});
// A virtual call, the table behind the descriptor's method-table word: one more load.
bench!(virtual_methods, |o, x| {
    let t = tables(descriptor(o));
    call_slot(*t.add(W_VTABLE + 1) as *const AtomicUsize, o, x)
});
// A virtual call through a table of code addresses (no slot): what patched tables would cost.
bench!(virtual_code, |o, x| {
    let t = tail(descriptor(o));
    let f: Method = std::mem::transmute(*t.add(W_VCODE + 1));
    f(o, x)
});

#[inline(always)]
unsafe fn find_linear(t: *const u64, id: u64) -> *const u64 {
    let len = *t.add(W_LINEAR_LEN) as usize;
    let mut i = 0;
    while i < len {
        if *t.add(W_LINEAR + 2 * i) == id {
            return *t.add(W_LINEAR + 2 * i + 1) as *const u64;
        }
        i += 1;
    }
    miss()
}
#[inline(always)]
unsafe fn find_hashed(t: *const u64, id: u64) -> *const u64 {
    let index = (id & *t.add(W_MASK)) as usize;
    if *t.add(W_HASHED + 2 * index) == id {
        *t.add(W_HASHED + 2 * index + 1) as *const u64
    } else {
        miss()
    }
}
#[inline(always)]
unsafe fn find_shifted(t: *const u64, id: u64) -> *const u64 {
    let word = *t.add(W_SHIFTED);
    let index = ((id >> (word & 63)) & (word >> 8)) as usize;
    if *t.add(W_HASHED + 2 * index) == id {
        *t.add(W_HASHED + 2 * index + 1) as *const u64
    } else {
        miss()
    }
}
#[inline(always)]
unsafe fn find_dense(t: *const u64) -> *const u64 {
    let id = ID_CELL.load(Relaxed) as u64;
    let range = *t.add(W_DENSE);
    let index = id.wrapping_sub(range & 0xFFFF_FFFF);
    if index >= range >> 32 {
        return miss();
    }
    let table = *(*t.add(W_DENSE_TABLE) as *const u64).add(index as usize) as *const u64;
    if table.is_null() {
        miss()
    } else {
        table
    }
}
#[inline(always)]
unsafe fn interface_call(table: *const u64, o: *mut u8, x: u64) -> u64 {
    call_slot(*table.add(1) as *const AtomicUsize, o, x)
}

// Interface calls. Each finds the interface's table in the receiver's class, then calls the
// member's slot. `_tail` variants read the directory after the descriptor, the others behind
// the method-table word.
bench!(interface_linear, |o, x| interface_call(find_linear(tables(descriptor(o)), TARGET), o, x));
bench!(interface_linear_tail, |o, x| interface_call(find_linear(tail(descriptor(o)), TARGET), o, x));
bench!(interface_hashed, |o, x| interface_call(find_hashed(tables(descriptor(o)), TARGET), o, x));
bench!(interface_hashed_tail, |o, x| interface_call(find_hashed(tail(descriptor(o)), TARGET), o, x));
bench!(interface_shifted, |o, x| interface_call(find_shifted(tables(descriptor(o)), TARGET), o, x));
bench!(interface_shifted_tail, |o, x| interface_call(find_shifted(tail(descriptor(o)), TARGET), o, x));
bench!(interface_dense, |o, x| interface_call(find_dense(tables(descriptor(o))), o, x));
// The hashed lookup after the test for an immediate that a word receiver needs.
bench!(interface_hashed_word, |o, x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        miss()
    } else {
        interface_call(find_hashed(tables(descriptor(o)), TARGET), o, x)
    }
});
bench!(interface_shifted_word, |o, x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        miss()
    } else {
        interface_call(find_shifted(tables(descriptor(o)), TARGET), o, x)
    }
});
// An inline cache in front of the search: the site remembers one class.
bench!(interface_cached, |o, x| {
    let d = descriptor(o);
    let table = if CACHE[0].load(Relaxed) == d as usize {
        CACHE[1].load(Relaxed) as *const u64
    } else {
        let found = find_linear(tables(d), TARGET);
        CACHE[0].store(d as usize, Relaxed);
        CACHE[1].store(found as usize, Relaxed);
        found
    };
    interface_call(table, o, x)
});

// Subtype tests. Each gives 1 or 0.
static OWN_DESCRIPTOR: AtomicUsize = AtomicUsize::new(0);
// Today's test for a class: the descriptor is the unit's own.
bench!(is_exact, |o, _x| (descriptor(o) as usize == OWN_DESCRIPTOR.load(Relaxed)) as u64);
// Cohen's display on a receiver known to be an object of a class: two loads.
bench!(is_display_tail, |o, _x| (*tail(descriptor(o)).add(W_DISPLAY + 2) == CLASS_ID + 2) as u64);
bench!(is_display_methods, |o, _x| (*tables(descriptor(o)).add(W_DISPLAY + 2) == CLASS_ID + 2) as u64);
// The same on a word: null and immediates first, then the class flag or the table word.
bench!(is_display_word_tail, |o, _x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        0
    } else {
        let d = descriptor(o);
        let flags = *(d as *const u8).add(FLAGS_BYTE) as u32;
        (flags & CLASS_FLAG != 0 && *tail(d).add(W_DISPLAY + 2) == CLASS_ID + 2) as u64
    }
});
bench!(is_display_word_methods, |o, _x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        0
    } else {
        let t = tables(descriptor(o));
        (!t.is_null() && *t.add(W_DISPLAY + 2) == CLASS_ID + 2) as u64
    }
});
#[inline(always)]
unsafe fn has_hashed(t: *const u64, id: u64) -> u64 {
    let index = (id & *t.add(W_MASK)) as usize;
    (*t.add(W_HASHED + 2 * index) == id) as u64
}
#[inline(always)]
unsafe fn has_shifted(t: *const u64, id: u64) -> u64 {
    let word = *t.add(W_SHIFTED);
    let index = ((id >> (word & 63)) & (word >> 8)) as usize;
    (*t.add(W_HASHED + 2 * index) == id) as u64
}
#[inline(always)]
unsafe fn has_linear(t: *const u64, id: u64) -> u64 {
    let len = *t.add(W_LINEAR_LEN) as usize;
    let mut i = 0;
    while i < len {
        if *t.add(W_LINEAR + 2 * i) == id {
            return 1;
        }
        i += 1;
    }
    0
}
macro_rules! interface_test {
    ($name:ident, $has:ident, $id:expr) => {
        bench!($name, |o, _x| {
            let word = o as u64;
            if word & 1 != 0 || word == 0 {
                0
            } else {
                let t = tables(descriptor(o));
                if t.is_null() { 0 } else { $has(t, $id) }
            }
        });
    };
}
interface_test!(is_interface_hashed, has_hashed, TARGET);
interface_test!(is_interface_hashed_miss, has_hashed, ABSENT);
interface_test!(is_interface_shifted, has_shifted, TARGET);
interface_test!(is_interface_shifted_miss, has_shifted, ABSENT);
interface_test!(is_interface_linear, has_linear, TARGET);
interface_test!(is_interface_linear_miss, has_linear, ABSENT);


// ---- The layout the design chooses: everything at fixed offsets around the descriptor.
//   D - 16 * (j + 1)   directory entry j: (interface id, table address)
//   D .. D + 120       the descriptor; its method-table word (offset 56) is the directory
//                      word: 0 without tables, else bit 7, the shift in bits 0 to 5 and the
//                      mask from bit 8
//   D + 120            depth, table length
//   D + 128 .. D + 192 display: the ids of the class's ancestors and, at [depth], its own
//   D + 192 ..         the class's table: slot addresses
const C_DISPLAY: usize = 16;
const C_TABLE: usize = 24;
const CHOSEN_SHIFT: u64 = 20;

unsafe fn chosen_class(k: usize, depth: usize, interfaces: usize) -> Class {
    let itable = leak(vec![0u64; 8]);
    for j in 0..8 {
        *itable.add(j) = &SLOTS[8 + k * 8 + j] as *const AtomicUsize as u64;
    }
    let capacity = 16usize;
    let mut words = vec![0u64; 2 * capacity + C_TABLE + 8];
    let d = 2 * capacity;
    words[d + 1] = (CLASS_FLAG as u64) << 32 | 8;
    words[d + METHODS_WORD] = 0x80 | CHOSEN_SHIFT | ((capacity as u64 - 1) << 8);
    words[d + 15] = depth as u64 | 8 << 32;
    for level in 0..=depth.min(7) {
        words[d + C_DISPLAY + level] = CLASS_ID + level as u64;
    }
    for i in 0..8 {
        words[d + C_TABLE + i] = &SLOTS[8 + k * 8 + i] as *const AtomicUsize as u64;
    }
    for i in 0..interfaces {
        let id = TARGET.wrapping_add((i as u64) << CHOSEN_SHIFT);
        let entry = ((id >> CHOSEN_SHIFT) & (capacity as u64 - 1)) as usize;
        words[d - 2 * (entry + 1)] = id;
        words[d - 2 * (entry + 1) + 1] = itable as u64;
    }
    Class { descriptor: leak(words).add(d) }
}

#[inline(always)]
unsafe fn chosen_find(d: *const u64, id: u64) -> *const u64 {
    let word = *d.add(METHODS_WORD);
    if word == 0 {
        miss()
    }
    let index = ((id >> (word & 63)) & (word >> 8)) as usize;
    let entry = d.sub(2 * (index + 1));
    if *entry != id {
        miss()
    }
    *entry.add(1) as *const u64
}
// A virtual call: object, descriptor, slot, code.
bench!(chosen_virtual, |o, x| call_slot(*descriptor(o).add(C_TABLE + 1) as *const AtomicUsize, o, x));
// An interface call on a word: the immediate test, the directory word, the probe.
bench!(chosen_interface, |o, x| {
    if o as u64 & 1 != 0 {
        miss()
    }
    interface_call(chosen_find(descriptor(o), TARGET), o, x)
});
// An interface call on a receiver known to be an object with tables (no test but the id's).
bench!(chosen_interface_unchecked, |o, x| {
    let d = descriptor(o);
    let word = *d.add(METHODS_WORD);
    let index = ((TARGET >> (word & 63)) & (word >> 8)) as usize;
    let entry = d.sub(2 * (index + 1));
    if *entry != TARGET {
        miss()
    }
    interface_call(*entry.add(1) as *const u64, o, x)
});
// `is` of a class on a value of class type: two loads and a comparison.
bench!(chosen_is_class, |o, _x| (*descriptor(o).add(C_DISPLAY + 2) == CLASS_ID + 2) as u64);
// `is` of a class on a word: null, an immediate, the directory word, then the display.
bench!(chosen_is_class_word, |o, _x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        0
    } else {
        let d = descriptor(o);
        (*d.add(METHODS_WORD) != 0 && *d.add(C_DISPLAY + 2) == CLASS_ID + 2) as u64
    }
});
macro_rules! chosen_interface_test {
    ($name:ident, $id:expr) => {
        bench!($name, |o, _x| {
            let word = o as u64;
            if word & 1 != 0 || word == 0 {
                0
            } else {
                let d = descriptor(o);
                let word = *d.add(METHODS_WORD);
                if word == 0 {
                    0
                } else {
                    let index = (($id >> (word & 63)) & (word >> 8)) as usize;
                    (*d.sub(2 * (index + 1)) == $id) as u64
                }
            }
        });
    };
}
chosen_interface_test!(chosen_is_interface, TARGET);
chosen_interface_test!(chosen_is_interface_miss, ABSENT);
// `as` of a class on a word, then a read of the object: the test with a cold failure.
bench!(chosen_as_class_word, |o, _x| {
    let word = o as u64;
    if word & 1 != 0 || word == 0 {
        miss()
    }
    let d = descriptor(o);
    if *d.add(METHODS_WORD) == 0 || *d.add(C_DISPLAY + 2) != CLASS_ID + 2 {
        miss()
    }
    *(o as *const u64)
});
// `as` of a subclass on a value of class type, then the read.
bench!(chosen_as_class, |o, _x| {
    if *descriptor(o).add(C_DISPLAY + 2) != CLASS_ID + 2 {
        miss()
    }
    *(o as *const u64)
});
// The read alone, for the cast's baseline.
bench!(read_field, |o, _x| *(o as *const u64));

type Bench = unsafe fn(&[*mut u8], usize) -> u64;

extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32;
}

struct Row {
    group: &'static str,
    name: String,
    bench: Bench,
    objects: usize,
    passes: usize,
    best: f64,
}

fn main() {
    // The user-interactive class keeps the thread on performance cores (D-014).
    unsafe { pthread_set_qos_class_self_np(0x21, 0) };
    let methods: [Method; 4] = [m0, m1, m2, m3];
    for k in 0..4 {
        for j in 0..8 {
            SLOTS[8 + k * 8 + j].store(black_box(methods[k]) as usize, Relaxed);
        }
    }
    ID_CELL.store(black_box(TARGET_DENSE as usize), Relaxed);
    let passes: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(100_000);
    let rounds: usize = std::env::args().nth(2).and_then(|a| a.parse().ok()).unwrap_or(15);
    let count = 1024;
    let mut sets: Vec<Vec<*mut u8>> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    unsafe {
        // (interfaces, position of the target in the searched directory)
        let shapes: [(usize, usize); 5] = [(1, 0), (4, 0), (4, 3), (8, 3), (8, 7)];
        for (interfaces, position) in shapes {
            let c = class(1, 2, interfaces, position);
            if (interfaces, position) == (1, 0) {
                OWN_DESCRIPTOR.store(c.descriptor as usize, Relaxed);
            }
            sets.push((0..count).map(|i| object(&c, i as u64)).collect());
        }
        // Four classes in a random order over 65,536 objects: megamorphic and unpredictable.
        let classes: Vec<Class> = (0..4).map(|k| class(k, 2, 4, k)).collect();
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        sets.push(
            (0..65_536)
                .map(|i| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    object(&classes[(state >> 33) as usize % 4], i as u64)
                })
                .collect(),
        );
        // The same four classes in runs of 256: megamorphic but predictable.
        sets.push((0..count).map(|i| object(&classes[i / 256], i as u64)).collect());
        // One class over 65,536 objects: the baseline of the random set's memory traffic.
        sets.push((0..65_536).map(|i| object(&classes[1], i as u64)).collect());
    }
    unsafe {
        // The chosen layout: one class with one interface, one with seven, four at random.
        let one = chosen_class(1, 2, 1);
        sets.push((0..count).map(|i| object(&one, i as u64)).collect());
        let seven = chosen_class(1, 2, 7);
        sets.push((0..count).map(|i| object(&seven, i as u64)).collect());
        let classes: Vec<Class> = (0..4).map(|k| chosen_class(k, 2, 4)).collect();
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        sets.push(
            (0..65_536)
                .map(|i| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    object(&classes[(state >> 33) as usize % 4], i as u64)
                })
                .collect(),
        );
    }
    const CHOSEN_ONE: usize = 8;
    const CHOSEN_SEVEN: usize = 9;
    const CHOSEN_RANDOM: usize = 10;
    const RANDOM: usize = 5;
    const RUNS: usize = 6;
    const WIDE: usize = 7;
    let mut add = |group: &'static str, name: &str, bench: Bench, objects: usize| {
        let passes = if objects == RANDOM || objects == WIDE || objects == CHOSEN_RANDOM { (passes / 256).max(1) } else { passes };
        rows.push(Row { group, name: name.to_string(), bench, objects, passes, best: f64::MAX });
    };
    let g = "calls, one receiver class";
    add(g, "direct through a slot (today)", direct, 0);
    add(g, "virtual, table after the descriptor", virtual_tail, 0);
    add(g, "virtual, table behind the methods word", virtual_methods, 0);
    add(g, "virtual, table of code addresses", virtual_code, 0);
    add(g, "interface, hashed (mask)", interface_hashed, 0);
    add(g, "interface, hashed (mask), after descriptor", interface_hashed_tail, 0);
    add(g, "interface, hashed (shift and mask)", interface_shifted, 0);
    add(g, "interface, hashed (shift), after descriptor", interface_shifted_tail, 0);
    add(g, "interface, hashed (mask), word receiver", interface_hashed_word, 0);
    add(g, "interface, hashed (shift), word receiver", interface_shifted_word, 0);
    add(g, "interface, dense index from a cell", interface_dense, 0);
    add(g, "interface, inline cache then search", interface_cached, 0);
    add(g, "interface, search: 1 interface", interface_linear, 0);
    add(g, "interface, search: 4, target first", interface_linear, 1);
    add(g, "interface, search: 4, target last", interface_linear, 2);
    add(g, "interface, search: 8, target fourth", interface_linear, 3);
    add(g, "interface, search: 8, target last", interface_linear, 4);
    add(g, "interface, search after descriptor: 1", interface_linear_tail, 0);
    add(g, "interface, search after descriptor: 8, last", interface_linear_tail, 4);
    for (g, set) in [
        ("calls, four classes at random over 65,536 objects", RANDOM),
        ("calls, four classes in runs of 256", RUNS),
        ("calls, one class over 65,536 objects", WIDE),
    ] {
        add(g, "direct through a slot (today)", direct, set);
        add(g, "virtual, table after the descriptor", virtual_tail, set);
        add(g, "virtual, table behind the methods word", virtual_methods, set);
        add(g, "interface, hashed (mask)", interface_hashed, set);
        add(g, "interface, hashed (shift and mask)", interface_shifted, set);
        add(g, "interface, search (4 interfaces)", interface_linear, set);
        add(g, "interface, dense index from a cell", interface_dense, set);
        add(g, "interface, inline cache then search", interface_cached, set);
    }
    let g = "subtype tests";
    add(g, "class, own descriptor (today)", is_exact, 0);
    add(g, "class, display after descriptor", is_display_tail, 0);
    add(g, "class, display behind methods word", is_display_methods, 0);
    add(g, "class on a word, display after descriptor", is_display_word_tail, 0);
    add(g, "class on a word, display behind methods", is_display_word_methods, 0);
    add(g, "interface, hashed (mask), hit", is_interface_hashed, 0);
    add(g, "interface, hashed (mask), miss", is_interface_hashed_miss, 0);
    add(g, "interface, hashed (shift), hit", is_interface_shifted, 0);
    add(g, "interface, hashed (shift), miss", is_interface_shifted_miss, 0);
    add(g, "interface, search of 1, hit", is_interface_linear, 0);
    add(g, "interface, search of 8, hit at last", is_interface_linear, 4);
    add(g, "interface, search of 8, miss", is_interface_linear_miss, 4);
    add(g, "class on a word, four classes at random", is_display_word_methods, RANDOM);
    add(g, "interface hashed (shift), four at random", is_interface_shifted, RANDOM);
    add(g, "interface search, four at random", is_interface_linear, RANDOM);

    let g = "the chosen layout, one receiver class";
    add(g, "direct through a slot (today)", direct, CHOSEN_ONE);
    add(g, "virtual call", chosen_virtual, CHOSEN_ONE);
    add(g, "interface call, class of 1 interface", chosen_interface, CHOSEN_ONE);
    add(g, "interface call without the word's tests", chosen_interface_unchecked, CHOSEN_ONE);
    add(g, "interface call, class of 7 interfaces", chosen_interface, CHOSEN_SEVEN);
    let g = "the chosen layout, four classes at random over 65,536 objects";
    add(g, "direct through a slot (today)", direct, CHOSEN_RANDOM);
    add(g, "virtual call", chosen_virtual, CHOSEN_RANDOM);
    add(g, "interface call", chosen_interface, CHOSEN_RANDOM);
    let g = "the chosen layout, tests";
    add(g, "read of a field (baseline of the cast)", read_field, CHOSEN_ONE);
    add(g, "is class, on a value of class type", chosen_is_class, CHOSEN_ONE);
    add(g, "is class, on a word", chosen_is_class_word, CHOSEN_ONE);
    add(g, "as class on a word, then the read", chosen_as_class_word, CHOSEN_ONE);
    add(g, "as class on a class value, then the read", chosen_as_class, CHOSEN_ONE);
    add(g, "is interface, hit", chosen_is_interface, CHOSEN_ONE);
    add(g, "is interface, miss", chosen_is_interface_miss, CHOSEN_ONE);
    add(g, "is interface, class of 7 interfaces, hit", chosen_is_interface, CHOSEN_SEVEN);
    add(g, "is class on a word, four classes at random", chosen_is_class_word, CHOSEN_RANDOM);
    add(g, "is interface, four classes at random", chosen_is_interface, CHOSEN_RANDOM);

    for _ in 0..rounds {
        for row in rows.iter_mut() {
            let objects = &sets[row.objects];
            let start = Instant::now();
            let sum = unsafe { (row.bench)(black_box(objects), black_box(row.passes)) };
            let elapsed = start.elapsed().as_secs_f64();
            black_box(sum);
            row.best = row.best.min(elapsed * 1e9 / (objects.len() * row.passes) as f64);
        }
    }
    let mut group = "";
    let mut base = 0.0;
    for row in &rows {
        if row.group != group {
            group = row.group;
            base = row.best;
            println!("{} (ns each, best of {} interleaved rounds; and over the first row):", group, rounds);
        }
        println!("  {:<46} {:>6.3}  {:+.3}", row.name, row.best, row.best - base);
    }
    println!("misses counted: {}", MISSES.load(Relaxed));
}
