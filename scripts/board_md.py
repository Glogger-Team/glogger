#!/usr/bin/env python3
"""Shared fence-aware board-sync marker scanner for the board tooling scripts.

Used by board-sync.py (`marker_offsets` → block replacement/insertion) and
board-hygiene.py (`snapshot_block_text` → live snapshot age check). Board
content parsing (headings, tables, frontier, rows) lives in one place,
`tools/herdr-board/parse.js`, consumed through `scripts/board_model.py` —
this module only locates the `<!-- board-sync:start -->` /
`<!-- board-sync:end -->` marker lines:

- markers inside fenced code blocks (``` / ~~~, CommonMark 3-space indent)
  or 4+ space indented code lines are ignored;
- closing fences require the same char at least as many times with no
  trailing text (nested/info-string fences handled);
- offsets are returned in the ORIGINAL text coordinate space (a leading UTF-8
  BOM is counted, so callers can slice the raw text directly);
- ValueError for duplicated, nested, misordered or unbalanced markers, or an
  unclosed code fence in a file that has markers.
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


def marker_offsets(
    text: str, start_marker: str, end_marker: str
) -> tuple[int, int] | None:
    """Offsets (in `text` coordinates) of the single real START/END marker pair.

    Returns None when no real marker line exists (even if an unclosed code
    fence exists elsewhere). Raises ValueError when markers exist but are
    broken, or when a fence is unclosed in a file that carries markers.
    """
    raw = str(text or "")
    shift = 1 if raw.startswith("\ufeff") else 0
    src = raw[shift:]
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
    start_at = starts[0][0] + starts[0][1] + shift
    end_at = ends[0][0] + ends[0][1] + shift
    if end_at <= start_at:
        raise ValueError(
            "board-sync end marker precedes start marker; fix them by hand"
        )
    return start_at, end_at


def snapshot_block_text(text: str, start_marker: str, end_marker: str) -> str | None:
    """The real START..END block text (inclusive), or None when absent.

    Raises ValueError when markers are broken (see marker_offsets).
    """
    raw = str(text or "")
    try:
        offsets = marker_offsets(raw, start_marker, end_marker)
    except ValueError:
        if start_marker not in raw and end_marker not in raw:
            return None
        raise
    if offsets is None:
        return None
    start_at, end_at = offsets
    return raw[start_at : end_at + len(end_marker)]


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        checks.append((name, ok))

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
    bom_board = "\ufeff# B\n\n" + start + "\nreal\n" + end + "\n\n## Tail\nkeep\n"
    bom_offsets = marker_offsets(bom_board, start, end)
    check(
        "BOM counted in offsets",
        bom_offsets is not None
        and bom_board[bom_offsets[0] : bom_offsets[0] + len(start)] == start,
    )
    bom_block = snapshot_block_text(bom_board, start, end)
    check(
        "BOM snapshot block slices raw text",
        bom_block == f"{start}\nreal\n{end}",
    )
    for name, bad in (
        ("duplicate markers raise", f"{start}\n1\n{end}\n\n{start}\n2\n{end}\n"),
        ("end-only marker raises", f"x\n{end}\n"),
        ("misordered markers raise", f"{end}\n{start}\n"),
        ("unclosed fence with markers raises", f"{start}\n```md\nx\n"),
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
    no_marker_unclosed = "```md\nplain text\n"
    try:
        marker_offsets(no_marker_unclosed, start, end)
        check("unclosed fence without markers still raises in marker_offsets", False)
    except ValueError:
        check("unclosed fence without markers still raises in marker_offsets", True)
    check(
        "snapshot_block_text treats markerless unclosed fence as absent",
        snapshot_block_text(no_marker_unclosed, start, end) is None,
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
