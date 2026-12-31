#!/usr/bin/env python3
"""Shared markdown structure helpers for the board tooling scripts.

One fence-aware scanner used by board-hygiene.py and board-sync.py:
- `fence_mask`: which lines sit inside ``` / ~~~ fenced code blocks (CommonMark
  indentation: 4+ spaces is an indented code line, not a fence; a closing fence
  is the same char repeated at least as many times with no trailing text).
- `iter_headings`: ATX headings outside fences (BOM-safe).
- `first_h1`: first `# ...` heading outside fences.
- `section_body`: lines of one `## Heading` section (stops at the next `## `
  outside fences, keeps ### subheadings and fenced content).
- `marker_offsets`: offsets of a single real START/END marker line pair outside
  fences/indented code; raises ValueError on duplicates, nesting, ordering
  errors, unbalanced markers, or an unclosed code fence.
- `snapshot_block_text`: the text between real START..END marker lines.

No markdown *content* parsing here — that lives in one place,
`tools/herdr-board/parse.js`, consumed via `scripts/board_model.py`.
"""

from __future__ import annotations

import sys


def _indent_cols(line: str) -> int:
    cols = 0
    for ch in line:
        if ch == " ":
            cols += 1
        elif ch == "\t":
            cols += 4
        else:
            break
    return cols


def clean_text(text: str) -> str:
    """Drop a leading UTF-8 BOM so heading/marker scans see the real first line."""
    return str(text or "").removeprefix("\ufeff")


def fence_mask(text: str) -> list[bool]:
    """True for each line that is a fence delimiter or inside a fenced block."""
    lines = clean_text(text).splitlines(keepends=True)
    mask: list[bool] = []
    fence = ""
    for line in lines:
        stripped = line.strip()
        indent = _indent_cols(line)
        if fence:
            if indent <= 3:
                run = len(stripped) - len(stripped.lstrip(fence[0]))
                if run >= len(fence) and not stripped[run:].strip():
                    fence = ""
            mask.append(True)
        elif indent <= 3 and stripped.startswith(("```", "~~~")):
            ch = stripped[0]
            fence = ch * (len(stripped) - len(stripped.lstrip(ch)))
            mask.append(True)
        else:
            mask.append(False)
    return mask


def iter_headings(text: str) -> list[tuple[int, int, str]]:
    """(line index, level, text) for ATX headings outside fenced code."""
    src = clean_text(text)
    lines = src.splitlines()
    mask = fence_mask(src)
    heads: list[tuple[int, int, str]] = []
    for idx, line in enumerate(lines):
        if mask[idx]:
            continue
        hashes = 0
        while hashes < len(line) and line[hashes] == "#":
            hashes += 1
        if 1 <= hashes <= 6 and hashes < len(line) and line[hashes] == " ":
            heads.append((idx, hashes, line[hashes + 1 :].strip()))
    return heads


def first_h1(text: str) -> str | None:
    """Text of the first `# ...` heading outside fences (None when absent)."""
    src = clean_text(text)
    for _idx, level, body in iter_headings(src):
        if level == 1:
            return body
    return None


def section_body(text: str, heading: str) -> str | None:
    """Body lines of the `## <heading>` section (exact heading text), or None.

    Stops at the next `## ` heading outside fences; ### subsections and fenced
    blocks inside the section are kept. Heading comparison is case-insensitive
    and ignores surrounding whitespace.
    """
    src = clean_text(text)
    lines = src.splitlines(keepends=True)
    want = heading.strip().casefold()
    start = None
    for idx, level, body in iter_headings(src):
        if level != 2:
            continue
        if start is None:
            if body.strip().casefold() == want:
                start = idx + 1
        else:
            return "".join(lines[start:idx]).strip()
    if start is None:
        return None
    return "".join(lines[start:]).strip()


def marker_offsets(
    text: str, start_marker: str, end_marker: str
) -> tuple[int, int] | None:
    """Offsets of the single real START/END marker line pair, or None if absent.

    Markers inside fenced code blocks or 4+ space indented code lines are
    ignored. Raise ValueError for duplicated, nested, misordered, or unbalanced
    markers, or an unclosed code fence, in the real text.
    """
    src = clean_text(text)
    lines = src.splitlines(keepends=True)
    starts: list[tuple[int, int]] = []
    ends: list[tuple[int, int]] = []
    offset = 0
    fence = ""
    for line in lines:
        stripped = line.strip()
        indent = _indent_cols(line)
        if fence:
            if indent <= 3:
                run = len(stripped) - len(stripped.lstrip(fence[0]))
                if run >= len(fence) and not stripped[run:].strip():
                    fence = ""
        elif indent <= 3 and stripped.startswith(("```", "~~~")):
            ch = stripped[0]
            fence = ch * (len(stripped) - len(stripped.lstrip(ch)))
        elif indent <= 3:
            if stripped == start_marker:
                starts.append((offset, line.find(start_marker)))
            elif stripped == end_marker:
                ends.append((offset, line.find(end_marker)))
        offset += len(line)
    if fence:
        raise ValueError("unclosed code fence; close the fence by hand")
    if not starts and not ends:
        return None
    if len(starts) != 1 or len(ends) != 1:
        raise ValueError(
            "board-sync markers are duplicated, nested, or unbalanced; fix them by hand"
        )
    start_at = starts[0][0] + starts[0][1]
    end_at = ends[0][0] + ends[0][1]
    if end_at <= start_at:
        raise ValueError(
            "board-sync end marker precedes start marker; fix them by hand"
        )
    return start_at, end_at


def snapshot_block_text(text: str, start_marker: str, end_marker: str) -> str | None:
    """The real START..END block text (inclusive), or None when absent.

    Raises ValueError when the markers are broken (see marker_offsets).
    """
    src = clean_text(text)
    offsets = marker_offsets(text, start_marker, end_marker)
    if offsets is None:
        return None
    start_at, end_at = offsets
    return src[start_at : end_at + len(end_marker)]


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        checks.append((name, ok))

    sample = (
        "\ufeff# Title\n\n"
        "## 2026-01-02 work\n\n"
        "| A | B |\n|---|---|\n| 1 | 2 |\n\n"
        "```md\n## 2026-01-03 fake\n```\n\n"
        "### Sub\nkept inside section\n\n"
        "## Next action\nGo.\n"
    )
    check("BOM stripped first h1", first_h1(sample) == "Title")
    heads = iter_headings(sample)
    check(
        "fenced heading ignored",
        [h[2] for h in heads] == ["Title", "2026-01-02 work", "Sub", "Next action"],
    )
    body = section_body(sample, "2026-01-02 work")
    check(
        "section body keeps fenced + subsection, stops at next h2",
        body is not None
        and "## 2026-01-03 fake" in body
        and "### Sub" in body
        and "Go." not in body,
    )
    check(
        "section lookup is case-insensitive",
        section_body(sample, "next ACTION") == "Go.",
    )
    check("missing section returns None", section_body(sample, "nope") is None)

    start, end = "<!-- s:start -->", "<!-- s:end -->"
    fenced_markers = (
        "# B\n\n```md\n"
        + start
        + "\nx\n"
        + end
        + "\n```\n\n"
        + start
        + "\nreal\n"
        + end
        + "\n"
    )
    offsets = marker_offsets(fenced_markers, start, end)
    check(
        "fenced markers ignored, real pair found",
        offsets is not None
        and fenced_markers[offsets[0] : offsets[0] + len(start)] == start,
    )
    fenced_block = snapshot_block_text(fenced_markers, start, end)
    check(
        "snapshot block returns real block",
        fenced_block is not None and "real" in fenced_block and "x" not in fenced_block,
    )
    indented = "    " + start + "\n    example\n    " + end + "\n"
    check("indented code markers ignored", marker_offsets(indented, start, end) is None)
    check(
        "no markers returns None",
        snapshot_block_text("just text\n", start, end) is None,
    )
    for name, bad in (
        ("duplicate markers raise", f"{start}\n1\n{end}\n\n{start}\n2\n{end}\n"),
        ("end-only marker raises", f"x\n{end}\n"),
        ("misordered markers raise", f"{end}\n{start}\n"),
        ("unclosed fence raises", f"```md\n{start}\nx\n"),
    ):
        try:
            marker_offsets(bad, start, end)
            check(name, False)
        except ValueError:
            check(name, True)
    nested = "````md\n```md\n" + start + "\ninner\n" + end + "\n```\n````\n"
    check("nested fence markers ignored", marker_offsets(nested, start, end) is None)
    info_fence = "```md\n" + start + "\nintro\n```js\ncode\n" + end + "\n```\n"
    check(
        "info-string fence line does not close fence",
        marker_offsets(info_fence, start, end) is None,
    )

    passed = sum(1 for _, ok in checks if ok)
    for name, ok in checks:
        if not ok:
            print(f"self-test FAIL: {name}")
    print(f"board-md self-test: {passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()
    print("usage: python scripts/board_md.py --self-test")
    return 2 if args else 0


if __name__ == "__main__":
    sys.exit(main())
