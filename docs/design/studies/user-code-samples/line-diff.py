#!/usr/bin/env python3
"""Line differences between the paired samples of this folder (<name>.kt and <name>.prism).

A body line is a line that is not blank, not a comment, and not a `package` or `import` line,
compared without its indentation. The differing lines of a pair are the body lines of a
line diff that are not common to both files: for each changed block, the larger of its
Kotlin and Prism line counts. The percentage is over the Kotlin body lines.

Each alignment below is a spelling of Kotlin that today's Prism writes differently. The
table shows the percentage as written, with each alignment alone, and with all of them:
what the pair would measure if Prism accepted those spellings.

Usage: python3 line-diff.py [--show <name>]
"""
import difflib
import re
import sys
from pathlib import Path

HERE = Path(__file__).parent
WIDTH = 100
KEYWORD = "compose "


def body(path):
    lines = []
    for raw in path.read_text().splitlines():
        line = raw.strip()
        if not line or line.startswith("//") or line.startswith(("package ", "import ")):
            continue
        lines.append(line)
    return lines


def parameters(text):
    """Splits a parameter list at its top-level commas."""
    parts, depth, start = [], 0, 0
    for index, char in enumerate(text):
        if char in "(<{":
            depth += 1
        elif char in ")}" or (char == ">" and text[index - 1] != "-"):
            depth -= 1
        elif char == "," and depth == 0:
            parts.append(text[start:index].strip())
            start = index + 1
    return parts + [text[start:].strip()]


def broken(signature):
    """A one-line signature laid out one parameter per line, as `prism fmt` breaks it."""
    head, rest = signature.split("(", 1)
    inside, tail = rest.rsplit(")", 1)
    return [head + "("] + [p + "," for p in parameters(inside)] + [")" + tail]


# Each alignment rewrites both sides to one neutral spelling.
def composable(kotlin, prism):
    """`@Composable` on its own line against the `compose` keyword. A top-level signature
    that the longer keyword pushes past the line width is broken on both sides, so that the
    reflow counts with its cause and not on its own."""
    out, annotated = [], False
    for line in kotlin:
        if line == "@Composable":
            annotated = True
            continue
        if annotated and line.endswith(") {") and len(KEYWORD + line) > WIDTH:
            out += broken(line)
        else:
            out.append(line)
        annotated = False
    prism = [re.sub(r"^((?:private |internal |public )?)compose fun ", r"\1fun ", p) for p in prism]
    return out, prism


def boolean(kotlin, prism):
    return [re.sub(r"\bBoolean\b", "Bool", k) for k in kotlin], prism


def number_types(kotlin, prism):
    def neutral(line):
        line = re.sub(r"(\d)f\b", r"\1.0", line)
        line = re.sub(r"(\d)L\b", r"\1", line)
        line = re.sub(r"\bLong\b", "Int", line)
        return line.replace("nextLong", "nextInt")
    return [neutral(k) for k in kotlin], prism


def increment(kotlin, prism):
    kotlin = [re.sub(r"\b(\w+)\+\+(?=\s*(\}|$))", r"\1 += 1", k) for k in kotlin]
    out = []
    for line in prism:
        match = re.fullmatch(r"(\w+) \+= 1", line)
        if match and out and re.search(r"\(%s[,)]" % match.group(1), out[-1]):
            name = match.group(1)
            out[-1] = re.sub(r"\(%s([,)])" % name, r"(%s++\1" % name, out[-1], count=1)
            continue
        out.append(line)
    return kotlin, out


def const(kotlin, prism):
    return [k.replace("const val", "val") for k in kotlin], prism


ALIGNMENTS = {
    "@Composable": composable,
    "Boolean": boolean,
    "Float, Long": number_types,
    "++": increment,
    "const": const,
}


def differing(kotlin, prism):
    matcher = difflib.SequenceMatcher(None, kotlin, prism, autojunk=False)
    blocks = [op for op in matcher.get_opcodes() if op[0] != "equal"]
    return sum(max(i2 - i1, j2 - j1) for _, i1, i2, j1, j2 in blocks), blocks


def measure(name, alignments):
    kotlin, prism = body(HERE / f"{name}.kt"), body(HERE / f"{name}.prism")
    total = len(kotlin)
    for alignment in alignments:
        kotlin, prism = ALIGNMENTS[alignment](kotlin, prism)
    count, blocks = differing(kotlin, prism)
    return count, total, kotlin, prism, blocks


def main():
    names = sorted(p.stem for p in HERE.glob("*.kt"))
    if len(sys.argv) == 3 and sys.argv[1] == "--show":
        _, _, kotlin, prism, blocks = measure(sys.argv[2], list(ALIGNMENTS))
        for _, i1, i2, j1, j2 in blocks:
            print("\n".join(["- " + k for k in kotlin[i1:i2]] + ["+ " + p for p in prism[j1:j2]]))
            print()
        return
    columns = ["as written"] + [f"with {a}" for a in ALIGNMENTS] + ["with all"]
    print("| pair | Kotlin body lines | " + " | ".join(columns) + " |")
    print("|---|---|" + "---|" * len(columns))
    sums = [0] * len(columns)
    lines = 0
    for name in names:
        runs = [[]] + [[a] for a in ALIGNMENTS] + [list(ALIGNMENTS)]
        cells = []
        for index, alignments in enumerate(runs):
            count, total, *_ = measure(name, alignments)
            sums[index] += count
            cells.append(f"{count} ({100 * count / total:.1f}%)")
        lines += total
        print(f"| {name} | {total} | " + " | ".join(cells) + " |")
    cells = [f"{count} ({100 * count / lines:.1f}%)" for count in sums]
    print(f"| all | {lines} | " + " | ".join(cells) + " |")


if __name__ == "__main__":
    main()
