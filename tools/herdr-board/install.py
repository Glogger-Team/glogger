#!/usr/bin/env python3
"""Install the glogger herdr-app mods tracked in tools/herdr-board into herdr-app.

Tracked sources:
  mods/glogger-board/{main.js,mod.json}   board column / overlay (`glogger-board`)
  mods/agent-board-personal/{main.js,mod.json}  agent kanban (`agent-board-personal`)
  parse.js                                one canonical parser copied into both mods
  layouts/glogger.json                    the personal glogger layout (opt-in)
  keys-fragment.json                      ctrl-shift-g board-toggle binding (opt-in)

Usage:
  python tools/herdr-board/install.py              # sync mods + parse.js
  python tools/herdr-board/install.py --layout     # also install layout if absent
  python tools/herdr-board/install.py --force-layout
  python tools/herdr-board/install.py --keys       # add missing key bindings
  python tools/herdr-board/install.py --check      # report drift, write nothing
  python tools/herdr-board/install.py --dry-run    # preview mod writes (add --layout/--keys to preview those too)
  python tools/herdr-board/install.py --self-test

Mods run from ~/.config/herdr-app/mods/<name>/; `herdr-app check <dir>` validates
them. Keys/layout edits are opt-in because herdr-app rewrites those files.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MODS = ("glogger-board", "agent-board-personal")
MOD_FILES = ("main.js", "mod.json")
SHARED_FILES = ("parse.js",)


def default_config() -> Path:
    env = os.environ.get("HERDR_APP_HOME")
    if env:
        return Path(env)
    return Path.home() / ".config" / "herdr-app"


def source_bytes(mod: str, name: str) -> bytes:
    if name in SHARED_FILES:
        return (ROOT / name).read_bytes()
    return (ROOT / "mods" / mod / name).read_bytes()


def target_path(config: Path, mod: str, name: str) -> Path:
    return config / "mods" / mod / name


def sync_mods(
    config: Path, dry_run: bool = False, check: bool = False
) -> tuple[list[str], list[str]]:
    """Return (updated, unchanged) lists of labels; with check=True, drift."""
    changed: list[str] = []
    same: list[str] = []
    for mod in MODS:
        for name in (*MOD_FILES, *SHARED_FILES):
            wanted = source_bytes(mod, name)
            target = target_path(config, mod, name)
            current = target.read_bytes() if target.is_file() else None
            label = f"mods/{mod}/{name}"
            if current == wanted:
                same.append(label)
                continue
            changed.append(label)
            if check:
                continue
            if dry_run:
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            with open(target, "wb") as handle:
                handle.write(wanted)
    return changed, same


def install_layout(
    config: Path, force: bool, check: bool, dry_run: bool = False
) -> tuple[list[str], bool]:
    source = ROOT / "layouts" / "glogger.json"
    target = config / "layouts" / "glogger.json"
    wanted = source.read_bytes()
    current = target.read_bytes() if target.is_file() else None
    if current == wanted:
        return ["layouts/glogger.json (unchanged)"], False
    if current is not None and not force:
        if check:
            return ["layouts/glogger.json (differs; use --force-layout)"], False
        return [
            "layouts/glogger.json (skipped: exists; --force-layout overwrites)"
        ], False
    action = "would overwrite" if current is not None else "would install"
    if check:
        return [f"layouts/glogger.json (drift: {action})"], True
    if dry_run:
        return [f"layouts/glogger.json ({action})"], True
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(wanted)
    return ["layouts/glogger.json (installed)"], True


def merge_keys(
    existing: dict[str, object], fragment: dict[str, object]
) -> tuple[dict[str, object], list[str]]:
    notes: list[str] = []
    merged = dict(existing)
    for section, bindings in fragment.items():
        if not isinstance(bindings, dict):
            continue
        if section in merged and not isinstance(merged[section], dict):
            notes.append(f"keys.json {section}: not an object; skipped")
            continue
        current = merged.get(section)
        current_dict = dict(current) if isinstance(current, dict) else {}
        for key, command in bindings.items():
            if key not in current_dict:
                current_dict[key] = command
                notes.append(f"keys.json {section}.{key}: added")
            elif current_dict[key] != command:
                notes.append(
                    f"keys.json {section}.{key}: kept existing ({current_dict[key]!r})"
                )
        merged[section] = current_dict
    return merged, notes


def install_keys(
    config: Path, check: bool, dry_run: bool = False
) -> tuple[list[str], bool]:
    fragment = json.loads((ROOT / "keys-fragment.json").read_text(encoding="utf-8"))
    target = config / "keys.json"
    if not target.exists():
        return [
            (
                "keys.json (missing; open herdr-app once to create defaults, "
                "then re-run --keys)"
            )
        ], False
    try:
        existing = json.loads(target.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        return [f"keys.json (unreadable: {exc})"], False
    if not isinstance(existing, dict):
        return ["keys.json (not a JSON object; skipped)"], False
    merged, notes = merge_keys(existing, fragment)
    if not notes:
        return ["keys.json (already has the board binding)"], False
    if merged == existing:
        return notes, False
    if check:
        return [f"{note} (would change)" for note in notes], True
    if dry_run:
        return [f"{note} (would write)" for note in notes], True
    target.parent.mkdir(parents=True, exist_ok=True)
    with open(target, "w", encoding="utf-8", newline="\n") as handle:
        json.dump(merged, handle, indent=2)
        handle.write("\n")
    return notes, True


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, condition: bool) -> None:
        checks.append((name, condition))

    with tempfile.TemporaryDirectory() as tmp:
        config = Path(tmp) / "herdr-app"
        changed, same = sync_mods(config)
        check("first sync writes all files", len(changed) == 6 and not same)
        for mod in MODS:
            for name in (*MOD_FILES, *SHARED_FILES):
                check(f"{mod}/{name} exists", target_path(config, mod, name).is_file())
        for mod in MODS:
            check(
                f"{mod} parse.js matches canonical",
                target_path(config, mod, "parse.js").read_bytes()
                == (ROOT / "parse.js").read_bytes(),
            )
        changed, same = sync_mods(config)
        check("second sync is a no-op", not changed and len(same) == 6)
        target_path(config, MODS[0], "main.js").write_text("drift", encoding="utf-8")
        drift, _ = sync_mods(config, check=True)
        check(
            "check reports drift without writing", drift == [f"mods/{MODS[0]}/main.js"]
        )
        check(
            "check left drifted file alone",
            target_path(config, MODS[0], "main.js").read_text(encoding="utf-8")
            == "drift",
        )

        layout_notes, layout_changed = install_layout(config, force=False, check=False)
        check(
            "layout installs when missing",
            "(installed)" in layout_notes[0] and layout_changed,
        )
        layouts = config / "layouts"
        layouts.joinpath("glogger.json").write_text("{}", encoding="utf-8")
        notes, changed_flag = install_layout(config, force=False, check=False)
        check("existing layout is not overwritten", "skipped" in notes[0])
        check("skipped layout is not drift", not changed_flag)
        check(
            "skipped layout content untouched",
            layouts.joinpath("glogger.json").read_text(encoding="utf-8") == "{}",
        )
        notes, changed_flag = install_layout(config, force=True, check=False)
        check(
            "force layout overwrites",
            "(installed)" in notes[0] and changed_flag,
        )
        check(
            "forced layout matches source bytes",
            layouts.joinpath("glogger.json").read_bytes()
            == (ROOT / "layouts" / "glogger.json").read_bytes(),
        )

        keys = config / "keys.json"
        keys.write_text(
            json.dumps(
                {
                    "global": {"ctrl-shift-b": "layout.toggle:sidebar"},
                    "terminal": {"ctrl-b": "run"},
                }
            ),
            encoding="utf-8",
        )
        notes, changed_flag = install_keys(config, check=False)
        saved = json.loads(keys.read_text(encoding="utf-8"))
        check(
            "keys merge adds binding", any("added" in n for n in notes) and changed_flag
        )
        check(
            "keys merge keeps existing binding",
            saved["global"].get("ctrl-shift-b") == "layout.toggle:sidebar",
        )
        check(
            "keys merge preserves unrelated sections",
            saved.get("terminal") == {"ctrl-b": "run"},
        )
        check(
            "keys merge sets board binding",
            saved["global"].get("ctrl-shift-g") == "layout.toggle:board",
        )
        notes, changed_flag = install_keys(config, check=False)
        check(
            "second keys run is a no-op",
            any("already" in n for n in notes) and not changed_flag,
        )

    with tempfile.TemporaryDirectory() as tmp:
        config = Path(tmp) / "herdr-app"
        config.mkdir(parents=True)
        keys = config / "keys.json"
        notes, changed_flag = install_keys(config, check=False)
        check(
            "missing keys.json is left alone with a note",
            any("missing" in n for n in notes)
            and not changed_flag
            and not keys.exists(),
        )
        original_keys = json.dumps(
            {"global": {"ctrl-shift-b": "layout.toggle:sidebar"}}
        )
        keys.write_text(original_keys, encoding="utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(
                [
                    "--config",
                    str(config),
                    "--dry-run",
                    "--layout",
                    "--keys",
                ]
            )
        check(
            "CLI --dry-run leaves layout and keys alone",
            rc == 0
            and not (config / "layouts" / "glogger.json").exists()
            and keys.read_text(encoding="utf-8") == original_keys,
        )
        check("CLI --dry-run writes no mods", not (config / "mods").exists())
        check(
            "CLI --dry-run summary says would change",
            "herdr-board: 8 would change, 0 mod files up to date" in out.getvalue(),
        )

        sync_mods(config)
        keys.write_text(json.dumps({"global": {}}), encoding="utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--config", str(config), "--check", "--keys"])
        check("--check --keys missing binding exits 1", rc == 1)
        check(
            "--check --keys summary counts key drift",
            "herdr-board: 1 drifted, 6 mod files up to date" in out.getvalue(),
        )
        check(
            "--check --keys leaves keys.json alone",
            json.loads(keys.read_text(encoding="utf-8")) == {"global": {}},
        )

        keys.write_text(
            json.dumps({"global": {"ctrl-shift-g": "some.other.action"}}),
            encoding="utf-8",
        )
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--config", str(config), "--check", "--keys"])
        check("--check --keys conflicting binding exits 0", rc == 0)
        check(
            "conflicting binding is not reported as would change",
            "(would change)" not in out.getvalue(),
        )
        notes, changed_flag = install_keys(config, check=True)
        check(
            "conflicting binding emits kept-existing note",
            any("kept existing" in n for n in notes)
            and not changed_flag
            and all("(would change)" not in n for n in notes),
        )

        mod_path = target_path(config, MODS[0], "main.js")
        original_mod = mod_path.read_bytes()
        mod_path.write_text("drift", encoding="utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--config", str(config), "--check"])
        check(
            "--check exits 1 on mod drift",
            rc == 1
            and "herdr-board: 1 drifted, 5 mod files up to date" in out.getvalue()
            and mod_path.read_text(encoding="utf-8") == "drift",
        )
        mod_path.write_bytes(original_mod)

        keys.write_text("{not json", encoding="utf-8")
        notes, changed_flag = install_keys(config, check=False)
        check(
            "unreadable keys.json is reported, not raised",
            any("unreadable" in n for n in notes)
            and not changed_flag
            and keys.read_text(encoding="utf-8") == "{not json",
        )
        keys.write_text("[1, 2]", encoding="utf-8")
        notes, changed_flag = install_keys(config, check=False)
        check(
            "non-object keys.json is reported, not raised",
            any("not a JSON object" in n for n in notes)
            and not changed_flag
            and keys.read_text(encoding="utf-8") == "[1, 2]",
        )
        keys.write_text(json.dumps({"global": None}), encoding="utf-8")
        notes, changed_flag = install_keys(config, check=False)
        check(
            "non-object keys section is skipped, not overwritten",
            any("global: not an object; skipped" in n for n in notes)
            and not changed_flag
            and json.loads(keys.read_text(encoding="utf-8")) == {"global": None},
        )
        keys.unlink()
        keys.mkdir()
        notes, changed_flag = install_keys(config, check=False)
        check(
            "unreadable keys.json path (directory) is reported, not raised",
            any("unreadable" in n for n in notes) and not changed_flag,
        )
        keys.rmdir()
        layouts_dir = config / "layouts"
        layouts_dir.mkdir(parents=True, exist_ok=True)
        layouts_dir.joinpath("glogger.json").write_text("{}", encoding="utf-8")
        notes, changed_flag = install_layout(
            config, force=False, check=True, dry_run=False
        )
        check(
            "check of differing layout without force is not drift",
            "differs" in notes[0] and not changed_flag,
        )
        notes, changed_flag = install_layout(
            config, force=True, check=True, dry_run=False
        )
        check(
            "check --force-layout reports overwrite drift",
            "drift: would overwrite" in notes[0] and changed_flag,
        )
        check(
            "check --force-layout leaves layout untouched",
            layouts_dir.joinpath("glogger.json").read_text(encoding="utf-8") == "{}",
        )
        layouts_dir.joinpath("glogger.json").unlink()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--config", str(config), "--check", "--layout"])
        check(
            "--check --layout missing layout exits 1 without writing",
            rc == 1
            and not layouts_dir.joinpath("glogger.json").exists()
            and "drifted" in out.getvalue(),
        )

    with tempfile.TemporaryDirectory() as tmp:
        config = Path(tmp) / "herdr-app"
        config.mkdir(parents=True)
        (config / "keys.json").write_text(
            json.dumps({"global": {"ctrl-shift-b": "layout.toggle:sidebar"}}),
            encoding="utf-8",
        )
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--config", str(config), "--layout", "--keys"])
        check(
            "normal mode summary says changed with total",
            rc == 0
            and "herdr-board: 8 changed, 0 mod files up to date" in out.getvalue(),
        )

    saved_env = os.environ.get("HERDR_APP_HOME")
    try:
        override = str(Path(tempfile.gettempdir()) / "herdr-home-test")
        os.environ["HERDR_APP_HOME"] = override
        check(
            "HERDR_APP_HOME overrides default_config",
            default_config() == Path(override),
        )
    finally:
        if saved_env is None:
            os.environ.pop("HERDR_APP_HOME", None)
        else:
            os.environ["HERDR_APP_HOME"] = saved_env

    passed = sum(1 for _, ok in checks if ok)
    for name, ok in checks:
        if not ok:
            print(f"self-test FAIL: {name}")
    print(f"herdr-board install self-test: {passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", default=None, help="herdr-app config dir")
    parser.add_argument("--layout", action="store_true")
    parser.add_argument("--force-layout", action="store_true")
    parser.add_argument("--keys", action="store_true")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    config = Path(args.config) if args.config else default_config()
    changed, same = sync_mods(config, dry_run=args.dry_run, check=args.check)
    notes: list[str] = []
    extra_changes = 0
    if args.layout or args.force_layout:
        layout_notes, layout_changed = install_layout(
            config, args.force_layout, args.check, args.dry_run
        )
        notes.extend(layout_notes)
        extra_changes += 1 if layout_changed else 0
    if args.keys:
        key_notes, keys_changed = install_keys(config, args.check, args.dry_run)
        notes.extend(key_notes)
        extra_changes += 1 if keys_changed else 0
    for label in changed:
        print(
            f"{'drift' if args.check else 'write' if not args.dry_run else 'would write'}: {label}"
        )
    for note in notes:
        print(note)
    total_changes = len(changed) + extra_changes
    if args.check:
        verb = "drifted"
    elif args.dry_run:
        verb = "would change"
    else:
        verb = "changed"
    print(
        f"herdr-board: {total_changes} {verb}, {len(same)} mod files up to date "
        f"(config {config})"
    )
    if args.check and total_changes:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
