#!/usr/bin/env python3
"""Single-getter-array watcher gate: `watch(() => [...], ...)` must be multi-source.

Vue compares a single getter's return value by reference, so a getter
returning a fresh array fires on every scheduler run — including when only
an intermediate object was replaced with equal leaves (e.g.
`settings.value = {...settings.value, ...patch}` on an unrelated prefs
save). Multi-source `watch([() => a, () => b], ...)` compares element-wise
with `Object.is` and fires only on real value changes.

Flagged shape: `watch(` + optional whitespace (incl. newlines) + `() =>` +
optional whitespace + `[`. This deliberately also matches `deep: true`
single-getter arrays (conversion there is a semantic no-op, but the shape
is still the tell, and exemptions name it).

Exemptions (file-level, with reason — a 4th shape in these files would be
missed; say so in the commit if you touch them):
- src/composables/useAutoSkillbookWatch.ts: deep:true mixed-object
  watcher; multi-source conversion is a verified no-op.
- src/composables/useAbilityBuildStats.ts: object-element watcher where
  replacement always co-fires; unreachable delta.
- src/components/Character/BuildPlanner/AbilityFamilyOption.vue:
  element-identity change implies re-run; idempotent consumer.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"

# re.DOTALL so `watch(` + newline + `() => [` matches.
SHAPE = re.compile(r"watch\(\s*\(\)\s*=>\s*\[")

EXEMPT = {
    "src/composables/useAutoSkillbookWatch.ts",
    "src/composables/useAbilityBuildStats.ts",
    "src/components/Character/BuildPlanner/AbilityFamilyOption.vue",
}


def scan_file(path: Path) -> list[int]:
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return []
    lines = []
    for m in SHAPE.finditer(text):
        lineno = text.count("\n", 0, m.start()) + 1
        lines.append(lineno)
    return lines


def check() -> int:
    failures = 0
    for path in sorted(SRC.rglob("*")):
        if path.suffix not in (".vue", ".ts"):
            continue
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        hits = scan_file(path)
        if not hits:
            continue
        if rel in EXEMPT:
            continue
        for ln in hits:
            print(
                f"{rel}:{ln}: single-getter-array watch; use multi-source watch([() => ...])"
            )
            failures += 1
    return 1 if failures else 0


def self_test() -> int:
    cases = [
        ("watch(() => [a, b], cb)", True),
        ("watch(\n  () => [a, b],\n  cb,\n)", True),
        ("watch(  ()  =>  [a], cb)", True),
        ("watch([() => a, () => b], cb)", False),
        ("watch(someRef, cb)", False),
        ("watch(() => foo.bar, cb)", False),
        ("computed(() => [a, b])", False),
        ("watch(() => ({ a }), cb)", False),
    ]
    bad = 0
    for text, expected in cases:
        got = bool(SHAPE.search(text))
        if got != expected:
            print(f"self-test FAIL: {text!r} -> {got}, want {expected}")
            bad += 1
    # Exempt files really exist and really contain the shape (else the
    # exemption is stale and hides nothing — or hides a removed file).
    for rel in EXEMPT:
        p = ROOT / rel
        if not p.exists():
            print(f"self-test FAIL: exempt file gone: {rel}")
            bad += 1
            continue
        if not scan_file(p):
            print(f"self-test FAIL: exempt file no longer matches: {rel}")
            bad += 1
    # Live tree must be clean (the gate's own invariant).
    live = []
    for path in sorted(SRC.rglob("*")):
        if path.suffix not in (".vue", ".ts"):
            continue
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel in EXEMPT:
            continue
        if scan_file(path):
            live.append(rel)
    if live:
        print(f"self-test FAIL: live hits outside exemptions: {live}")
        bad += 1
    print("self-test OK" if not bad else f"self-test {bad} failures")
    return 1 if bad else 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    return check()


if __name__ == "__main__":
    sys.exit(main())
