"""Task 1.5 of kotlin-collections: the fixture cases touched by the flag day, by conversion.

usage: python3 count.py <fixtures dir>
A case is a directory under <fixtures>/<spec>/ holding .prism files (hot-reload cases are a
directory of directories; every .prism below the case directory counts).
"""
import collections
import os
import re
import sys

root = sys.argv[1]
names_list = re.compile(r"\bList<|\blistOf\b|\bmutableStateListOf\b|\bSnapshotStateList\b|\bvararg\b")
list_only = re.compile(r"\bList<|\blistOf\b|\bmutableStateListOf\b|\bSnapshotStateList\b")
old_forms = re.compile(
    r"&mut\s+\w+\)|for\s*\(\s*\w+\s+in\s+&mut|&\w+\[|\.insert\(|\.removeLast\(|consuming\s+fun|\(&\w+\)\s*->|\.reverse\(\)|\.clone\(\)"
)
ownership_codes = {"E4017", "E5001", "E5003", "E5004", "E5005", "E5006", "E4018", "E4037", "E5007", "E4028"}

cases = []
for spec in sorted(os.listdir(root)):
    spec_dir = os.path.join(root, spec)
    if not os.path.isdir(spec_dir):
        continue
    for case in sorted(os.listdir(spec_dir)):
        case_dir = os.path.join(spec_dir, case)
        if not os.path.isdir(case_dir):
            continue
        sources, snaps = [], []
        for dp, _, fn in os.walk(case_dir):
            for f in fn:
                p = os.path.join(dp, f)
                if f.endswith(".prism") or ".prism.v" in f:
                    sources.append(open(p, encoding="utf-8", errors="replace").read())
                elif f.endswith(".snap"):
                    snaps.append((f, open(p, encoding="utf-8", errors="replace").read()))
        cases.append((spec, case, "\n".join(sources), snaps))

touched = []
by_spec = collections.Counter()
codes = collections.Counter()
kinds = collections.defaultdict(list)
dumps = collections.Counter()
for spec, case, src, snaps in cases:
    if not names_list.search(src):
        continue
    touched.append((spec, case))
    by_spec[spec] += 1
    expect = re.search(r"(?m)^// expect:\s*(.*)$", src)
    expected = expect.group(1).split() if expect else []
    case_codes = [c for c in expected if c.startswith("E")]
    for c in case_codes:
        codes[c] += 1
    for name, text in snaps:
        if name.endswith(("typed-tree.snap", "mir.snap", "layout.snap")) and re.search(r"\bList\b|list", text):
            dumps[name] += 1
    structs = set(re.findall(r"\bstruct\s+(\w+)", src))
    enums = set(re.findall(r"\benum\s+(\w+)", src))
    elements = set(re.findall(r"\bList<\s*([\w.]+)", src))
    if elements & structs:
        kind = "struct to class (or E4048 where the struct is the point)"
    elif elements & enums:
        kind = "enum element (E4048 until enum classes)"
    elif re.search(r"\bList<\s*\(", src):
        kind = "function element (E4048)"
    elif set(case_codes) & ownership_codes:
        kind = "accepted program (an ownership error about a list)"
    elif old_forms.search(src) and list_only.search(src):
        kind = "rewritten in Kotlin's form"
    elif not list_only.search(src):
        kind = "vararg only (D12)"
    else:
        kind = "unchanged source (types and dumps only)"
    kinds[kind].append(f"{spec}/{case}")

print("cases naming List, listOf, a state list or vararg:", len(touched))
print("  without the vararg-only ones:", len(touched) - len(kinds["vararg only (D12)"]))
print("  expecting errors:", sum(1 for s, c, src, _ in cases if (s, c) in set(touched) and re.search(r"(?m)^// expect:\s*E", src)))
print("by spec:", dict(by_spec.most_common()))
print("by code:", dict(codes.most_common()))
print("dumps showing lists:", dict(dumps), "total", sum(dumps.values()))
for kind in sorted(kinds):
    print(f"{len(kinds[kind]):4}  {kind}")
if os.environ.get("LIST"):
    for kind in sorted(kinds):
        print("==", kind)
        for c in kinds[kind]:
            print("  ", c)
