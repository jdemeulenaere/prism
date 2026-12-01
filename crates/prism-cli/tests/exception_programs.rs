//! The differential generator of `exceptions-surface` (D10, Task 6.1): deterministic random
//! programs exercising `throw`, `try`, multiple `catch` clauses, `finally`, nested 2-3 deep
//! `try`/`catch`/`finally`, `return`/`break`/`continue` out of `try`/`catch`/`finally` (including
//! `finally` overriding pending exits and mutating variables read before `return`), runtime errors
//! (division by zero, index out of bounds, string index, cast failure, null cast, number format,
//! empty list `first()`, concurrent modification), preconditions (`require`, `requireNotNull`,
//! `check`, `checkNotNull`, `error`, `TODO`), `Closeable.use`, rethrow, cause wrapping, bound and
//! unused catch parameters, and heap values (`String`/`List`/class objects) across every exit path.
//!
//! Each generated program is valid in both Prism and Kotlin 2.1.10:
//! - Within `cargo test`, every seed runs under `prism run --check-allocations` in both default
//!   and `PRISM_COUNTS=naive` modes; both must agree byte-for-byte on exit status, stdout, and
//!   stderr, with zero leaks or invalid frees.
//! - Under `PRISM_EXCEPTIONS_KOTLIN=<dir>`, writes `prism/seed_<s>.prism`, `kotlin/Seed<s>.kt`,
//!   and `meta/seed_<s>.txt` for `PRISM_FUZZ_PROGRAMS` seeds (default 2,000) for offline
//!   verification against Kotlin 2.1.10 (`K2JVMCompiler` + JDK 21).
//! - `PRISM_FUZZ_SECONDS=<n>` runs new seeds for `n` seconds from `PRISM_FUZZ_SEED`.
//! - `PRISM_FUZZ_ONE_EXCEPTION=<seed>` prints and checks a single seed.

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

const PRISM_PRELUDE: &str = "\
import /prism/collections/first
import /prism/collections/list_of
import /prism/collections/mutable_list_of
import /prism/core
import /prism/core/exceptions
import /prism/core/preconditions
import /prism/text/to_number

fun fmtEx(e: Throwable): String = e.toString()
";

const KOTLIN_PRELUDE_BODY: &str = "\
import java.io.Closeable

fun fmtEx(e: Throwable): String {
    val raw = e.toString()
    if (raw.startsWith(\"Custom(\")) return raw
    val cls = e.javaClass.simpleName
    val msg = e.message
    return if (msg != null) \"$cls: $msg\" else cls
}
";

const SHARED_DECLS: &str = "\
open class AppError(msg: String? = null, cause: Throwable? = null) : RuntimeException(msg, cause)
open class DomainError(msg: String? = null, cause: Throwable? = null) : AppError(msg, cause)
class ValidationError(msg: String? = null) : DomainError(msg)
class CheckedLikeError(msg: String? = null) : Exception(msg)

class CustomToStringError(val tag: String) : AppError(tag) {
    override fun toString(): String = \"Custom($tag)\"
}

class Boxed(val label: String) {
    override fun toString(): String = \"B($label)\"
}

class TrackedRes(val name: String, val failClose: Boolean) : Closeable {
    override fun close() {
        println(\"close:$name\")
        if (failClose) {
            throw IllegalStateException(\"closeFail:$name\")
        }
    }
}

fun zero(): Int = 0
fun idInt(x: Int): Int = x
fun idAny(x: Any?): Any? = x
fun mkTag(prefix: String, n: Int): String = prefix + \":\" + n.toString()
";

/// Whether the generated program is expected to exit 0 or unwind uncaught from `main` with status 101.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Ok,
    Uncaught {
        /// Expected `<Class>: <message>` (exact) or `<Class>` (prefix for JDK-worded messages).
        expected: String,
        exact: bool,
    },
}

struct GeneratedProgram {
    decls: String,
    main_body: String,
    outcome: Outcome,
}

impl GeneratedProgram {
    fn prism_source(&self) -> String {
        format!(
            "{PRISM_PRELUDE}\n{SHARED_DECLS}\n{}\nfun main() {{\n{}}}\n",
            self.decls, self.main_body
        )
    }

    fn kotlin_source(&self, seed: u64) -> String {
        format!(
            "package seed{seed}\n\n{KOTLIN_PRELUDE_BODY}\n{SHARED_DECLS}\n{}\nfun main() {{\n{}}}\n",
            self.decls, self.main_body
        )
    }

    fn meta_line(&self) -> String {
        match &self.outcome {
            Outcome::Ok => "ok\n".to_string(),
            Outcome::Uncaught {
                expected,
                exact: true,
            } => format!("uncaught-exact {expected}\n"),
            Outcome::Uncaught {
                expected,
                exact: false,
            } => format!("uncaught-class {expected}\n"),
        }
    }
}

/// Emits a throwing statement of various exception types (standard + user subclasses + runtime errors).
fn emit_raise_stmt(rng: &mut Rng, tag: &str, indent: &str, allow_jdk_worded: bool) -> String {
    let limit = if allow_jdk_worded { 15 } else { 11 };
    match rng.below(limit) {
        0 => format!("{indent}throw ValidationError(\"{tag}\")\n"),
        1 => format!("{indent}throw DomainError(\"{tag}\")\n"),
        2 => format!("{indent}throw AppError(\"{tag}\")\n"),
        3 => format!("{indent}throw CheckedLikeError(\"{tag}\")\n"),
        4 => format!("{indent}throw CustomToStringError(\"{tag}\")\n"),
        5 => format!("{indent}throw IllegalArgumentException(\"{tag}\")\n"),
        6 => format!("{indent}throw IllegalStateException(\"{tag}\")\n"),
        7 => format!("{indent}println(1 / zero())\n"),
        8 => format!("{indent}println(\"1x\".toInt())\n"),
        9 => format!("{indent}println(emptyList<Int>().first())\n"),
        10 => {
            if rng.chance(50) {
                format!("{indent}require(false) {{ \"{tag}\" }}\n")
            } else {
                format!("{indent}check(false) {{ \"{tag}\" }}\n")
            }
        }
        11 => format!("{indent}println(listOf(\"a\", \"b\")[5])\n"),
        12 => format!("{indent}println(\"abc\"[7])\n"),
        13 => format!("{indent}println(idAny(\"str\") as Int)\n"),
        _ => format!("{indent}println(idAny(null) as String)\n"),
    }
}

/// Scenario A: nested 2-3 deep `try`/`catch`/`finally`, hierarchy matching, bound & unused catch
/// parameters, rethrow, cause wrapping, and `try` as an expression holding heap values.
fn gen_nested_hierarchy(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let f = format!("nestedHierarchy{idx}");
    let depth = 2 + rng.below(2); // 2 or 3
    let use_unused_catch = rng.chance(50);
    let rethrow_inner = rng.chance(40);
    let wrap_cause = rng.chance(40);
    let inner_finally_throws = rng.chance(25);
    let mode = rng.below(6);

    let _ = writeln!(decls, "fun {f}(m: Int): String {{");
    let _ = writeln!(decls, "    val log = mutableListOf<String>()");
    let _ = writeln!(decls, "    val holder = Boxed(mkTag(\"h\", m))");
    let _ = writeln!(decls, "    val outer: String = try {{");
    let _ = writeln!(decls, "        log.add(\"outer-enter\")");
    if depth == 3 {
        let _ = writeln!(decls, "        val mid: String = try {{");
        let _ = writeln!(decls, "            log.add(\"mid-enter\")");
        let _ = writeln!(decls, "            val inner: String = try {{");
        let _ = writeln!(decls, "                log.add(\"inner-enter\")");
        let _ = writeln!(decls, "                val tmp = mkTag(\"in\", m)");
        let _ = writeln!(decls, "                when (m) {{");
        let _ = writeln!(decls, "                    0 -> \"ok:\" + tmp");
        let _ = writeln!(decls, "                    1 -> throw ValidationError(tmp)");
        let _ = writeln!(decls, "                    2 -> throw DomainError(tmp)");
        let _ = writeln!(
            decls,
            "                    3 -> throw CheckedLikeError(tmp)"
        );
        let _ = writeln!(decls, "                    4 -> (1 / zero()).toString()");
        let _ = writeln!(
            decls,
            "                    else -> throw CustomToStringError(tmp)"
        );
        let _ = writeln!(decls, "                }}");
        let _ = writeln!(decls, "            }} catch (e: ValidationError) {{");
        if rethrow_inner {
            let _ = writeln!(decls, "                log.add(\"rethrow-val\")");
            let _ = writeln!(decls, "                throw e");
        } else if wrap_cause {
            let _ = writeln!(decls, "                log.add(\"wrap-val\")");
            let _ = writeln!(decls, "                throw AppError(\"wrapped\", e)");
        } else {
            let _ = writeln!(decls, "                \"caught-val:\" + fmtEx(e)");
        }
        let _ = writeln!(
            decls,
            "            }} catch (unused: ArithmeticException) {{"
        );
        if use_unused_catch {
            let _ = writeln!(decls, "                log.add(\"arith-unused\")");
            let _ = writeln!(decls, "                \"arith-unused\"");
        } else {
            let _ = writeln!(decls, "                \"arith:\" + fmtEx(unused)");
        }
        let _ = writeln!(decls, "            }} finally {{");
        let _ = writeln!(decls, "                log.add(\"inner-fin\")");
        if inner_finally_throws {
            let _ = writeln!(
                decls,
                "                if (m == 2) throw IllegalStateException(\"in-fin\")"
            );
        }
        let _ = writeln!(decls, "            }}");
        let _ = writeln!(decls, "            inner + \"/mid\"");
        let _ = writeln!(decls, "        }} catch (e: DomainError) {{");
        let _ = writeln!(decls, "            \"mid-dom:\" + fmtEx(e)");
        let _ = writeln!(decls, "        }} catch (e: AppError) {{");
        let _ = writeln!(
            decls,
            "            val c = e.cause\n            \"mid-app:\" + fmtEx(e) + \"|\" + (if (c != null) fmtEx(c) else \"none\")"
        );
        let _ = writeln!(decls, "        }} finally {{");
        let _ = writeln!(decls, "            log.add(\"mid-fin\")");
        let _ = writeln!(decls, "        }}");
        let _ = writeln!(decls, "        mid + \"/out\"");
    } else {
        let _ = writeln!(decls, "        val inner: String = try {{");
        let _ = writeln!(decls, "            val tmp = mkTag(\"in2\", m)");
        let _ = writeln!(decls, "            when (m) {{");
        let _ = writeln!(decls, "                0 -> \"ok:\" + tmp");
        let _ = writeln!(decls, "                1 -> throw ValidationError(tmp)");
        let _ = writeln!(
            decls,
            "                2 -> throw IllegalArgumentException(tmp)"
        );
        let _ = writeln!(decls, "                3 -> \"1x\".toInt().toString()");
        let _ = writeln!(decls, "                4 -> throw CustomToStringError(tmp)");
        let _ = writeln!(decls, "                else -> throw CheckedLikeError(tmp)");
        let _ = writeln!(decls, "            }}");
        let _ = writeln!(decls, "        }} catch (e: NumberFormatException) {{");
        if rethrow_inner {
            let _ = writeln!(decls, "            log.add(\"nf-rethrow\")");
            let _ = writeln!(decls, "            throw e");
        } else {
            let _ = writeln!(decls, "            \"nf:\" + fmtEx(e)");
        }
        let _ = writeln!(decls, "        }} catch (e: IllegalArgumentException) {{");
        let _ = writeln!(decls, "            \"iae:\" + fmtEx(e)");
        let _ = writeln!(decls, "        }} finally {{");
        let _ = writeln!(decls, "            log.add(\"in2-fin\")");
        if inner_finally_throws {
            let _ = writeln!(decls, "            if (m == 5) throw DomainError(\"fin2\")");
        }
        let _ = writeln!(decls, "        }}");
        let _ = writeln!(decls, "        inner + \"/out2\"");
    }
    let _ = writeln!(decls, "    }} catch (e: RuntimeException) {{");
    let _ = writeln!(decls, "        \"outer-rt:\" + fmtEx(e)");
    let _ = writeln!(decls, "    }} catch (e: Exception) {{");
    let _ = writeln!(decls, "        \"outer-ex:\" + fmtEx(e)");
    let _ = writeln!(decls, "    }} finally {{");
    let _ = writeln!(decls, "        log.add(\"outer-fin:\" + holder.toString())");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    return outer + \"#\" + log.size.toString()");
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(main, "    println({f}({mode}))");
    let mode2 = (mode + 1 + rng.below(5)) % 6;
    let _ = writeln!(main, "    println({f}({mode2}))");
}

/// Scenario B: `return` out of `try`/`catch`/`finally`, including `finally` mutating locals read
/// before `return`, `finally` overriding pending `return` with `return`/`throw`, and `finally`
/// suppressing a pending `throw` with `return`!
fn gen_return_finally(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let f = format!("retFin{idx}");
    let override_with_return = rng.chance(35);
    let override_with_throw = !override_with_return && rng.chance(35);
    let catch_returns = rng.chance(50);
    let nested_fin = rng.chance(40);
    let use_heap = rng.chance(50);

    if use_heap {
        let _ = writeln!(decls, "fun {f}(k: Int): String {{");
        let _ = writeln!(decls, "    var s = mkTag(\"init\", k)");
        let _ = writeln!(decls, "    val b = Boxed(s)");
        let _ = writeln!(decls, "    try {{");
        let _ = writeln!(decls, "        if (k == 0) {{");
        let _ = writeln!(decls, "            s = mkTag(\"try0\", k)");
        let _ = writeln!(decls, "            return s");
        let _ = writeln!(decls, "        }}");
        let _ = writeln!(decls, "        if (k == 1) throw DomainError(\"k1\")");
        let _ = writeln!(decls, "        if (k == 2) throw CheckedLikeError(\"k2\")");
        let _ = writeln!(decls, "        s = mkTag(\"norm\", k)");
        let _ = writeln!(decls, "    }} catch (e: DomainError) {{");
        let _ = writeln!(decls, "        println(\"catch:\" + fmtEx(e))");
        if catch_returns {
            let _ = writeln!(decls, "        s = mkTag(\"cat\", k)");
            let _ = writeln!(decls, "        return s");
        } else {
            let _ = writeln!(decls, "        s = mkTag(\"cat-fall\", k)");
        }
        let _ = writeln!(decls, "    }} finally {{");
        let _ = writeln!(decls, "        println(\"fin:\" + s + \":\" + b.label)");
        let _ = writeln!(decls, "        s = mkTag(\"mut-fin\", k)");
        if nested_fin {
            let _ = writeln!(decls, "        try {{");
            let _ = writeln!(decls, "            println(\"nfin-try\")");
            let _ = writeln!(decls, "        }} finally {{");
            let _ = writeln!(decls, "            println(\"nfin-fin\")");
            let _ = writeln!(decls, "        }}");
        }
        if override_with_return {
            let _ = writeln!(
                decls,
                "        if (k == 0 || k == 2) return \"fin-override:\" + k.toString()"
            );
        } else if override_with_throw {
            let _ = writeln!(
                decls,
                "        if (k == 0 || k == 1) throw AppError(\"fin-throw:\" + k.toString())"
            );
        }
        let _ = writeln!(decls, "    }}");
        let _ = writeln!(decls, "    return \"after:\" + s");
        let _ = writeln!(decls, "}}\n");
    } else {
        let _ = writeln!(decls, "fun {f}(k: Int): Int {{");
        let _ = writeln!(decls, "    var x = k * 10 + 1");
        let _ = writeln!(decls, "    val tag = mkTag(\"i\", k)");
        let _ = writeln!(decls, "    try {{");
        let _ = writeln!(decls, "        if (k == 0) {{");
        let _ = writeln!(decls, "            x += 5");
        let _ = writeln!(decls, "            return x");
        let _ = writeln!(decls, "        }}");
        let _ = writeln!(decls, "        if (k == 1) throw ValidationError(tag)");
        let _ = writeln!(
            decls,
            "        if (k == 2) throw IllegalStateException(tag)"
        );
        let _ = writeln!(decls, "        x += 2");
        let _ = writeln!(decls, "    }} catch (e: ValidationError) {{");
        let _ = writeln!(decls, "        x += 30");
        if catch_returns {
            let _ = writeln!(decls, "        return x");
        }
        let _ = writeln!(decls, "    }} finally {{");
        let _ = writeln!(decls, "        x += 100");
        let _ = writeln!(
            decls,
            "        println(\"fin-x:\" + x.toString() + \":\" + tag)"
        );
        if override_with_return {
            let _ = writeln!(decls, "        if (k == 2) return 777");
        } else if override_with_throw {
            let _ = writeln!(
                decls,
                "        if (k == 0 || k == 2) throw DomainError(\"int-fin\")"
            );
        }
        let _ = writeln!(decls, "    }}");
        let _ = writeln!(decls, "    return x");
        let _ = writeln!(decls, "}}\n");
    }

    // Also emit a double-nested `try/finally` where both inner and outer `finally` mutate `v`
    // after `return v` and an optional inner `finally` throws/returns.
    let f2 = format!("dblRetFin{idx}");
    let inner_fin_override = rng.below(3);
    let _ = writeln!(decls, "fun {f2}(k: Int): Int {{");
    let _ = writeln!(decls, "    var v = k + 1");
    let _ = writeln!(decls, "    val s = mkTag(\"df\", k)");
    let _ = writeln!(decls, "    try {{");
    let _ = writeln!(decls, "        try {{");
    let _ = writeln!(decls, "            v += 2");
    let _ = writeln!(decls, "            if (k == 0) return v");
    let _ = writeln!(decls, "            if (k == 1) throw AppError(s)");
    let _ = writeln!(decls, "            v += 3");
    let _ = writeln!(decls, "        }} finally {{");
    let _ = writeln!(decls, "            v += 10");
    let _ = writeln!(decls, "            println(\"df-in:\" + v.toString())");
    if inner_fin_override == 1 {
        let _ = writeln!(decls, "            if (k == 1) return v + 5");
    } else if inner_fin_override == 2 {
        let _ = writeln!(
            decls,
            "            if (k == 0) throw ValidationError(\"df-in-th\")"
        );
    }
    let _ = writeln!(decls, "        }}");
    let _ = writeln!(decls, "    }} finally {{");
    let _ = writeln!(decls, "        v += 100");
    let _ = writeln!(
        decls,
        "        println(\"df-out:\" + v.toString() + \":\" + s)"
    );
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    return v");
    let _ = writeln!(decls, "}}\n");

    for k in [0, 1, 2, 3] {
        let _ = writeln!(main, "    try {{ println({f}({k})) }} catch (e: Throwable) {{ println(\"main-ret:\" + fmtEx(e)) }}");
    }
    for k in [0, 1, 2] {
        let _ = writeln!(main, "    try {{ println({f2}({k})) }} catch (e: Throwable) {{ println(\"main-df:\" + fmtEx(e)) }}");
    }
}

/// Scenario C: `break` and `continue` out of `try`/`catch`/`finally` inside loops (including
/// nested loops and `finally` overriding `break`/`continue`/`throw`!).
fn gen_loop_exits(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let f = format!("loopExit{idx}");
    let variant = rng.below(4);
    let _ = writeln!(decls, "fun {f}(): String {{");
    let _ = writeln!(decls, "    val out = mutableListOf<String>()");
    let _ = writeln!(decls, "    var i = 0");
    let _ = writeln!(decls, "    while (i < 5) {{");
    let _ = writeln!(decls, "        val cur = i");
    let _ = writeln!(decls, "        i += 1");
    let _ = writeln!(decls, "        val s = mkTag(\"L\", cur)");
    let _ = writeln!(decls, "        try {{");
    let _ = writeln!(decls, "            out.add(\"t:\" + s)");
    match variant {
        0 => {
            // `continue` and `break` from `try`, `finally` always runs
            let _ = writeln!(decls, "            if (cur == 1) continue");
            let _ = writeln!(decls, "            if (cur == 2) throw DomainError(s)");
            let _ = writeln!(decls, "            if (cur == 3) break");
            let _ = writeln!(decls, "            out.add(\"end:\" + s)");
            let _ = writeln!(decls, "        }} catch (e: DomainError) {{");
            let _ = writeln!(decls, "            out.add(\"c:\" + fmtEx(e))");
            let _ = writeln!(decls, "            continue");
            let _ = writeln!(decls, "        }} finally {{");
            let _ = writeln!(decls, "            out.add(\"f:\" + s)");
            let _ = writeln!(decls, "        }}");
        }
        1 => {
            // `finally` overrides `continue` with `break`, and swallows a `throw` with `continue`
            let _ = writeln!(decls, "            if (cur == 1) throw AppError(s)");
            let _ = writeln!(decls, "            if (cur == 2) continue");
            let _ = writeln!(decls, "            out.add(\"end:\" + s)");
            let _ = writeln!(decls, "        }} finally {{");
            let _ = writeln!(decls, "            out.add(\"f:\" + s)");
            let _ = writeln!(decls, "            if (cur == 1) continue");
            let _ = writeln!(decls, "            if (cur == 2) break");
            let _ = writeln!(decls, "        }}");
        }
        2 => {
            // `break` in inner `try` inside nested `try`/`finally` inside `for` loop
            let _ = writeln!(decls, "            for (j in 0..<3) {{");
            let _ = writeln!(decls, "                try {{");
            let _ = writeln!(decls, "                    val jt = mkTag(\"J\", j)");
            let _ = writeln!(decls, "                    if (cur == 1 && j == 1) break");
            let _ = writeln!(
                decls,
                "                    if (cur == 2 && j == 0) continue"
            );
            let _ = writeln!(decls, "                    if (cur == 3 && j == 1) return \"early:\" + jt + \":\" + out.size.toString()");
            let _ = writeln!(decls, "                    out.add(\"j:\" + jt)");
            let _ = writeln!(decls, "                }} finally {{");
            let _ = writeln!(decls, "                    out.add(\"jf:\" + j.toString())");
            let _ = writeln!(decls, "                }}");
            let _ = writeln!(decls, "            }}");
            let _ = writeln!(decls, "        }} finally {{");
            let _ = writeln!(decls, "            out.add(\"of:\" + s)");
            let _ = writeln!(decls, "        }}");
        }
        _ => {
            // `break` overridden by `throw` in `finally`, caught outside loop
            let _ = writeln!(decls, "            if (cur == 1) continue");
            let _ = writeln!(decls, "            if (cur == 2) break");
            let _ = writeln!(decls, "            out.add(\"ok:\" + s)");
            let _ = writeln!(decls, "        }} finally {{");
            let _ = writeln!(decls, "            out.add(\"f:\" + s)");
            let _ = writeln!(
                decls,
                "            if (cur == 2) throw IllegalArgumentException(\"break-to-throw\")"
            );
            let _ = writeln!(decls, "        }}");
        }
    }
    let _ = writeln!(decls, "        out.add(\"after:\" + s)");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    var res = \"\"");
    let _ = writeln!(decls, "    for (x in out) res = res + x + \",\"");
    let _ = writeln!(decls, "    return res");
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(
        main,
        "    try {{ println({f}()) }} catch (e: Throwable) {{ println(\"loop-caught:\" + fmtEx(e)) }}"
    );
}

/// Scenario D: runtime errors (div0, list OOB, string OOB, class cast, null cast, number format,
/// empty first(), concurrent modification) with both bound and unused catch parameters, checking
/// hierarchy matching and verifying user subclasses never match runtime records.
fn gen_runtime_errors(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let f = format!("rtErr{idx}");
    let kind = rng.below(8);
    let unused_binding = rng.chance(40);
    let catch_parent = rng.chance(35);

    let _ = writeln!(decls, "fun {f}(): String {{");
    let _ = writeln!(
        decls,
        "    val live = mutableListOf(mkTag(\"live\", {idx}))"
    );
    let _ = writeln!(decls, "    return try {{");
    match kind {
        0 => {
            let _ = writeln!(decls, "        val n = 10 / zero()");
            let _ = writeln!(decls, "        n.toString()");
        }
        1 => {
            let _ = writeln!(decls, "        val xs = listOf(\"a\", \"b\")");
            let _ = writeln!(decls, "        xs[5]");
        }
        2 => {
            let _ = writeln!(decls, "        val s = mkTag(\"ab\", {idx})");
            let _ = writeln!(decls, "        s[99].toString()");
        }
        3 => {
            let _ = writeln!(decls, "        val x = idAny(\"hello\")");
            let _ = writeln!(decls, "        (x as Int).toString()");
        }
        4 => {
            let _ = writeln!(decls, "        val x = idAny(null)");
            let _ = writeln!(decls, "        x as String");
        }
        5 => {
            let _ = writeln!(decls, "        \"1x\".toInt().toString()");
        }
        6 => {
            let _ = writeln!(decls, "        emptyList<Int>().first().toString()");
        }
        _ => {
            let _ = writeln!(decls, "        val ms = mutableListOf(1, 2, 3)");
            let _ = writeln!(decls, "        for (v in ms) {{");
            let _ = writeln!(decls, "            if (v == 1) ms.add(4)");
            let _ = writeln!(decls, "        }}");
            let _ = writeln!(decls, "        \"none\"");
        }
    }
    // User subclass MUST NEVER match a runtime error record (D4).
    let _ = writeln!(decls, "    }} catch (u: ValidationError) {{");
    let _ = writeln!(decls, "        \"WRONG-USER\"");
    // For null cast, ClassCastException MUST NOT match; NullPointerException MUST match.
    if kind == 4 {
        let _ = writeln!(decls, "    }} catch (c: ClassCastException) {{");
        let _ = writeln!(decls, "        \"WRONG-CCE\"");
    }
    let catch_type = if catch_parent {
        match kind {
            5 => "IllegalArgumentException",
            _ => "RuntimeException",
        }
    } else {
        match kind {
            0 => "ArithmeticException",
            1 | 2 => "IndexOutOfBoundsException",
            3 => "ClassCastException",
            4 => "NullPointerException",
            5 => "NumberFormatException",
            6 => "NoSuchElementException",
            _ => "ConcurrentModificationException",
        }
    };
    let _ = writeln!(decls, "    }} catch (e: {catch_type}) {{");
    if unused_binding {
        let _ = writeln!(
            decls,
            "        \"unused:{catch_type}:\" + live.size.toString()"
        );
    } else {
        // For kinds whose exact JDK message wording differs (list/string OOB, CCE, NPE), print
        // the checked class predicate rather than raw JVM detail string; for exact-match kinds,
        // print `fmtEx(e)` byte-for-byte!
        match kind {
            0 | 5 | 6 | 7 => {
                let _ = writeln!(
                    decls,
                    "        \"bound:\" + fmtEx(e) + \":\" + live.size.toString()"
                );
            }
            1 | 2 => {
                let _ = writeln!(
                    decls,
                    "        \"bound-ioobe:\" + (e is IndexOutOfBoundsException).toString() + \":\" + live.size.toString()"
                );
            }
            3 => {
                let _ = writeln!(
                    decls,
                    "        \"bound-cce:\" + (e is ClassCastException).toString() + \":\" + live.size.toString()"
                );
            }
            _ => {
                let _ = writeln!(
                    decls,
                    "        \"bound-npe:\" + (e is NullPointerException).toString() + \":\" + live.size.toString()"
                );
            }
        }
    }
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "}}\n");

    // Also test unmatched inner catch + inner finally -> outer catch + rethrow/wrap of runtime error!
    let f2 = format!("rtProp{idx}");
    let rethrow_rt = rng.chance(50);
    let _ = writeln!(decls, "fun {f2}(): String {{");
    let _ = writeln!(decls, "    val b = Boxed(mkTag(\"rp\", {idx}))");
    let _ = writeln!(decls, "    return try {{");
    let _ = writeln!(decls, "        try {{");
    let _ = writeln!(decls, "            try {{");
    let _ = writeln!(decls, "                (1 / zero()).toString()");
    let _ = writeln!(
        decls,
        "            }} catch (noMatch: IllegalArgumentException) {{"
    );
    let _ = writeln!(decls, "                \"WRONG\"");
    let _ = writeln!(decls, "            }} finally {{");
    let _ = writeln!(decls, "                println(\"rp-fin:\" + b.label)");
    let _ = writeln!(decls, "            }}");
    let _ = writeln!(decls, "        }} catch (e: ArithmeticException) {{");
    if rethrow_rt {
        let _ = writeln!(decls, "            throw e");
    } else {
        let _ = writeln!(decls, "            throw AppError(\"rt-wrap\", e)");
    }
    let _ = writeln!(decls, "        }}");
    let _ = writeln!(decls, "    }} catch (outer: RuntimeException) {{");
    let _ = writeln!(decls, "        val c = outer.cause");
    let _ = writeln!(
        decls,
        "        \"rp-out:\" + fmtEx(outer) + \"|\" + (if (c != null) fmtEx(c) else \"none\")"
    );
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(main, "    println({f}())");
    let _ = writeln!(main, "    println({f2}())");
}

/// Scenario E: preconditions (`require`, `requireNotNull`, `check`, `checkNotNull`, `error`,
/// `TODO`) with `@Asserts` smart casts, lazy-message non-evaluation, and `Closeable.use` (normal,
/// body throws, close throws, both throw, nullable null/non-null, nested `use`).
fn gen_preconditions_and_use(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let f = format!("precUse{idx}");
    let fail_close = rng.chance(45);
    let body_throws = rng.chance(45);
    let nullable_null = rng.chance(25);
    let prec_kind = rng.below(7);

    let _ = writeln!(decls, "fun {f}(opt: String?): String {{");
    let _ = writeln!(decls, "    var lazyRan = 0");
    let _ = writeln!(decls, "    if (opt != null) {{");
    let _ = writeln!(
        decls,
        "        require(opt.length > 0) {{ lazyRan += 1; \"bad\" }}"
    );
    let _ = writeln!(
        decls,
        "        val nonNull = requireNotNull(opt) {{ lazyRan += 1; \"null\" }}"
    );
    let _ = writeln!(
        decls,
        "        check(nonNull.length >= 1) {{ lazyRan += 1; \"chk\" }}"
    );
    let _ = writeln!(decls, "        val c2 = checkNotNull(opt)");
    let _ = writeln!(decls, "        println(\"prec-ok:\" + opt.length.toString() + \":\" + c2.length.toString() + \":\" + lazyRan.toString())");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    val pRes: String = try {{");
    match prec_kind {
        0 => {
            let _ = writeln!(decls, "        require(false)");
        }
        1 => {
            let _ = writeln!(decls, "        require(false) {{ 42 }}");
        }
        2 => {
            let _ = writeln!(
                decls,
                "        val n: String? = null\n        requireNotNull(n)"
            );
        }
        3 => {
            let _ = writeln!(decls, "        check(false)");
        }
        4 => {
            let _ = writeln!(
                decls,
                "        val n: Int? = null\n        checkNotNull(n) {{ \"no-int\" }}"
            );
        }
        5 => {
            let _ = writeln!(decls, "        error(\"err-{idx}\")");
        }
        _ => {
            if rng.chance(50) {
                let _ = writeln!(decls, "        TODO()");
            } else {
                let _ = writeln!(decls, "        TODO(\"todo-{idx}\")");
            }
        }
    }
    let _ = writeln!(decls, "        \"unreachable\"");
    let _ = writeln!(decls, "    }} catch (e: Throwable) {{");
    let _ = writeln!(decls, "        fmtEx(e)");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    val uRes: String = try {{");
    if nullable_null {
        let _ = writeln!(decls, "        val r: TrackedRes? = null");
        if body_throws {
            let _ = writeln!(decls, "        r.use {{ throw DomainError(\"null-use\") }}");
        } else {
            let _ = writeln!(
                decls,
                "        r.use {{ if (it == null) \"null-ok\" else it.name }}"
            );
        }
    } else {
        let _ = writeln!(
            decls,
            "        TrackedRes(mkTag(\"r\", {idx}), {fail_close}).use {{ res ->"
        );
        let _ = writeln!(decls, "            println(\"in-use:\" + res.name)");
        if body_throws {
            let _ = writeln!(decls, "            throw ValidationError(\"body-{idx}\")");
        } else {
            let _ = writeln!(decls, "            \"used:\" + res.name");
        }
        let _ = writeln!(decls, "        }}");
    }
    let _ = writeln!(decls, "    }} catch (e: Throwable) {{");
    let _ = writeln!(decls, "        \"use-ex:\" + fmtEx(e)");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "    return pRes + \"|\" + uRes");
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(main, "    println({f}(\"hello\"))");
}

/// Scenario F: cross-frame unwinding with Elvis `?: throw`, `try` inside argument position, and
/// heap values in caller/mid/leaf frames.
fn gen_cross_frame(rng: &mut Rng, decls: &mut String, main: &mut String, idx: usize) {
    let leaf = format!("leaf{idx}");
    let mid = format!("mid{idx}");
    let top = format!("top{idx}");
    let leaf_raise = emit_raise_stmt(rng, &format!("leaf-{idx}"), "    ", false);
    let mid_catches = rng.chance(35);

    let _ = writeln!(decls, "fun {leaf}(s: String, flag: Boolean): String {{");
    let _ = writeln!(decls, "    val b = Boxed(s + \"!\")");
    let _ = writeln!(decls, "    val opt: String? = if (flag) b.label else null");
    let _ = writeln!(decls, "    if (flag) {{");
    let _ = write!(decls, "    {leaf_raise}");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(
        decls,
        "    return opt ?: throw DomainError(\"elvis-{idx}\")"
    );
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(decls, "fun {mid}(s: String, flag: Boolean): String {{");
    let _ = writeln!(decls, "    val xs = mutableListOf(s, mkTag(\"m\", {idx}))");
    let _ = writeln!(decls, "    return try {{");
    let _ = writeln!(
        decls,
        "        {leaf}(xs[0], flag) + \":\" + xs.size.toString()"
    );
    if mid_catches {
        let _ = writeln!(decls, "    }} catch (e: DomainError) {{");
        let _ = writeln!(decls, "        \"mid-caught:\" + fmtEx(e)");
    }
    let _ = writeln!(decls, "    }} finally {{");
    let _ = writeln!(decls, "        println(\"mid-fin:\" + xs[1])");
    let _ = writeln!(decls, "    }}");
    let _ = writeln!(decls, "}}\n");

    let _ = writeln!(
        decls,
        "fun {top}(a: String, b: String): String = a + \"+\" + b\n"
    );

    let flag = rng.chance(50);
    let _ = writeln!(
        main,
        "    println({top}(try {{ {mid}(mkTag(\"c\", {idx}), {flag}) }} catch (e: Throwable) {{ \"top-c:\" + fmtEx(e) }}, try {{ \"ok-{idx}\" }} finally {{ println(\"arg-fin-{idx}\") }}))"
    );
}

fn generate_program(seed: u64) -> GeneratedProgram {
    let mut rng = Rng::new(seed);
    let mut decls = String::new();
    let mut main_body = String::new();

    // Every seed combines a mix of scenarios so every construct interacts with every other.
    let scenarios = 3 + rng.below(3); // 3..5 scenario groups per seed
    for i in 0..scenarios {
        match rng.below(5) {
            0 => gen_nested_hierarchy(&mut rng, &mut decls, &mut main_body, i),
            1 => gen_return_finally(&mut rng, &mut decls, &mut main_body, i),
            2 => gen_loop_exits(&mut rng, &mut decls, &mut main_body, i),
            3 => gen_runtime_errors(&mut rng, &mut decls, &mut main_body, i),
            _ => {
                if rng.chance(55) {
                    gen_preconditions_and_use(&mut rng, &mut decls, &mut main_body, i);
                } else {
                    gen_cross_frame(&mut rng, &mut decls, &mut main_body, i);
                }
            }
        }
    }

    // ~25% of seeds end with an uncaught exception escaping `main` (verifying uncaught reporting,
    // location line, zero leaks on full unwind, and byte-for-byte `<Class>: <message>` against
    // Kotlin 2.1.10).
    let outcome = if seed.is_multiple_of(4) {
        let tag = format!("uncaught-{seed}");
        let _ = writeln!(
            main_body,
            "    val liveAtEnd = mutableListOf(Boxed(mkTag(\"end\", {seed})))"
        );
        let _ = writeln!(
            main_body,
            "    println(\"before-uncaught:\" + liveAtEnd.size.toString())"
        );
        let (stmt, expected, exact) = match rng.below(12) {
            0 => (
                format!("    throw ValidationError(\"{tag}\")\n"),
                format!("ValidationError: {tag}"),
                true,
            ),
            1 => (
                format!("    throw CustomToStringError(\"{tag}\")\n"),
                format!("Custom({tag})"),
                true,
            ),
            2 => (
                "    println(1 / zero())\n".to_string(),
                "ArithmeticException: / by zero".to_string(),
                true,
            ),
            3 => (
                "    println(\"1x\".toInt())\n".to_string(),
                "NumberFormatException: For input string: \"1x\"".to_string(),
                true,
            ),
            4 => (
                "    println(emptyList<Int>().first())\n".to_string(),
                "NoSuchElementException: List is empty.".to_string(),
                true,
            ),
            5 => (
                "    require(false)\n".to_string(),
                "IllegalArgumentException: Failed requirement.".to_string(),
                true,
            ),
            6 => (
                "    check(false)\n".to_string(),
                "IllegalStateException: Check failed.".to_string(),
                true,
            ),
            7 => (
                format!("    error(\"{tag}\")\n"),
                format!("IllegalStateException: {tag}"),
                true,
            ),
            8 => (
                "    TODO()\n".to_string(),
                "NotImplementedError: An operation is not implemented.".to_string(),
                true,
            ),
            9 => (
                format!(
                    "    TrackedRes(\"u{seed}\", true).use {{ throw DomainError(\"{tag}\") }}\n"
                ),
                format!("DomainError: {tag}"),
                true,
            ),
            10 => (
                format!(
                    "    try {{ throw AppError(\"ignored\") }} finally {{ throw CheckedLikeError(\"{tag}\") }}\n"
                ),
                format!("CheckedLikeError: {tag}"),
                true,
            ),
            _ => (
                "    println(listOf(1)[9])\n".to_string(),
                "IndexOutOfBoundsException".to_string(),
                false,
            ),
        };
        main_body.push_str(&stmt);
        Outcome::Uncaught { expected, exact }
    } else {
        Outcome::Ok
    };

    // Keep unused pick helper referenced if needed.
    let _ = rng.pick(&[0]);

    GeneratedProgram {
        decls,
        main_body,
        outcome,
    }
}

fn prism_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_prism"))
}

fn unique_temp_dir(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "prism-exception-programs-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_prism(file: &Path, dir: &Path, cache: &Path, naive: bool) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(prism_binary());
    cmd.args(["run", "--check-allocations"])
        .arg(file)
        .current_dir(dir)
        .env("PRISM_CACHE_DIR", cache);
    if naive {
        cmd.env("PRISM_COUNTS", "naive");
    }
    let output = cmd.output().expect("prism run executes");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn check_seed(seed: u64, root: &Path, cache: &Path) -> Result<(), String> {
    let program = generate_program(seed);
    let source = program.prism_source();
    let directory = root.join(format!("seed-{seed}"));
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
                None
            }
        }
        Outcome::Uncaught { expected, exact } => {
            let default_first = default_err.lines().next().unwrap_or("");
            let naive_first = naive_err.lines().next().unwrap_or("");
            let matches_expected = |first: &str| {
                if *exact {
                    first == expected
                } else {
                    first.starts_with(expected)
                }
            };
            if default_code != Some(101) {
                Some(format!("expected status 101, got {:?}", default_code))
            } else if naive_code != Some(101) {
                Some(format!("expected naive status 101, got {:?}", naive_code))
            } else if default_out != naive_out {
                Some("pre-raise stdout differs between default and naive".to_string())
            } else if default_first != naive_first {
                Some(format!(
                    "stderr `<Class>: <message>` differs between default (`{default_first}`) and naive (`{naive_first}`)"
                ))
            } else if !matches_expected(default_first) {
                Some(format!(
                    "expected stderr first line `{expected}` (exact={exact}), got `{default_first}`"
                ))
            } else if !matches_expected(naive_first) {
                Some(format!(
                    "expected naive stderr first line `{expected}` (exact={exact}), got `{naive_first}`"
                ))
            } else if default_err.contains("allocation check")
                || naive_err.contains("allocation check")
                || default_err.contains("leak")
                || naive_err.contains("leak")
            {
                Some("allocation check error reported on unwind".to_string())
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
            "seed {seed}: {problem}\n  default stderr:\n{}\n  naive stderr:\n{}\n  program: {}",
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
                let cache = root.join(format!("cache-{worker}"));
                loop {
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        break;
                    }
                    let Some(seed) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let is_uncaught = seed.is_multiple_of(4);
                    let result = check_seed(seed, &root, &cache);
                    let mut tally = tally.lock().unwrap();
                    tally.0 += 1;
                    if is_uncaught {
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
        "exception programs: exported {} Prism + Kotlin programs to {}",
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
            println!("exception programs: seeds from {} for {} s", first, seconds);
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
/// and `PRISM_COUNTS=naive` modes, verifying zero leaks/double-frees and identical output &
/// `<Class>: <message>` reports. Under `PRISM_EXCEPTIONS_KOTLIN=<dir>`, exports standalone Prism
/// and Kotlin 2.1.10 sources for offline differential verification.
#[test]
fn exception_programs_match_reference() {
    if let Ok(dir) = std::env::var("PRISM_EXCEPTIONS_KOTLIN") {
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
    let (checked, uncaught, failures) = check_seeds(seeds, deadline);
    println!(
        "exception programs: {} programs checked ({} ok, {} uncaught)",
        checked,
        checked - uncaught,
        uncaught
    );
    assert!(
        failures.is_empty(),
        "{} of {} exception programs failed:\n{}",
        failures.len(),
        checked,
        failures.join("\n\n")
    );
}

/// Long fuzz sweep: `PRISM_FUZZ_SECONDS=200 cargo test --release -p prism-cli --test exception_programs -- --ignored --nocapture`.
#[test]
#[ignore = "fuzz run: pass --ignored --nocapture (defaults to PRISM_FUZZ_SECONDS=200)"]
fn fuzz_exception_programs() {
    let (seeds, deadline) = seeds_and_deadline(0, Some(200));
    let (checked, uncaught, failures) = check_seeds(seeds, deadline);
    println!(
        "exception programs fuzz: {} programs checked ({} ok, {} uncaught)",
        checked,
        checked - uncaught,
        uncaught
    );
    assert!(
        failures.is_empty(),
        "{} of {} exception programs failed:\n{}",
        failures.len(),
        checked,
        failures.join("\n\n")
    );
}

/// Reproduces a single seed: `PRISM_FUZZ_ONE_EXCEPTION=<seed>`.
#[test]
fn one_exception_program() {
    let Some(seed) = std::env::var("PRISM_FUZZ_ONE_EXCEPTION")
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

/// Task 6.2: verifies exhaustive error injection (`--inject-error=1..=count`) across every
/// function entry of a program exercising `try` bodies, runtime-error materialization inside
/// `catch` (`materializeRuntimeError`), `finally` cleanup, and `Closeable.use`, in both default
/// and `PRISM_COUNTS=naive` modes under `--check-allocations`.
#[test]
fn error_injection_inside_try_catch_finally_and_materialize() {
    let source = r#"import /prism/collections/list_of
import /prism/core
import /prism/core/exceptions
import /prism/core/preconditions

class Handle(val label: String) : Closeable {
    override fun close() {
        val note = "close:" + label
        println(note)
    }
}

fun touch(tag: String): String = tag + "!"

fun readBad(xs: List<Int>): Int {
    val label = touch("read")
    return xs[9] + label.length
}

fun handleCatch(msg: String?): String {
    val xs = listOf(1, 2, 3)
    return touch("caught:" + (msg ?: "none") + ":" + xs.size.toString())
}

fun runCleanup(tag: String): String {
    val xs = listOf("a", "b")
    return touch("fin:" + tag + ":" + xs.size.toString())
}

fun main() {
    val kept = listOf("outer", "value")
    val out = try {
        val inner = touch("try")
        val h = Handle(inner)
        h.use { r ->
            val v = readBad(listOf(10, 20))
            r.label + v.toString()
        }
    } catch (e: IndexOutOfBoundsException) {
        handleCatch(e.message)
    } catch (e: RuntimeException) {
        println("caught-injected: " + (e.message ?: "none"))
        touch("recovered")
    } finally {
        println(runCleanup(kept[0]))
    }
    println(out)
}
"#;

    let root = unique_temp_dir("inject");
    let cache = root.join("cache");
    let file = root.join("main.prism");
    fs::write(&file, source).unwrap();

    let count_out = Command::new(prism_binary())
        .args(["run", "--check-allocations", "--inject-error=count"])
        .arg(&file)
        .current_dir(&root)
        .env("PRISM_CACHE_DIR", &cache)
        .output()
        .expect("prism run --inject-error=count executes");
    let count_stderr = String::from_utf8_lossy(&count_out.stderr);
    assert_eq!(
        count_out.status.code(),
        Some(0),
        "baseline failed: {count_stderr}"
    );
    let count: u64 = count_stderr
        .lines()
        .rev()
        .find_map(|line| {
            line.strip_prefix("inject: ")?
                .strip_suffix(" function entries")?
                .parse::<u64>()
                .ok()
        })
        .unwrap_or_else(|| panic!("missing inject count in stderr:\n{count_stderr}"));
    assert!(
        count >= 25,
        "expected >= 25 entries across try/catch/materialize/finally/use, got {count}"
    );

    let mut caught_in_try = 0usize;
    let mut escaped_uncaught = 0usize;
    for naive in [false, true] {
        for entry in 1..=count {
            let mut cmd = Command::new(prism_binary());
            cmd.args([
                "run",
                "--check-allocations",
                &format!("--inject-error={entry}"),
            ])
            .arg(&file)
            .current_dir(&root)
            .env("PRISM_CACHE_DIR", &cache);
            if naive {
                cmd.env("PRISM_COUNTS", "naive");
            }
            let output = cmd.output().expect("prism run --inject-error executes");
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let mode = if naive { "naive" } else { "default" };
            assert!(
                matches!(output.status.code(), Some(0 | 101)),
                "entry {entry}/{count} ({mode}): unexpected status {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status.code()
            );
            assert!(
                !stderr.contains("allocation check:")
                    && !stderr.contains("internal error")
                    && !stderr.contains("double free")
                    && !stderr.contains("invalid free"),
                "entry {entry}/{count} ({mode}): memory or runtime failure\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            if !naive {
                if stdout.contains("caught-injected: injected error") {
                    caught_in_try += 1;
                }
                if output.status.code() == Some(101)
                    && stderr.starts_with("RuntimeException: injected error")
                {
                    escaped_uncaught += 1;
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&root);
    assert!(
        caught_in_try >= 3,
        "expected injections inside try body to be caught by catch (RuntimeException), got {caught_in_try}"
    );
    assert!(
        escaped_uncaught >= 3,
        "expected injections inside catch/materialize/finally to unwind cleanly to main, got {escaped_uncaught}"
    );
    println!(
        "exception injection: {count} entries x 2 count modes passed ({caught_in_try} caught in try, {escaped_uncaught} unwound uncaught)"
    );
}
