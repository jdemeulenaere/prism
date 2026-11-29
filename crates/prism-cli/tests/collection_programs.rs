//! The differential generator of `kotlin-collections` (D21, tasks 7.1 and 7.2): random programs
//! exercising Kotlin's collection interfaces, classes, constructors, views, loops, operators,
//! equality/hash/text, string splitting, and D10 errors.
//!
//! Each generated program is valid in both Prism and Kotlin 2.1.10 (the Prism source carries
//! `/prism/...` imports and `WrapList` implementing `List<E>`; the Kotlin rendering under
//! `PRISM_COLLECTIONS_KOTLIN=<dir>` drops those imports, wraps the seed in `package seed<s>`, and
//! delegates `WrapList` with `by inner`).
//!
//! Within `cargo test`, every seed runs under `prism run --check-allocations` in both the default
//! counting mode and `PRISM_COUNTS=naive`: both must agree on exit status, stdout, and stderr,
//! report zero leaks or invalid frees, and agree between `ArrayList` fast paths and `WrapList`
//! interface dispatch. Raising seeds (`seed % 5 == 0`) must exit 101 with the expected Kotlin
//! exception kind and zero leaks.
//!
//! Controls:
//! - Fixed seeds run in `cargo test` (`PRISM_FUZZ_PROGRAMS`, default 40).
//! - `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n` seconds from `PRISM_FUZZ_SEED` (default:
//!   current Unix seconds); run with `--ignored --nocapture` via `fuzz_collection_programs` or
//!   directly on `collection_programs_match_reference`.
//! - `PRISM_COLLECTIONS_KOTLIN=<dir>` writes `prism/seed_<s>.prism`, `kotlin/Seed<s>.kt`, and
//!   `meta/seed_<s>.txt` for `PRISM_FUZZ_PROGRAMS` seeds (default 2,000 when set) for offline
//!   verification against Kotlin 2.1.10.
//! - `PRISM_FUZZ_ONE_COLLECTION=<seed>` prints and checks a single seed.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Deterministic xorshift64 RNG so every failure reproduces from its seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut rng = Rng(state);
        rng.next();
        rng.next();
        rng
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        &slice[self.below(slice.len())]
    }
}

const PRISM_IMPORTS: &str = "\
import /prism/collections/all
import /prism/collections/any
import /prism/collections/array_list
import /prism/collections/associate
import /prism/collections/chunked
import /prism/collections/count
import /prism/collections/distinct
import /prism/collections/element_at
import /prism/collections/filter
import /prism/collections/find
import /prism/collections/first
import /prism/collections/flat_map
import /prism/collections/fold
import /prism/collections/for_each
import /prism/collections/get_or_put
import /prism/collections/group_by
import /prism/collections/hash_map
import /prism/collections/hash_set
import /prism/collections/index_of_first
import /prism/collections/join_to_string
import /prism/collections/last
import /prism/collections/linked_hash_map
import /prism/collections/list_of
import /prism/collections/map
import /prism/collections/map_of
import /prism/collections/map_values
import /prism/collections/min_max
import /prism/collections/mutable_list_of
import /prism/collections/none
import /prism/collections/plus
import /prism/collections/reduce
import /prism/collections/remove_all
import /prism/collections/reverse
import /prism/collections/reversed
import /prism/collections/set_of
import /prism/collections/single
import /prism/collections/sort_in_place
import /prism/collections/sorted
import /prism/collections/sum
import /prism/collections/sum_of
import /prism/collections/take
import /prism/collections/to_list
import /prism/collections/to_map
import /prism/collections/with_index
import /prism/collections/zip
import /prism/core
import /prism/core/comparable
import /prism/core/comparator
import /prism/core/pair
import /prism/text/lines
import /prism/text/split
import /prism/text/to_list
";

const SHARED_DECLS: &str = "\
data class Item(val id: Int, val tag: String) : Comparable<Item> {
    override fun compareTo(other: Item): Int =
        if (id < other.id) -1 else if (id > other.id) 1 else tag.compareTo(other.tag)
}

class BucketKey(val id: Int, val bucket: Int) {
    override fun equals(other: Any?): Boolean = other is BucketKey && other.id == id
    override fun hashCode(): Int = bucket
    override fun toString(): String = \"K($id#$bucket)\"
}

class ExtremeComp(val v: Int) : Comparable<ExtremeComp> {
    override fun compareTo(other: ExtremeComp): Int =
        if (v < other.v) (-2147483647 - 1) else if (v > other.v) 2147483647 else 0
    override fun equals(other: Any?): Boolean = other is ExtremeComp && other.v == v
    override fun hashCode(): Int = v
    override fun toString(): String = \"E($v)\"
}

class RevIntComparator : Comparator<Int> {
    override fun compare(a: Int, b: Int): Int =
        if (a > b) -1 else if (a < b) 1 else 0
}

class ItemTagComparator : Comparator<Item> {
    override fun compare(a: Item, b: Item): Int {
        val c = a.tag.compareTo(b.tag)
        return if (c != 0) c else if (a.id < b.id) -1 else if (a.id > b.id) 1 else 0
    }
}

fun sumViaList(xs: List<Int>): Int {
    var total = 0
    for (x in xs) total += x
    return total
}

fun sumViaCollection(xs: Collection<Int>): Int {
    var total = 0
    for (x in xs) total += x
    return total
}

fun sumViaIterable(xs: Iterable<Int>): Int {
    var total = 0
    for (x in xs) total += x
    return total
}

fun indexSumViaList(xs: List<Int>): Int {
    var total = 0
    for (i in xs.indices) total += xs[i]
    return total
}
";

const PRISM_WRAP_LIST: &str = "\
class WrapList<E>(private val inner: ArrayList<E>) : List<E> {
    override val size: Int get() = inner.size
    override fun isEmpty(): Boolean = inner.isEmpty()
    override fun contains(element: E): Boolean = inner.contains(element)
    override fun containsAll(elements: Collection<E>): Boolean = inner.containsAll(elements)
    override fun get(index: Int): E = inner.get(index)
    override fun indexOf(element: E): Int = inner.indexOf(element)
    override fun lastIndexOf(element: E): Int = inner.lastIndexOf(element)
    override fun iterator(): Iterator<E> = inner.iterator()
    override fun equals(other: Any?): Boolean = inner == other
    override fun hashCode(): Int = inner.hashCode()
    override fun toString(): String = inner.toString()
}
";

const KOTLIN_WRAP_LIST: &str = "\
class WrapList<E>(private val inner: ArrayList<E>) : List<E> by inner {
    override fun equals(other: Any?): Boolean = inner == other
    override fun hashCode(): Int = inner.hashCode()
    override fun toString(): String = inner.toString()
}
";

/// Whether a generated program is expected to exit 0 or raise a specific Kotlin exception kind.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Ok,
    Raise {
        kind: &'static str,
        exact_message: Option<&'static str>,
    },
}

struct GeneratedProgram {
    body: String,
    outcome: Outcome,
}

impl GeneratedProgram {
    fn prism_source(&self) -> String {
        format!(
            "{PRISM_IMPORTS}\n{SHARED_DECLS}\n{PRISM_WRAP_LIST}\nfun main() {{\n{}}}\n",
            self.body
        )
    }

    fn kotlin_source(&self, seed: u64) -> String {
        format!(
            "package seed{seed}\n\n{SHARED_DECLS}\n{KOTLIN_WRAP_LIST}\nfun main() {{\n{}}}\n",
            self.body
        )
    }

    fn meta_line(&self) -> String {
        match &self.outcome {
            Outcome::Ok => "ok\n".to_string(),
            Outcome::Raise {
                kind,
                exact_message: Some(message),
            } => format!("raise {kind} {message}\n"),
            Outcome::Raise {
                kind,
                exact_message: None,
            } => format!("raise {kind}\n"),
        }
    }
}

const INTS: &[&str] = &[
    "(-2147483647 - 1)",
    "-42",
    "-7",
    "-1",
    "0",
    "1",
    "2",
    "3",
    "5",
    "10",
    "42",
    "2147483647",
];

const SMALL_INTS: &[i32] = &[-5, -2, -1, 0, 1, 2, 3, 4, 5, 7, 10];

const LONGS: &[&str] = &[
    "(-9223372036854775807L - 1L)",
    "-5L",
    "0L",
    "1L",
    "42L",
    "1234567890123L",
];

const DOUBLES: &[&str] = &[
    "0.0",
    "-0.0",
    "(0.0 / 0.0)",
    "-3.25",
    "1.5",
    "2.5",
    "1.0E10",
];

const STRINGS: &[&str] = &[
    "\"\"",
    "\"a\"",
    "\"b\"",
    "\"A\"",
    "\"ab\"",
    "\"héllo\"",
    "\"αβ\"",
    "\"🚀\"",
    "\"a,b;c\"",
];

const CHARS: &[&str] = &["'a'", "'b'", "'Z'", "'0'", "'é'", "' '"];

const TAGS: &[&str] = &["\"a\"", "\"b\"", "\"c\"", "\"é\"", "\"🚀\"", "\"\""];

fn int_lit(n: i32) -> String {
    if n < 0 {
        format!("({n})")
    } else {
        n.to_string()
    }
}

fn rand_small_int_vec(rng: &mut Rng, min_len: usize, max_len: usize) -> Vec<i32> {
    let len = min_len + rng.below(max_len - min_len + 1);
    (0..len).map(|_| *rng.pick(SMALL_INTS)).collect()
}

fn join_ints(values: &[i32]) -> String {
    values
        .iter()
        .map(|&n| int_lit(n))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Module 1: `ArrayList` / `MutableList` / `List` / `WrapList` mutations, views, loops, and
/// fast-path vs slow-path equivalence.
fn emit_list_mutations_and_loops(rng: &mut Rng, out: &mut String, id: usize) {
    let initial = rand_small_int_vec(rng, 0, 6);
    let extra = rand_small_int_vec(rng, 0, 4);
    let mut sim = initial.clone();

    writeln!(
        out,
        "    val m{id} = mutableListOf<Int>({})",
        join_ints(&initial)
    )
    .unwrap();
    writeln!(
        out,
        "    val ro{id}: List<Int> = listOf<Int>({})",
        join_ints(&initial)
    )
    .unwrap();
    writeln!(
        out,
        "    val a{id} = arrayListOf<Int>({})",
        join_ints(&initial)
    )
    .unwrap();
    writeln!(
        out,
        "    println(\"m{id} eq=${{m{id} == ro{id}}} aeq=${{a{id} == m{id}}} h=${{m{id}.hashCode() == ro{id}.hashCode()}} s=${{m{id}.size}} e=${{m{id}.isEmpty()}} ne=${{m{id}.isNotEmpty()}} li=${{m{id}.lastIndex}}\")"
    )
    .unwrap();

    // Perform 4 to 7 valid randomized mutations on m{id}, tracking length in `sim`.
    let ops = 4 + rng.below(4);
    for _ in 0..ops {
        let kind = rng.below(12);
        match kind {
            0 => {
                let v = *rng.pick(SMALL_INTS);
                sim.push(v);
                writeln!(out, "    println(m{id}.add({}))", int_lit(v)).unwrap();
            }
            1 => {
                let pos = rng.below(sim.len() + 1);
                let v = *rng.pick(SMALL_INTS);
                sim.insert(pos, v);
                writeln!(out, "    m{id}.add({pos}, {})", int_lit(v)).unwrap();
            }
            2 if !sim.is_empty() => {
                let pos = rng.below(sim.len());
                let v = *rng.pick(SMALL_INTS);
                sim[pos] = v;
                writeln!(out, "    println(m{id}.set({pos}, {}))", int_lit(v)).unwrap();
            }
            3 if !sim.is_empty() => {
                let pos = rng.below(sim.len());
                let delta = 1 + rng.below(5) as i32;
                sim[pos] += delta;
                writeln!(out, "    m{id}[{pos}] += {delta}").unwrap();
            }
            4 => {
                let target = if !sim.is_empty() && rng.chance(60) {
                    sim[rng.below(sim.len())]
                } else {
                    *rng.pick(SMALL_INTS)
                };
                if let Some(p) = sim.iter().position(|&x| x == target) {
                    sim.remove(p);
                }
                writeln!(out, "    println(m{id}.remove({}))", int_lit(target)).unwrap();
            }
            5 if !sim.is_empty() => {
                let pos = rng.below(sim.len());
                sim.remove(pos);
                writeln!(out, "    println(m{id}.removeAt({pos}))").unwrap();
            }
            6 => {
                let pos = rng.below(sim.len() + 1);
                for (offset, &v) in extra.iter().enumerate() {
                    sim.insert(pos + offset, v);
                }
                writeln!(
                    out,
                    "    println(m{id}.addAll({pos}, listOf<Int>({})))",
                    join_ints(&extra)
                )
                .unwrap();
            }
            7 if sim.len() <= 8 => {
                let copy = sim.clone();
                sim.extend(copy);
                writeln!(out, "    println(m{id}.addAll(m{id}))").unwrap();
            }
            8 => {
                let threshold = *rng.pick(SMALL_INTS);
                if rng.chance(50) {
                    sim.retain(|&x| x <= threshold);
                    writeln!(
                        out,
                        "    println(m{id}.removeAll {{ it > {} }})",
                        int_lit(threshold)
                    )
                    .unwrap();
                } else {
                    sim.retain(|&x| x >= threshold);
                    writeln!(
                        out,
                        "    println(m{id}.retainAll {{ it >= {} }})",
                        int_lit(threshold)
                    )
                    .unwrap();
                }
            }
            9 => {
                sim.reverse();
                writeln!(out, "    m{id}.reverse()").unwrap();
            }
            10 if !sim.is_empty() => {
                if rng.chance(50) {
                    sim.remove(0);
                    writeln!(out, "    println(m{id}.removeFirst())").unwrap();
                } else {
                    sim.pop();
                    writeln!(out, "    println(m{id}.removeLast())").unwrap();
                }
            }
            _ => {
                let needle = *rng.pick(SMALL_INTS);
                writeln!(
                    out,
                    "    println(\"c=${{m{id}.contains({})}} io=${{m{id}.indexOf({})}} lio=${{m{id}.lastIndexOf({})}}\")",
                    int_lit(needle),
                    int_lit(needle),
                    int_lit(needle),
                )
                .unwrap();
            }
        }
    }

    // WrapList equivalence: fast-path `ArrayList` vs slow-path `WrapList` on every interface.
    writeln!(
        out,
        "    val al{id} = ArrayList<Int>(m{id})\n    \
         val wl{id}: List<Int> = WrapList(al{id})\n    \
         println(\"wrap eq1=${{wl{id} == m{id}}} eq2=${{m{id} == wl{id}}} h=${{wl{id}.hashCode() == m{id}.hashCode()}} t=${{wl{id}.toString() == m{id}.toString()}}\")\n    \
         println(\"sums=${{sumViaList(m{id})}},${{sumViaList(wl{id})}},${{sumViaCollection(m{id})}},${{sumViaCollection(wl{id})}},${{sumViaIterable(m{id})}},${{sumViaIterable(wl{id})}},${{indexSumViaList(m{id})}},${{indexSumViaList(wl{id})}}\")"
    )
    .unwrap();

    // Non-raising concurrent mutations during `for` (D10): `set`, and removing second-to-last.
    writeln!(
        out,
        "    val setLoop{id} = mutableListOf(1, 2, 3)\n    \
         for (x in setLoop{id}) setLoop{id}[0] = x\n    \
         val remPenult{id} = mutableListOf(10, 20, 30)\n    \
         var seen{id} = \"\"\n    \
         for (x in remPenult{id}) {{\n        \
         seen{id} = seen{id} + \"$x,\"\n        \
         if (x == 20) remPenult{id}.remove(20)\n    \
         }}\n    \
         println(\"setLoop=$setLoop{id} remPenult=$remPenult{id} seen=$seen{id}\")"
    )
    .unwrap();

    // Break, continue, and nested loop over the same list + emptyList equality.
    writeln!(
        out,
        "    var nested{id} = 0\n    \
         for (x in m{id}) {{\n        \
         if (x < 0) continue\n        \
         for (y in m{id}) {{\n            \
         nested{id} += x + y\n            \
         if (y == x) break\n        \
         }}\n    \
         }}\n    \
         val asAny{id}: Any = m{id}\n    \
         println(\"nested=$nested{id} list=$m{id} hash=${{m{id}.hashCode()}} emptyEq=${{emptyList<Int>() == mutableListOf<Int>()}} listEqSet=${{asAny{id} == m{id}.toSet()}}\")"
    )
    .unwrap();

    // In-place sorts on copies.
    writeln!(
        out,
        "    val s1_{id} = m{id}.toMutableList(); s1_{id}.sort()\n    \
         val s2_{id} = m{id}.toMutableList(); s2_{id}.sortDescending()\n    \
         val s3_{id} = m{id}.toMutableList(); s3_{id}.sortBy {{ it * it }}\n    \
         val s4_{id} = m{id}.toMutableList(); s4_{id}.sortByDescending {{ it * it }}\n    \
         val s5_{id} = m{id}.toMutableList(); s5_{id}.sortWith(RevIntComparator())\n    \
         println(\"sorts=$s1_{id}|$s2_{id}|$s3_{id}|$s4_{id}|$s5_{id}\")"
    )
    .unwrap();

    // RemoveAll/retainAll with collection & removeIf & clear.
    writeln!(
        out,
        "    val c{id} = m{id}.toMutableList()\n    \
         val r1_{id} = c{id}.removeAll(listOf<Int>({}))\n    \
         val r2_{id} = c{id}.retainAll(listOf<Int>({}))\n    \
         val r3_{id} = c{id}.removeIf {{ it % 2 != 0 }}\n    \
         println(\"mut=$r1_{id},$r2_{id},$r3_{id},$c{id}\")\n    \
         c{id}.clear()\n    \
         println(\"cleared=$c{id} sz=${{c{id}.size}} empty=${{c{id}.isEmpty()}}\")",
        join_ints(&extra),
        join_ints(&initial),
    )
    .unwrap();
}

/// Module 2: All collection operators on `List<Int>` and `Set<Int>`, with tracing lambdas.
fn emit_int_operators(rng: &mut Rng, out: &mut String, id: usize) {
    let vals = rand_small_int_vec(rng, 0, 7);
    let other = rand_small_int_vec(rng, 0, 5);
    let pivot = *rng.pick(SMALL_INTS);
    let count_arg = rng.below(5);
    let chunk = 1 + rng.below(3);
    let step = 1 + rng.below(3);
    let partial = if rng.chance(50) { "true" } else { "false" };
    let join_limit = if rng.chance(50) {
        -1
    } else {
        rng.below(4) as i32
    };

    writeln!(
        out,
        "    val xs{id} = listOf<Int>({})\n    \
         val ys{id} = listOf<Int>({})\n    \
         var tr{id} = \"\"",
        join_ints(&vals),
        join_ints(&other),
    )
    .unwrap();

    // Filtering, mapping, flatMap with tracing lambda to verify exact visit order.
    writeln!(
        out,
        "    val f1_{id} = xs{id}.filter {{ tr{id} = tr{id} + \"f$it;\"; it >= {} }}\n    \
         val f2_{id} = xs{id}.filterNot {{ it >= {} }}\n    \
         val f3_{id} = xs{id}.filterIndexed {{ idx, v -> (idx + v) % 2 == 0 }}\n    \
         val mp1_{id} = xs{id}.map {{ tr{id} = tr{id} + \"m$it;\"; it * 2 + 1 }}\n    \
         val mp2_{id} = xs{id}.mapIndexed {{ idx, v -> idx * 10 + v }}\n    \
         val mp3_{id} = xs{id}.mapNotNull {{ if (it >= 0) it + 1 else null }}\n    \
         val mp4_{id} = xs{id}.mapIndexedNotNull {{ idx, v -> if (idx % 2 == 0) v * 3 else null }}\n    \
         val fm_{id} = xs{id}.flatMap {{ listOf(it, it + 1) }}\n    \
         println(\"ops1=$f1_{id}|$f2_{id}|$f3_{id}|$mp1_{id}|$mp2_{id}|$mp3_{id}|$mp4_{id}|$fm_{id}|tr=$tr{id}\")",
        int_lit(pivot),
        int_lit(pivot),
    )
    .unwrap();

    // Ordering, distinct, reversed, slicing, chunked, windowed, zip, unzip, zipWithNext.
    writeln!(
        out,
        "    println(\"ord=${{xs{id}.sorted()}}|${{xs{id}.sortedDescending()}}|${{xs{id}.sortedBy {{ it * it }}}}|${{xs{id}.sortedByDescending {{ it * it }}}}|${{xs{id}.sortedWith(RevIntComparator())}}|${{xs{id}.reversed()}}|${{xs{id}.distinct()}}|${{xs{id}.distinctBy {{ it % 3 }}}}\")\n    \
         println(\"slice=${{xs{id}.take({count_arg})}}|${{xs{id}.takeWhile {{ it <= {} }}}}|${{xs{id}.takeLast({count_arg})}}|${{xs{id}.takeLastWhile {{ it >= {} }}}}|${{xs{id}.drop({count_arg})}}|${{xs{id}.dropWhile {{ it <= {} }}}}|${{xs{id}.dropLast({count_arg})}}|${{xs{id}.dropLastWhile {{ it >= {} }}}}\")\n    \
         println(\"win=${{xs{id}.chunked({chunk})}}|${{xs{id}.chunked({chunk}) {{ it.sum() }}}}|${{xs{id}.windowed({chunk}, {step}, {partial})}}|${{xs{id}.windowed({chunk}, {step}, {partial}) {{ it.size }}}}\")\n    \
         val zipped{id} = xs{id}.zip(ys{id})\n    \
         println(\"zip=$zipped{id}|${{zipped{id}.unzip()}}|${{xs{id}.zip(ys{id}) {{ a, b -> a - b }}}}|${{xs{id}.zipWithNext()}}|${{xs{id}.zipWithNext {{ a, b -> a + b }}}}\")",
        int_lit(pivot),
        int_lit(pivot),
        int_lit(pivot),
        int_lit(pivot),
    )
    .unwrap();

    // Finders, predicates (short-circuit trace), aggregates, folds, reduces.
    let probe_idx = (rng.below(9) as i32) - 2;
    writeln!(
        out,
        "    var pt{id} = \"\"\n    \
         val pAny{id} = xs{id}.any {{ pt{id} = pt{id} + \"a$it;\"; it == {} }}\n    \
         val pAll{id} = xs{id}.all {{ pt{id} = pt{id} + \"l$it;\"; it > -10 }}\n    \
         val pNone{id} = xs{id}.none {{ pt{id} = pt{id} + \"n$it;\"; it > 100 }}\n    \
         println(\"pred=$pAny{id},$pAll{id},$pNone{id},${{xs{id}.any()}},${{xs{id}.none()}},${{xs{id}.count()}},${{xs{id}.count {{ it > 0 }}}}|$pt{id}\")\n    \
         println(\"find=${{xs{id}.firstOrNull()}}|${{xs{id}.firstOrNull {{ it > {} }}}}|${{xs{id}.lastOrNull()}}|${{xs{id}.lastOrNull {{ it > {} }}}}|${{xs{id}.singleOrNull()}}|${{xs{id}.singleOrNull {{ it == {} }}}}|${{xs{id}.find {{ it < 0 }}}}|${{xs{id}.findLast {{ it < 0 }}}}\")\n    \
         println(\"idx=${{xs{id}.indexOfFirst {{ it > 0 }}}}|${{xs{id}.indexOfLast {{ it > 0 }}}}|${{xs{id}.getOrNull({probe_idx})}}|${{xs{id}.getOrElse({probe_idx}) {{ i -> i * 10 }}}}|${{xs{id}.elementAtOrNull({probe_idx})}}|${{xs{id}.elementAtOrElse({probe_idx}) {{ i -> i - 1 }}}}\")\n    \
         println(\"agg=${{xs{id}.sum()}}|${{xs{id}.average()}}|${{xs{id}.sumOf {{ it * 2 }}}}|${{xs{id}.minOrNull()}}|${{xs{id}.maxOrNull()}}|${{xs{id}.minByOrNull {{ it * it }}}}|${{xs{id}.maxByOrNull {{ it * it }}}}\")\n    \
         println(\"fold=${{xs{id}.reduceOrNull {{ acc, v -> acc * 3 + v }}}}|${{xs{id}.fold(10) {{ acc, v -> acc + v }}}}|${{xs{id}.foldIndexed(0) {{ i, acc, v -> acc + i * v }}}}|${{xs{id}.foldRight(10) {{ v, acc -> acc * 2 + v }}}}\")",
        int_lit(pivot),
        int_lit(pivot),
        int_lit(pivot),
        int_lit(pivot),
    )
    .unwrap();

    // Non-empty only ops (`first`, `last`, `min`, `max`, `minBy`, `maxBy`, `minOf`, `maxOf`, `reduce`, `reduceIndexed`, `reduceRight`, `elementAt`).
    if !vals.is_empty() {
        let valid_idx = rng.below(vals.len());
        writeln!(
            out,
            "    println(\"ne=${{xs{id}.first()}}|${{xs{id}.last()}}|${{xs{id}.elementAt({valid_idx})}}|${{xs{id}.min()}}|${{xs{id}.max()}}|${{xs{id}.minBy {{ it * it }}}}|${{xs{id}.maxBy {{ it * it }}}}|${{xs{id}.minOf {{ it * it }}}}|${{xs{id}.maxOf {{ it * it }}}}|${{xs{id}.reduce {{ a, b -> a - b }}}}|${{xs{id}.reduceIndexed {{ i, a, b -> a + i * b }}}}|${{xs{id}.reduceRight {{ a, b -> a - b }}}}\")"
        )
        .unwrap();
    }

    // Grouping, partition, associate, plus/minus (List & Set), joinToString, withIndex, Range.toList.
    writeln!(
        out,
        "    println(\"grp=${{xs{id}.groupBy {{ it % 3 }}}}|${{xs{id}.groupBy({{ it % 2 }}, {{ it * 10 }})}}|${{xs{id}.partition {{ it >= 0 }}}}\")\n    \
         println(\"assoc=${{xs{id}.associate {{ it to (it * 2) }}}}|${{xs{id}.associateBy {{ it % 3 }}}}|${{xs{id}.associateBy({{ it % 3 }}, {{ it + 5 }})}}|${{xs{id}.associateWith {{ it * it }}}}\")\n    \
         val st{id} = xs{id}.toSet()\n    \
         println(\"pm=${{xs{id} + 99}}|${{xs{id} + ys{id}}}|${{xs{id} - {}}}|${{xs{id} - ys{id}}}|${{st{id} + 99}}|${{st{id} + ys{id}}}|${{st{id} - {}}}|${{st{id} - ys{id}}}\")\n    \
         println(\"jts=${{xs{id}.joinToString()}}|${{xs{id}.joinToString(\":\", \"[\", \"]\", {join_limit}, \"..\", {{ \"#${{it}}\" }})}}\")\n    \
         var wi{id} = \"\"\n    \
         for ((i, v) in xs{id}.withIndex()) wi{id} = wi{id} + \"$i:$v,\"\n    \
         println(\"wi=$wi{id} rng=${{(0..{count_arg}).toList()}}|${{(0..<{count_arg}).toList()}}|${{(3..1).toList()}}\")",
        int_lit(pivot),
        int_lit(pivot),
    )
    .unwrap();
}

/// Module 3: `Long`, `Double` (with `NaN`, `-0.0`, `0.0`), `String` (Unicode/emoji), `Boolean`, `Char`.
fn emit_scalar_types(rng: &mut Rng, out: &mut String, id: usize) {
    let pick_list = |rng: &mut Rng, pool: &[&str], min: usize, max: usize| -> String {
        let len = min + rng.below(max - min + 1);
        (0..len)
            .map(|_| *rng.pick(pool))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let longs = pick_list(rng, LONGS, 1, 5);
    let doubles = pick_list(rng, DOUBLES, 2, 6);
    let strings = pick_list(rng, STRINGS, 1, 5);
    let chars = pick_list(rng, CHARS, 1, 5);
    let bools = if rng.chance(50) {
        "true, false, true"
    } else {
        "false, false, true"
    };

    writeln!(
        out,
        "    val ls{id} = listOf<Long>({longs})\n    \
         println(\"long=$ls{id}|h=${{ls{id}.hashCode()}}|s=${{ls{id}.sorted()}}|min=${{ls{id}.min()}}|max=${{ls{id}.max()}}|d=${{ls{id}.distinct()}}\")"
    )
    .unwrap();

    // Always include NaN, -0.0, 0.0 checks on Double lists/sets/maps, plus minBy/maxBy/minOf/maxOf!
    writeln!(
        out,
        "    val ds{id} = listOf<Double>({doubles})\n    \
         val dEdge{id} = listOf<Double>(0.0, -0.0, (0.0 / 0.0), 1.5, -0.0, (0.0 / 0.0))\n    \
         val dMap{id} = mutableMapOf<Double, Int>(0.0 to 1, -0.0 to 2, (0.0 / 0.0) to 3)\n    \
         println(\"dbl=$ds{id}|s=${{ds{id}.sorted()}}|sd=${{ds{id}.sortedDescending()}}|min=${{ds{id}.min()}}|max=${{ds{id}.max()}}|minOf=${{ds{id}.minOf {{ it }}}}|maxOf=${{ds{id}.maxOf {{ it }}}}|minBy=${{ds{id}.minBy {{ it }}}}|maxBy=${{ds{id}.maxBy {{ it }}}}|d=${{ds{id}.distinct()}}\")\n    \
         println(\"dblEdge=eqNan:${{listOf(0.0 / 0.0) == listOf(0.0 / 0.0)}}|eqZero:${{listOf(0.0) == listOf(-0.0)}}|cNeg:${{listOf(0.0).contains(-0.0)}}|cNan:${{listOf(0.0 / 0.0).contains(0.0 / 0.0)}}|s=${{dEdge{id}.sorted()}}|d=${{dEdge{id}.distinct()}}|m=$dMap{id}|m0=${{dMap{id}[0.0]}}|mn0=${{dMap{id}[-0.0]}}|mNan=${{dMap{id}[0.0 / 0.0]}}\")"
    )
    .unwrap();

    writeln!(
        out,
        "    val ss{id} = listOf<String>({strings})\n    \
         println(\"str=$ss{id}|h=${{ss{id}.hashCode()}}|s=${{ss{id}.sorted()}}|min=${{ss{id}.min()}}|max=${{ss{id}.max()}}|d=${{ss{id}.distinct()}}|j=${{ss{id}.joinToString(\"|\")}}\")\n    \
         val cs{id} = listOf<Char>({chars})\n    \
         println(\"chr=$cs{id}|h=${{cs{id}.hashCode()}}|s=${{cs{id}.sorted()}}|min=${{cs{id}.min()}}|max=${{cs{id}.max()}}|d=${{cs{id}.distinct()}}\")\n    \
         val bs{id} = listOf<Boolean>({bools})\n    \
         println(\"bool=$bs{id}|h=${{bs{id}.hashCode()}}|s=${{bs{id}.sorted()}}|d=${{bs{id}.distinct()}}\")"
    )
    .unwrap();
}

/// Module 4: Nullable elements (`Int?`, `String?`, `Double?`, `Item?`), `null` keys & values.
fn emit_nullables(rng: &mut Rng, out: &mut String, id: usize) {
    let mut ni = Vec::new();
    for _ in 0..(2 + rng.below(5)) {
        if rng.chance(35) {
            ni.push("null".to_string());
        } else {
            ni.push(int_lit(*rng.pick(SMALL_INTS)));
        }
    }
    let mut ns = Vec::new();
    for _ in 0..(2 + rng.below(5)) {
        if rng.chance(35) {
            ns.push("null".to_string());
        } else {
            ns.push((*rng.pick(STRINGS)).to_string());
        }
    }
    writeln!(
        out,
        "    val ni{id} = listOf<Int?>({})\n    \
         val ns{id} = listOf<String?>({})\n    \
         val nItems{id} = listOf<Item?>(Item(1, \"a\"), null, Item(2, \"b\"), null)\n    \
         println(\"ni=$ni{id}|h=${{ni{id}.hashCode()}}|fn=${{ni{id}.filterNotNull()}}|cNull=${{ni{id}.contains(null)}}|iNull=${{ni{id}.indexOf(null)}}|d=${{ni{id}.distinct()}}|j=${{ni{id}.joinToString()}}\")\n    \
         println(\"ns=$ns{id}|h=${{ns{id}.hashCode()}}|fn=${{ns{id}.filterNotNull()}}|mn=${{ns{id}.mapNotNull {{ it?.length }}}}|d=${{ns{id}.distinct()}}\")\n    \
         println(\"nItems=$nItems{id}|fn=${{nItems{id}.filterNotNull()}}|cNull=${{nItems{id}.contains(null)}}\")\n    \
         val nm{id} = mutableMapOf<String?, Int?>(null to 10, \"a\" to null, \"b\" to 20)\n    \
         println(\"nm=$nm{id}|h=${{nm{id}.hashCode()}}|gNull=${{nm{id}[null]}}|gA=${{nm{id}[\"a\"]}}|gMiss=${{nm{id}[\"z\"]}}|ckNull=${{nm{id}.containsKey(null)}}|cvNull=${{nm{id}.containsValue(null)}}|gvA=${{nm{id}.getValue(\"a\")}}|gvNull=${{nm{id}.getValue(null)}}|goe=${{nm{id}.getOrElse(\"a\") {{ 99 }}}}|gop=${{nm{id}.getOrPut(\"a\") {{ 77 }}}}\")\n    \
         println(\"nmAfter=$nm{id}\")\n    \
         val nullMapA{id} = mapOf<String, Int?>(\"a\" to null)\n    \
         val nullMapB{id} = mapOf<String, Int?>(\"b\" to null)\n    \
         val nullMapC{id} = mapOf<String, Int?>(\"b\" to 1)\n    \
         println(\"nullMapEq=${{nullMapA{id} == nullMapB{id}}},${{nullMapA{id} == nullMapC{id}}},${{nullMapA{id} == mapOf<String, Int?>(\"a\" to null)}}\")\n    \
         val nset{id} = mutableSetOf<Int?>(null, 1, null, 2)\n    \
         println(\"nset=$nset{id}|h=${{nset{id}.hashCode()}}|c=${{nset{id}.contains(null)}}|r=${{nset{id}.remove(null)}}|after=$nset{id}\")",
        ni.join(", "),
        ns.join(", "),
    )
    .unwrap();
}

/// Module 5: User `data class Item : Comparable<Item>`, collision-heavy `BucketKey`, `Pair`,
/// hash-table growth & compaction, and `HashSet`/`HashMap` order-independent checks.
fn emit_classes_and_collisions(rng: &mut Rng, out: &mut String, id: usize) {
    let mut items = Vec::new();
    let count = 3 + rng.below(5);
    for _ in 0..count {
        let key = rng.below(3) as i32; // frequent ties to test sort stability!
        let tag = *rng.pick(TAGS);
        items.push(format!("Item({key}, {tag})"));
    }
    writeln!(
        out,
        "    val items{id} = listOf<Item>({})\n    \
         println(\"items=$items{id}|h=${{items{id}.hashCode()}}|s=${{items{id}.sorted()}}|sb=${{items{id}.sortedBy {{ it.id }}}}|sbd=${{items{id}.sortedByDescending {{ it.id }}}}|sw=${{items{id}.sortedWith(ItemTagComparator())}}|min=${{items{id}.min()}}|max=${{items{id}.max()}}|db=${{items{id}.distinctBy {{ it.id }}}}|gb=${{items{id}.groupBy {{ it.id }}}}\")",
        items.join(", "),
    )
    .unwrap();

    // Stress HashMap / LinkedHashMap / LinkedHashSet / HashSet with collisions, growth, and
    // hole compaction (>16 entries inserted, half deleted, more inserted!).
    let insert_count = 12 + rng.below(9);
    writeln!(
        out,
        "    val bmap{id} = LinkedHashMap<BucketKey, Int>()\n    \
         val hmap{id} = HashMap<BucketKey, Int>()\n    \
         val bset{id} = LinkedHashSet<BucketKey>()\n    \
         val hset{id} = HashSet<BucketKey>()"
    )
    .unwrap();
    for i in 0..insert_count {
        let k = rng.below(14);
        let bucket = k % 3;
        let v = (i as i32) * 3 - 5;
        writeln!(
            out,
            "    bmap{id}[BucketKey({k}, {bucket})] = {v}; hmap{id}[BucketKey({k}, {bucket})] = {v}; bset{id}.add(BucketKey({k}, {bucket})); hset{id}.add(BucketKey({k}, {bucket}))"
        )
        .unwrap();
    }
    // Remove roughly half to create holes, then re-insert to trigger compaction.
    for _ in 0..(insert_count / 2) {
        let k = rng.below(14);
        let bucket = k % 3;
        writeln!(
            out,
            "    bmap{id}.remove(BucketKey({k}, {bucket})); hmap{id}.remove(BucketKey({k}, {bucket})); bset{id}.remove(BucketKey({k}, {bucket})); hset{id}.remove(BucketKey({k}, {bucket}))"
        )
        .unwrap();
    }
    for i in 0..10 {
        let k = rng.below(18);
        let bucket = k % 3;
        writeln!(
            out,
            "    bmap{id}[BucketKey({k}, {bucket})] = {}; hmap{id}[BucketKey({k}, {bucket})] = {}; bset{id}.add(BucketKey({k}, {bucket})); hset{id}.add(BucketKey({k}, {bucket}))",
            100 + i,
            100 + i,
        )
        .unwrap();
    }
    // Print insertion-ordered `bmap`/`bset` text, and order-independent checks for `hmap`/`hset`!
    writeln!(
        out,
        "    println(\"bmap=$bmap{id}|sz=${{bmap{id}.size}}|eqH=${{bmap{id} == hmap{id}}}|hEq=${{bmap{id}.hashCode() == hmap{id}.hashCode()}}|hSz=${{hmap{id}.size}}\")\n    \
         println(\"bset=$bset{id}|sz=${{bset{id}.size}}|eqH=${{bset{id} == hset{id}}}|hEq=${{bset{id}.hashCode() == hset{id}.hashCode()}}|hSz=${{hset{id}.size}}\")"
    )
    .unwrap();

    // ExtremeComp: `compareTo` returns `Int.MIN_VALUE` / `Int.MAX_VALUE` (exercises sign negation
    // overflow bugs in `minBy`/`minByOrNull`/`maxBy`/`maxByOrNull`/`sortedDescending`), plus
    // collection copy constructors (`ArrayList(set)`, `LinkedHashSet(list)`, `LinkedHashMap(map)`).
    writeln!(
        out,
        "    val ecs{id} = listOf(ExtremeComp(3), ExtremeComp(1), ExtremeComp(2), ExtremeComp(0))\n    \
         println(\"ec=s:${{ecs{id}.sorted()}}|sd:${{ecs{id}.sortedDescending()}}|min:${{ecs{id}.min()}}|max:${{ecs{id}.max()}}|minBy:${{ecs{id}.minBy {{ it }}}}|maxBy:${{ecs{id}.maxBy {{ it }}}}|minByN:${{ecs{id}.minByOrNull {{ it }}}}|maxByN:${{ecs{id}.maxByOrNull {{ it }}}}\")\n    \
         val copyList{id} = ArrayList<BucketKey>(bset{id})\n    \
         val copySet{id} = LinkedHashSet<BucketKey>(copyList{id})\n    \
         val copyMap{id} = LinkedHashMap<BucketKey, Int>(bmap{id})\n    \
         println(\"copies=sEq:${{copySet{id} == bset{id}}}|mEq:${{copyMap{id} == bmap{id}}}|lSz:${{copyList{id}.size}}\")"
    )
    .unwrap();

    // Pair checks.
    let p_int = *rng.pick(INTS);
    let p_str = *rng.pick(STRINGS);
    writeln!(
        out,
        "    val pair{id} = {p_str} to {p_int}\n    \
         val (pf{id}, ps{id}) = pair{id}\n    \
         println(\"pair=$pair{id}|h=${{pair{id}.hashCode()}}|eq=${{pair{id} == Pair({p_str}, {p_int})}}|d=$pf{id}:$ps{id}\")"
    )
    .unwrap();
}

/// Module 6: Map operations, views (`keys`, `values`, `entries`), iterator `remove()`, `entry.setValue`,
/// map operators, and non-raising concurrent updates.
fn emit_maps_and_views(rng: &mut Rng, out: &mut String, id: usize) {
    let keys = ["\"a\"", "\"b\"", "\"c\"", "\"d\"", "\"e\"", "\"🚀\""];
    let n = 2 + rng.below(4);
    let mut pairs = Vec::new();
    for _ in 0..n {
        let k = *rng.pick(&keys);
        let v = int_lit(*rng.pick(SMALL_INTS));
        pairs.push(format!("{k} to {v}"));
    }
    writeln!(
        out,
        "    val mp{id} = mutableMapOf<String, Int>({})\n    \
         val roMp{id} = mapOf<String, Int>({})\n    \
         val lm{id} = linkedMapOf<String, Int>({})\n    \
         println(\"mp=$mp{id}|eq=${{mp{id} == roMp{id}}}|eqL=${{mp{id} == lm{id}}}|h=${{mp{id}.hashCode()}}|emptyEq=${{emptyMap<String, Int>() == mutableMapOf<String, Int>()}}\")",
        pairs.join(", "),
        pairs.join(", "),
        pairs.join(", "),
    )
    .unwrap();

    // View reads, live mutations, iterator.remove(), entry.setValue().
    writeln!(
        out,
        "    val ks{id} = mp{id}.keys\n    \
         val vs{id} = mp{id}.values\n    \
         val es{id} = mp{id}.entries\n    \
         mp{id}[\"z\"] = 99\n    \
         println(\"views=ks:$ks{id}|vs:$vs{id}|es:$es{id}|ksEq=${{ks{id} == mp{id}.keys}}|ksH=${{ks{id}.hashCode()}}\")\n    \
         val itE{id} = mp{id}.entries.iterator()\n    \
         while (itE{id}.hasNext()) {{\n        \
         val e = itE{id}.next()\n        \
         if (e.value < 0) {{\n            \
         itE{id}.remove()\n        \
         }} else {{\n            \
         e.setValue(e.value + 1)\n        \
         }}\n    \
         }}\n    \
         println(\"afterEntryIter=$mp{id}|ksRem=${{mp{id}.keys.remove(\"z\")}}|afterKsRem=$mp{id}\")"
    )
    .unwrap();

    // Non-raising concurrent mutations (D10): replacing existing key during `for`, adding key after last,
    // adding already-present element to set during `for`.
    writeln!(
        out,
        "    for (k in mp{id}.keys) mp{id}[k] = (mp{id}[k] ?: 0) + 10\n    \
         val afterLast{id} = mutableMapOf(\"x\" to 1)\n    \
         var alSeen{id} = \"\"\n    \
         for (k in afterLast{id}.keys) {{\n        \
         alSeen{id} = alSeen{id} + k\n        \
         afterLast{id}[\"y\"] = 2\n    \
         }}\n    \
         val dupSet{id} = mutableSetOf(1, 2)\n    \
         for (x in dupSet{id}) dupSet{id}.add(x)\n    \
         println(\"safeConc=$mp{id}|al=$alSeen{id}:$afterLast{id}|ds=$dupSet{id}\")"
    )
    .unwrap();

    // Map operators + loops + toList/toMap/toMutableMap/putAll.
    writeln!(
        out,
        "    var loopA{id} = \"\"\n    \
         for ((k, v) in mp{id}) loopA{id} = loopA{id} + \"$k=$v;\"\n    \
         var loopB{id} = \"\"\n    \
         mp{id}.forEach {{ k, v -> loopB{id} = loopB{id} + \"$k:$v;\" }}\n    \
         var loopC{id} = \"\"\n    \
         mp{id}.forEach {{ (k, v) -> loopC{id} = loopC{id} + \"$v/$k;\" }}\n    \
         println(\"mapOps=mv:${{mp{id}.mapValues {{ it.value * 2 }}}}|mk:${{mp{id}.mapKeys {{ it.key + \"!\" }}}}|f:${{mp{id}.filter {{ it.value > 10 }}}}|fn:${{mp{id}.filterNot {{ it.value > 10 }}}}|fk:${{mp{id}.filterKeys {{ it != \"a\" }}}}|fv:${{mp{id}.filterValues {{ it % 2 == 0 }}}}|m:${{mp{id}.map {{ \"${{it.key}}:${{it.value}}\" }}}}\")\n    \
         println(\"mapLoops=$loopA{id}|$loopB{id}|$loopC{id}|tl=${{mp{id}.toList()}}|rt=${{mp{id}.toList().toMap() == mp{id}}}|gop=${{mp{id}.getOrPut(\"newK\") {{ 7 }}}}|goe=${{mp{id}.getOrElse(\"miss\") {{ -9 }}}}|god=${{mp{id}.getOrDefault(\"miss\", -8) }}|cv=${{mp{id}.containsValue(7)}}\")\n    \
         val cp{id} = mp{id}.toMutableMap()\n    \
         cp{id}.putAll(mapOf(\"p1\" to 1, \"a\" to 55))\n    \
         println(\"cp=$cp{id}\")"
    )
    .unwrap();
}

/// Module 7: Nested collections, self-containing collections (cleaned up before exit so zero
/// leaks), and `String.split`, `lines`, `toList`.
fn emit_nested_and_strings(rng: &mut Rng, out: &mut String, id: usize) {
    let a = rand_small_int_vec(rng, 0, 3);
    let b = rand_small_int_vec(rng, 0, 3);
    let c = rand_small_int_vec(rng, 0, 3);

    writeln!(
        out,
        "    val grid{id} = mutableListOf(mutableListOf<Int>({}), mutableListOf<Int>({}), mutableListOf<Int>({}))\n    \
         grid{id}[0].add(99)\n    \
         val roGrid{id}: List<List<Int>> = listOf(listOf<Int>({}), listOf<Int>({}), listOf<Int>({}))\n    \
         println(\"nested=$grid{id}|flat=${{roGrid{id}.flatten()}}|h=${{grid{id}.hashCode()}}\")\n    \
         val grouped{id} = mutableMapOf<String, MutableList<Int>>()\n    \
         for (n in 1..6) grouped{id}.getOrPut(if (n % 2 == 0) \"even\" else \"odd\") {{ mutableListOf<Int>() }}.add(n)\n    \
         println(\"nestedMap=$grouped{id}|h=${{grouped{id}.hashCode()}}\")",
        join_ints(&a),
        join_ints(&b),
        join_ints(&c),
        join_ints(&a),
        join_ints(&b),
        join_ints(&c),
    )
    .unwrap();

    // Self-containing list & map (`(this Collection)` and `(this Map)`), cleared before return!
    writeln!(
        out,
        "    val selfList{id} = mutableListOf<Any?>(1)\n    \
         selfList{id}.add(selfList{id})\n    \
         println(\"selfList=$selfList{id}\")\n    \
         selfList{id}.clear()\n    \
         val selfMap{id} = mutableMapOf<Any?, Any?>(\"k\" to 1)\n    \
         selfMap{id}[\"self\"] = selfMap{id}\n    \
         println(\"selfMap=$selfMap{id}\")\n    \
         selfMap{id}.clear()"
    )
    .unwrap();

    // String collection functions: split (single/multiple, empty delimiter, Char, limit,
    // ignoreCase), lines, and toList. Compare UTF-16 code units via `.map { it.code }` so astral
    // surrogate halves compare identically without JVM's `?` vs Prism's U+FFFD stdout encoding.
    let samples = [
        "\"\"",
        "\"a,b,,c,\"",
        "\"foo::bar:baz\"",
        "\"aXbxcXd\"",
        "\"line1\\r\\nline2\\rline3\\n\"",
        "\"\\r\\n\\r\"",
        "\"aé🚀b\"",
    ];
    let s1 = *rng.pick(&samples);
    let s2 = *rng.pick(&samples);
    let lim = rng.below(4);
    writeln!(
        out,
        "    println(\"strOps1=${{{s1}.split(\",\")}}|${{{s1}.split(\",\", limit = {lim})}}|${{{s1}.split(\",\", \":\", \"x\", ignoreCase = true)}}|${{{s1}.split(',')}}|${{{s1}.lines()}}|${{{s1}.toList().map {{ it.code }}}}\")\n    \
         println(\"strOps2=${{{s2}.split(\"x\", ignoreCase = true, limit = {lim})}}|${{{s2}.split(':', ',')}}|${{{s2}.lines()}}|${{{s2}.toList().map {{ it.code }}}}|${{\"ab\".split(\"\")}}|${{\"ab\".split(\"\", limit = 3)}}|${{\"aé\".toList()}}\")"
    )
    .unwrap();
}

/// Module 8: Raising cases (D10), one per raising seed (`seed % 5 == 0`).
fn emit_raising_case(rng: &mut Rng) -> GeneratedProgram {
    let mut body = String::new();
    let scenario = rng.below(36);
    let (kind, exact_message) = match scenario {
        0 => {
            writeln!(
                body,
                "    val xs = listOf(10, 20)\n    println(xs.size)\n    println(xs[2])"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        1 => {
            writeln!(
                body,
                "    val xs = mutableListOf(10, 20)\n    println(xs.size)\n    println(xs[-1])"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        2 => {
            writeln!(
                body,
                "    val xs: List<Int> = emptyList()\n    println(xs.size)\n    println(xs[0])"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        3 => {
            writeln!(
                body,
                "    val xs: List<Int> = WrapList(arrayListOf(1, 2))\n    println(xs.size)\n    println(xs[5])"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        4 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    println(xs)\n    xs[2] = 9"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        5 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    println(xs)\n    xs.removeAt(-1)"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        6 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    println(xs)\n    xs.add(3, 9)"
            )
            .unwrap();
            ("IndexOutOfBoundsException", None)
        }
        7 => {
            writeln!(
                body,
                "    val s = setOf(1, 2)\n    println(s)\n    println(s.elementAt(5))"
            )
            .unwrap();
            (
                "IndexOutOfBoundsException",
                Some("Collection doesn't contain element at index 5."),
            )
        }
        8 => {
            writeln!(
                body,
                "    val xs = emptyList<Int>()\n    println(xs)\n    println(xs.first())"
            )
            .unwrap();
            ("NoSuchElementException", Some("List is empty."))
        }
        9 => {
            writeln!(
                body,
                "    val s = emptySet<Int>()\n    println(s)\n    println(s.first())"
            )
            .unwrap();
            ("NoSuchElementException", Some("Collection is empty."))
        }
        10 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    println(xs)\n    println(xs.first {{ it > 10 }})"
            )
            .unwrap();
            (
                "NoSuchElementException",
                Some("Collection contains no element matching the predicate."),
            )
        }
        11 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    println(xs)\n    println(xs.last {{ it > 10 }})"
            )
            .unwrap();
            (
                "NoSuchElementException",
                Some("List contains no element matching the predicate."),
            )
        }
        12 => {
            writeln!(
                body,
                "    val xs = emptyList<Int>()\n    println(xs)\n    println(xs.min())"
            )
            .unwrap();
            ("NoSuchElementException", None)
        }
        13 => {
            writeln!(
                body,
                "    val xs = emptyList<Int>()\n    println(xs)\n    println(xs.max())"
            )
            .unwrap();
            ("NoSuchElementException", None)
        }
        14 => {
            writeln!(
                body,
                "    val m = mapOf(\"a\" to 1)\n    println(m)\n    println(m.getValue(\"b\"))"
            )
            .unwrap();
            (
                "NoSuchElementException",
                Some("Key b is missing in the map."),
            )
        }
        15 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2)\n    println(xs)\n    println(xs.single())"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("List has more than one element."),
            )
        }
        16 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    println(xs)\n    println(xs.take(-1))"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("Requested element count -1 is less than zero."),
            )
        }
        17 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    println(xs)\n    println(xs.chunked(0))"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("size 0 must be greater than zero."),
            )
        }
        18 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    println(xs)\n    println(xs.windowed(0, 2))"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("Both size 0 and step 2 must be greater than zero."),
            )
        }
        19 => {
            writeln!(body, "    println(\"a,b\".split(\",\", limit = -1))").unwrap();
            (
                "IllegalArgumentException",
                Some("Limit must be non-negative, but was -1"),
            )
        }
        20 => {
            writeln!(
                body,
                "    val xs = emptyList<Int>()\n    println(xs)\n    println(xs.reduce {{ a, b -> a + b }})"
            )
            .unwrap();
            (
                "UnsupportedOperationException",
                Some("Empty collection can't be reduced."),
            )
        }
        21 => {
            writeln!(
                body,
                "    val xs = emptyList<Int>()\n    println(xs)\n    println(xs.reduceRight {{ a, b -> a + b }})"
            )
            .unwrap();
            (
                "UnsupportedOperationException",
                Some("Empty list can't be reduced."),
            )
        }
        22 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2, 3)\n    \
                 val view: List<Int> = xs\n    \
                 for (x in view) {{\n        \
                 println(x)\n        \
                 if (x == 1) xs.add(4)\n    \
                 }}"
            )
            .unwrap();
            ("ConcurrentModificationException", None)
        }
        23 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2, 3)\n    \
                 for (x in xs) {{\n        \
                 println(x)\n        \
                 if (x == 1) xs.remove(3)\n    \
                 }}"
            )
            .unwrap();
            ("ConcurrentModificationException", None)
        }
        24 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2, 3)\n    \
                 for (x in xs) {{\n        \
                 println(x)\n        \
                 xs.clear()\n    \
                 }}"
            )
            .unwrap();
            ("ConcurrentModificationException", None)
        }
        25 => {
            writeln!(
                body,
                "    val m = mutableMapOf(\"a\" to 1, \"b\" to 2)\n    \
                 for (k in m.keys) {{\n        \
                 println(k)\n        \
                 if (k == \"a\") m[\"c\"] = 3\n    \
                 }}"
            )
            .unwrap();
            ("ConcurrentModificationException", None)
        }
        26 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    \
                 val it = xs.iterator()\n    \
                 println(it.next())\n    \
                 println(it.next())\n    \
                 println(it.next())"
            )
            .unwrap();
            ("NoSuchElementException", None)
        }
        27 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    \
                 val it = xs.iterator()\n    \
                 println(xs.size)\n    \
                 it.remove()"
            )
            .unwrap();
            ("IllegalStateException", None)
        }
        28 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2)\n    \
                 val it = xs.iterator()\n    \
                 println(it.next())\n    \
                 it.remove()\n    \
                 it.remove()"
            )
            .unwrap();
            ("IllegalStateException", None)
        }
        29 => {
            writeln!(
                body,
                "    val xs = mutableListOf(1, 2, 3)\n    \
                 xs.forEach {{\n        \
                 println(it)\n        \
                 xs.add(9)\n    \
                 }}"
            )
            .unwrap();
            ("ConcurrentModificationException", None)
        }
        30 => {
            writeln!(
                body,
                "    val m = mutableMapOf(\"a\" to 1)\n    \
                 println(m.size)\n    \
                 m.keys.add(\"b\")"
            )
            .unwrap();
            ("UnsupportedOperationException", None)
        }
        31 => {
            writeln!(
                body,
                "    val xs = mutableListOf<Int>()\n    \
                 println(xs.size)\n    \
                 println(xs.removeFirst())"
            )
            .unwrap();
            // JDK 21's `SequencedCollection.removeFirst` throws `NoSuchElementException()` with
            // no message on `ArrayList`, whereas Prism gives Kotlin's `"List is empty."` message.
            ("NoSuchElementException", None)
        }
        32 => {
            writeln!(
                body,
                "    val xs = mutableListOf<Int>()\n    \
                 println(xs.size)\n    \
                 println(xs.removeLast())"
            )
            .unwrap();
            ("NoSuchElementException", None)
        }
        33 => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    \
                 println(xs)\n    \
                 println(xs.single {{ it > 1 }})"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("Collection contains more than one matching element."),
            )
        }
        34 => {
            writeln!(
                body,
                "    val s = linkedSetOf(10, 20)\n    \
                 val it = s.iterator()\n    \
                 println(it.next())\n    \
                 println(it.next())\n    \
                 println(it.next())"
            )
            .unwrap();
            ("NoSuchElementException", None)
        }
        _ => {
            writeln!(
                body,
                "    val xs = listOf(1, 2, 3)\n    \
                 println(xs)\n    \
                 println(xs.drop(-2))"
            )
            .unwrap();
            (
                "IllegalArgumentException",
                Some("Requested element count -2 is less than zero."),
            )
        }
    };
    GeneratedProgram {
        body,
        outcome: Outcome::Raise {
            kind,
            exact_message,
        },
    }
}

/// Generates one deterministic program from `seed`.
fn generate_program(seed: u64) -> GeneratedProgram {
    let mut rng = Rng::new(seed);
    if seed.is_multiple_of(5) {
        return emit_raising_case(&mut rng);
    }
    let mut body = String::new();
    // Pick 3 to 4 distinct modules per seed so every seed is rich yet fast to compile & run,
    // and every module is hit hundreds of times across a 2,000-seed sweep.
    let mut modules = [0usize, 1, 2, 3, 4, 5, 6];
    // Fisher-Yates shuffle.
    for i in (1..modules.len()).rev() {
        let j = rng.below(i + 1);
        modules.swap(i, j);
    }
    let count = 3 + rng.below(2);
    for (slot, &module) in modules.iter().take(count).enumerate() {
        match module {
            0 => emit_list_mutations_and_loops(&mut rng, &mut body, slot),
            1 => emit_int_operators(&mut rng, &mut body, slot),
            2 => emit_scalar_types(&mut rng, &mut body, slot),
            3 => emit_nullables(&mut rng, &mut body, slot),
            4 => emit_classes_and_collisions(&mut rng, &mut body, slot),
            5 => emit_maps_and_views(&mut rng, &mut body, slot),
            _ => emit_nested_and_strings(&mut rng, &mut body, slot),
        }
    }
    GeneratedProgram {
        body,
        outcome: Outcome::Ok,
    }
}

fn unique_temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "prism_collection_programs_{}_{}_{}",
        name,
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn run_prism(file: &Path, dir: &Path, cache: &Path, naive: bool) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prism"));
    cmd.current_dir(dir)
        .env("PRISM_CACHE", cache)
        .args(["run", "--check-allocations"])
        .arg(file);
    if naive {
        cmd.env("PRISM_COUNTS", "naive");
    }
    let output = cmd.output().expect("failed to execute prism CLI");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn check_wrap_list_parity(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        if line.starts_with("wrap ") && line != "wrap eq1=true eq2=true h=true t=true" {
            return Some(format!("WrapList parity mismatch: {line}"));
        }
        if let Some(sums) = line.strip_prefix("sums=") {
            let entries: Vec<&str> = sums.split(',').collect();
            if entries.len() != 8 || entries.iter().any(|entry| *entry != entries[0]) {
                return Some(format!("ArrayList/WrapList sum mismatch: {line}"));
            }
        }
    }
    None
}

fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<(), String> {
    let program = generate_program(seed);
    let source = program.prism_source();
    let directory = root.join(format!("seed-{}", seed));
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("main.prism");
    fs::write(&file, &source).unwrap();

    let (default_code, default_out, default_err) = run_prism(&file, &directory, cache, false);
    let (naive_code, naive_out, naive_err) = run_prism(&file, &directory, cache, true);

    let problem = match &program.outcome {
        Outcome::Ok => {
            if default_code != Some(0) {
                Some(format!("default status {:?}", default_code))
            } else if !default_err.is_empty() {
                Some("non-empty default stderr".to_string())
            } else if naive_code != Some(0) {
                Some(format!("naive status {:?}", naive_code))
            } else if !naive_err.is_empty() {
                Some("non-empty naive stderr".to_string())
            } else if default_out != naive_out {
                Some("default stdout differs from PRISM_COUNTS=naive".to_string())
            } else {
                check_wrap_list_parity(&default_out)
            }
        }
        Outcome::Raise {
            kind,
            exact_message,
        } => {
            let expected_prefix = match exact_message {
                Some(msg) => format!("{kind}: {msg}"),
                None => kind.to_string(),
            };
            if default_code != Some(101) {
                Some(format!("expected status 101, got {:?}", default_code))
            } else if naive_code != Some(101) {
                Some(format!("expected naive status 101, got {:?}", naive_code))
            } else if default_out != naive_out {
                Some("pre-raise stdout differs between default and naive".to_string())
            } else if !default_err.contains(&expected_prefix) {
                Some(format!("default stderr missing `{expected_prefix}`"))
            } else if !naive_err.contains(&expected_prefix) {
                Some(format!("naive stderr missing `{expected_prefix}`"))
            } else if default_err.contains("leak") || naive_err.contains("leak") {
                Some("allocation leak reported on raise".to_string())
            } else {
                None
            }
        }
    };

    match problem {
        None => {
            let _ = fs::remove_dir_all(&directory);
            Ok(())
        }
        Some(problem) => Err(format!(
            "seed {}: {}\n  default stderr:\n{}\n  naive stderr:\n{}\n  program: {}",
            seed,
            problem,
            default_err
                .lines()
                .take(10)
                .map(|l| format!("    {l}"))
                .collect::<Vec<_>>()
                .join("\n"),
            naive_err
                .lines()
                .take(10)
                .map(|l| format!("    {l}"))
                .collect::<Vec<_>>()
                .join("\n"),
            file.display()
        )),
    }
}

fn check_seeds(seeds: Vec<u64>, deadline: Option<Instant>) -> (usize, usize, Vec<String>) {
    let root = unique_temp_dir("run");
    let queue = Arc::new(Mutex::new(seeds.into_iter()));
    let tally = Arc::new(Mutex::new((0usize, 0usize, Vec::new())));
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let (queue, tally) = (Arc::clone(&queue), Arc::clone(&tally));
            let root = root.clone();
            std::thread::spawn(move || {
                let cache = root.join(format!("cache-{}", worker));
                loop {
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        break;
                    }
                    let Some(seed) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let is_raise = seed.is_multiple_of(5);
                    let result = check_seed(seed, &root, &cache);
                    let mut tally = tally.lock().unwrap();
                    tally.0 += 1;
                    if is_raise {
                        tally.1 += 1;
                    }
                    if let Err(failure) = result {
                        tally.2.push(failure);
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let tally = std::mem::take(&mut *tally.lock().unwrap());
    if tally.2.is_empty() {
        let _ = fs::remove_dir_all(&root);
    }
    tally
}

fn export_kotlin(seeds: &[u64], dir: &Path) {
    let prism_dir = dir.join("prism");
    let kotlin_dir = dir.join("kotlin");
    let meta_dir = dir.join("meta");
    fs::create_dir_all(&prism_dir).unwrap();
    fs::create_dir_all(&kotlin_dir).unwrap();
    fs::create_dir_all(&meta_dir).unwrap();
    for &seed in seeds {
        let program = generate_program(seed);
        fs::write(
            prism_dir.join(format!("seed_{seed}.prism")),
            program.prism_source(),
        )
        .unwrap();
        fs::write(
            kotlin_dir.join(format!("Seed{seed}.kt")),
            program.kotlin_source(seed),
        )
        .unwrap();
        fs::write(
            meta_dir.join(format!("seed_{seed}.txt")),
            program.meta_line(),
        )
        .unwrap();
    }
    println!(
        "collection programs: exported {} Prism + Kotlin programs to {}",
        seeds.len(),
        dir.display()
    );
}

fn seeds_and_deadline(
    default_count: u64,
    default_seconds: Option<u64>,
) -> (Vec<u64>, Option<Instant>) {
    let seconds = std::env::var("PRISM_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .or(default_seconds);
    match seconds {
        Some(seconds) => {
            let first = std::env::var("PRISM_FUZZ_SEED")
                .ok()
                .and_then(|seed| seed.parse::<u64>().ok())
                .unwrap_or_else(|| {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs()
                });
            println!(
                "collection programs: seeds from {} for {} s",
                first, seconds
            );
            (
                (first..first + 10_000_000).collect(),
                Some(Instant::now() + Duration::from_secs(seconds)),
            )
        }
        None => {
            let count = std::env::var("PRISM_FUZZ_PROGRAMS")
                .ok()
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or(default_count);
            ((1..=count).collect(), None)
        }
    }
}

/// Fixed seeds run in `cargo test`: every seed runs under `--check-allocations` in both default
/// and `PRISM_COUNTS=naive` modes, checking fast-path vs `WrapList` equivalence and D10 errors.
/// Under `PRISM_COLLECTIONS_KOTLIN=<dir>`, exports standalone Prism and Kotlin 2.1.10 sources.
#[test]
fn collection_programs_match_reference() {
    if let Ok(dir) = std::env::var("PRISM_COLLECTIONS_KOTLIN") {
        let count = std::env::var("PRISM_FUZZ_PROGRAMS")
            .ok()
            .and_then(|count| count.parse::<u64>().ok())
            .unwrap_or(2000);
        let first = std::env::var("PRISM_FUZZ_SEED")
            .ok()
            .and_then(|seed| seed.parse::<u64>().ok())
            .unwrap_or(1);
        let seeds: Vec<u64> = (first..first + count).collect();
        export_kotlin(&seeds, Path::new(&dir));
        return;
    }
    let (seeds, deadline) = seeds_and_deadline(40, None);
    let (checked, raising, failures) = check_seeds(seeds, deadline);
    println!(
        "collection programs: {} programs checked ({} ok, {} raising)",
        checked,
        checked - raising,
        raising
    );
    assert!(
        failures.is_empty(),
        "{} of {} collection programs failed:\n{}",
        failures.len(),
        checked,
        failures.join("\n\n")
    );
}

/// Long fuzz sweep: `PRISM_FUZZ_SECONDS=200 cargo test --release -p prism-cli --test collection_programs -- --ignored --nocapture`.
#[test]
#[ignore = "fuzz run: pass --ignored --nocapture (defaults to PRISM_FUZZ_SECONDS=200)"]
fn fuzz_collection_programs() {
    let (seeds, deadline) = seeds_and_deadline(0, Some(200));
    let (checked, raising, failures) = check_seeds(seeds, deadline);
    println!(
        "collection programs fuzz: {} programs checked ({} ok, {} raising)",
        checked,
        checked - raising,
        raising
    );
    assert!(
        failures.is_empty(),
        "{} of {} collection programs failed:\n{}",
        failures.len(),
        checked,
        failures.join("\n\n")
    );
}

/// Reproduces a single seed: `PRISM_FUZZ_ONE_COLLECTION=<seed>`.
#[test]
fn one_collection_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_COLLECTION")
        .ok()
        .and_then(|seed| seed.parse::<u64>().ok())
    else {
        return;
    };
    let program = generate_program(seed);
    println!("{}", program.prism_source());
    let root = unique_temp_dir("one");
    let result = check_seed(seed, &root, &root.join("cache"));
    println!("result: {:?}", result);
    assert!(result.is_ok(), "{:?}", result);
}
