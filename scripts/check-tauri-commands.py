#!/usr/bin/env python3
"""Gate: every `#[tauri::command]` fn is registered in `generate_handler!`.

Scans `src-tauri/src/**/*.rs` for command definitions and cross-checks them
against the registration list in `src-tauri/src/lib.rs`. A command that is
defined but never registered is dead (frontend `invoke()` would fail at
runtime), so it is reported as a finding.

Pre-existing drift (slice-5 review): the eight `price_helper_commands`
commands below were never registered on `main`; they are allowlisted here
with their pre-existing status cited. Any *new* unregistered command fires.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src-tauri" / "src"
LIB_RS = SRC / "lib.rs"

ATTR_RE = re.compile(r"#\[tauri::command\b")
FN_RE = re.compile(r"(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z_]\w*)")
# Entries in generate_handler![...] are comma-separated paths, possibly with
# `::` prefixes and `//` line comments (stripped first).
HANDLER_OPEN = "generate_handler!["
IDENT_RE = re.compile(r"^[A-Za-z_]\w*$")

# Pre-existing unregistered commands (slice-5 review, 2026-11): never wired
# into generate_handler! on main; allowlisted so the gate stays green while
# the eight remain dormant. A 9th unregistered command must still fire.
ALLOWLISTED_UNREGISTERED = frozenset(
    {
        "create_price_helper_quote",
        "get_price_helper_quotes",
        "get_price_helper_quote",
        "update_price_helper_quote",
        "delete_price_helper_quote",
        "add_price_helper_entry",
        "update_price_helper_entry",
        "remove_price_helper_entry",
    }
)


def fail(msg: str) -> int:
    print(f"tauri-commands: FAIL: {msg}", file=sys.stderr)
    return 2


def collect_defined() -> list[tuple[Path, int, str]]:
    """Return (path, lineno, name) for every `#[tauri::command]` fn."""
    out: list[tuple[Path, int, str]] = []
    for path in sorted(SRC.rglob("*.rs")):
        lines = path.read_text(encoding="utf-8").splitlines()
        i = 0
        n = len(lines)
        while i < n:
            if ATTR_RE.search(lines[i]):
                # The fn may sit below doc comments or extra attributes:
                # skip blank/attribute/doc/comment lines (bounded) and
                # require the fn on the landing line.
                j = i + 1
                while j < n and j < i + 9:
                    s = lines[j].strip()
                    if not s or s.startswith(("#[", "///", "//!", "//")):
                        j += 1
                        continue
                    break
                if j < n:
                    m = FN_RE.search(lines[j])
                    if m:
                        out.append((path, j + 1, m.group(1)))
                        i = j
            i += 1
    return out


def collect_registered() -> set[str] | None:
    """Return the set of command names in generate_handler![...]."""
    if not LIB_RS.is_file():
        return None
    text = LIB_RS.read_text(encoding="utf-8")
    # Strip line comments first (string-aware): a comment like
    # `// Slots [0, capacity)` must not unbalance the bracket depth.
    cleaned_chars: list[str] = []
    in_string = False
    escape = False
    k = 0
    while k < len(text):
        c = text[k]
        if in_string:
            cleaned_chars.append(c)
            if escape:
                escape = False
            elif c == "\\":
                escape = True
            elif c == '"':
                in_string = False
        elif c == '"':
            in_string = True
            cleaned_chars.append(c)
        elif c == "/" and k + 1 < len(text) and text[k + 1] == "/":
            while k < len(text) and text[k] != "\n":
                k += 1
            continue
        else:
            cleaned_chars.append(c)
        k += 1
    text = "".join(cleaned_chars)
    start = text.find(HANDLER_OPEN)
    if start < 0:
        return None
    bracket = text.find("[", start)
    if bracket < 0:
        return None
    depth = 0
    end = -1
    for k in range(bracket, len(text)):
        c = text[k]
        if c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                end = k
                break
    if end < 0:
        return None
    inner = text[bracket + 1 : end]
    # Line comments were already stripped (string-aware) before the
    # bracket scan above; entries split on commas from here.
    names: set[str] = set()
    for entry in inner.split(","):
        entry = entry.strip()
        if not entry:
            continue
        # Drop any trailing macro/args just in case.
        name = entry.split("::")[-1].strip()
        if IDENT_RE.match(name):
            names.add(name)
    return names


KINDS_BLOCK_RE = re.compile(r"backfill_kinds!\((.*?)\);", re.DOTALL)
KIND_FULL_RE = re.compile(r'\(\s*(\w+)\s*,\s*(\w+)\s*,\s*"([^"]+)"\s*\)')
KIND_TUPLE_RE = re.compile(r"\(\s*\w+\s*,\s*\w+\s*,")
CANONICAL_KEY_RE = re.compile(r"^[a-z0-9-]+$")
COMPLETION_EMIT = 'ah.emit("startup-backfills-complete", !failed).ok()'
# Domains legitimately owned by BackfillKind steps. A new kind with its own
# wiring must be added here deliberately; pinned entries that shadow a real
# non-kind consumer are rejected so the collision check cannot be re-vacuated.
KIND_OWNED_DOMAINS = {"combat_wisdom", "roulette", "arena", "words_of_power"}
# Component-only kind whose allowlist entry is its own wiring, not a foreign
# consumer; any new component-only kind must be added here deliberately.
SELF_WIRED_COMPONENT_KINDS = {"words_of_power"}
# Non-kind consumer names that exist today. A BackfillKind must never reuse
# one even if its author edits the ownership pins below.
RESERVED_NON_KIND_DOMAINS = {
    "poems",
    "deaths",
    "harvest_almanac",
    "garden_almanac",
    "hoplology",
    "milking",
    "report_stats",
    "skills",
    "attributes",
    "active_skills",
    "weather",
    "combat",
    "mount",
    "area",
    "inventory",
    "recipes",
    "equipment",
    "favor",
    "currencies",
    "effects",
    "storage",
    "vendor",
    "player_messages",
    "warden_report",
    "currency_estimate",
}


def strip_line_comments(text: str) -> str:
    """Remove // and /* */ comments while preserving quoted content."""
    cleaned: list[str] = []
    quote: str | None = None
    escape = False
    i = 0
    while i < len(text):
        char = text[i]
        if quote:
            cleaned.append(char)
            if escape:
                escape = False
            elif char == "\\":
                escape = True
            elif char == quote:
                quote = None
        elif char == "'":
            if "'" in text[i + 1 :].split("\n", 1)[0]:
                quote = char
            cleaned.append(char)
        elif char in ('"', "`"):
            quote = char
            cleaned.append(char)
        elif char == "/" and i + 1 < len(text) and text[i + 1] == "/":
            while i < len(text) and text[i] != "\n":
                i += 1
            continue
        elif char == "/" and i + 1 < len(text) and text[i + 1] == "*":
            i += 2
            while i + 1 < len(text) and not (text[i] == "*" and text[i + 1] == "/"):
                if text[i] == "\n":
                    cleaned.append("\n")
                i += 1
            i += 2
            continue
        else:
            cleaned.append(char)
        i += 1
    return "".join(cleaned)


def step_arm_region(lib: str, variant: str) -> str:
    """Return the dispatch arm text for a kind that calls finish_backfill_step."""
    for match in re.finditer(rf"BackfillKind::{variant}\s*=>", lib):
        start = match.start()
        next_arm = lib.find("BackfillKind::", start + len(match.group(0)))
        end = next_arm if next_arm >= 0 else start + 900
        region = lib[start:end]
        if "finish_backfill_step(" in region:
            return region
    return ""


def function_region(text: str, marker: str) -> str:
    """Return the brace-balanced body of a function starting at marker."""
    start = text.find(marker)
    if start < 0:
        return ""
    brace = text.find("{", start)
    if brace < 0:
        return ""
    depth = 0
    for i in range(brace, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return text[brace : i + 1]
    return text[brace:]


def backfill_kinds() -> list[tuple[str, str, str]]:
    """Return (module, variant, key) tuples, failing closed on bad syntax."""
    source = strip_line_comments(
        (SRC / "db" / "backfill_cursors.rs").read_text(encoding="utf-8")
    )
    block = KINDS_BLOCK_RE.search(source)
    if not block:
        return []
    body = block.group(1)
    triples = KIND_FULL_RE.findall(body)
    if not triples or len(triples) != len(KIND_TUPLE_RE.findall(body)):
        return []
    if any(not CANONICAL_KEY_RE.match(key) for _, _, key in triples):
        return []
    return triples


def backfill_domains() -> list[str]:
    return [key.replace("-", "_") for _, _, key in backfill_kinds()]


def component_has_live_listener(texts: list[str], alias: str) -> bool:
    """Require includes('<alias>') followed by a reload call in its branch."""
    for text in texts:
        lines = text.splitlines()
        for i, line in enumerate(lines):
            if (
                f"includes('{alias}')" not in line
                and f'includes("{alias}")' not in line
            ):
                continue
            head = "\n".join(lines[max(0, i - 12) : i])
            tail = "\n".join(lines[i : i + 9])
            if "game-state-updated" in head and re.search(
                r"\b(load|fetch|reload)\w*\s*\(", tail
            ):
                return True
    return False


def check_backfill_wiring() -> list[str]:
    """Pin the deferred-backfill IPC trigger and per-domain event payloads."""
    lib = strip_line_comments(LIB_RS.read_text(encoding="utf-8"))
    store = strip_line_comments(
        (ROOT / "src" / "stores" / "startupStore.ts").read_text(encoding="utf-8")
    )
    gamestate = strip_line_comments(
        (ROOT / "src" / "stores" / "gameStateStore.ts").read_text(encoding="utf-8")
    )
    poems = strip_line_comments(
        (SRC / "db" / "poem_commands.rs").read_text(encoding="utf-8")
    )
    component_texts = [
        strip_line_comments(path.read_text(encoding="utf-8"))
        for path in (ROOT / "src" / "components").rglob("*.vue")
    ]
    out: list[str] = []
    if 'invoke("run_startup_backfills")' not in store:
        out.append("startupStore.ts: missing invoke('run_startup_backfills')")
    if 'listen<boolean>("startup-backfills-complete"' not in store:
        out.append("startupStore.ts: missing startup-backfills-complete listener")
    if "run_startup_backfills" not in lib:
        out.append("lib.rs: run_startup_backfills command missing")
    for marker, label in (
        ('phase.value = "ready"', "ready"),
        ("Game data failed to load:", "game-data-failure"),
    ):
        if marker not in store:
            out.append(f"startupStore.ts: {label} path marker missing")
        elif "startBackfills();" not in store.split(marker, 1)[1][:400]:
            out.append(
                f"startupStore.ts: {label} path does not invoke startBackfills()"
            )
    # Event domains are derived from the same key table the chain uses; the
    # emit and failure accounting live in one helper so a new arm cannot
    # skip either contract.
    if "let domain = kind.key().replace('-', \"_\")" not in lib:
        out.append("lib.rs: chain must derive event domain from BackfillKind::key()")
    emit_needle = 'ah.emit("game-state-updated", vec![domain]).ok()'
    if emit_needle not in lib or "fn finish_backfill_step(" not in lib:
        out.append("lib.rs: chain must centralize step results in finish_backfill_step")
    if not re.search(r"for\s+&kind\s+in\s+BackfillKind::ALL\s*\{", lib):
        out.append("lib.rs: chain must iterate BackfillKind::ALL")
    if 'listen("character-death"' not in store:
        out.append(
            "startupStore.ts: character-death listener missing (deaths allowlist dependency)"
        )
    domains = backfill_domains()
    if not domains:
        out.append(
            "backfill_cursors.rs: cannot derive canonical domains from backfill_kinds!"
        )
    step_calls = lib.count("finish_backfill_step(") - lib.count(
        "fn finish_backfill_step("
    )
    if step_calls < len(domains):
        out.append(
            f"lib.rs: only {step_calls} finish_backfill_step calls for {len(domains)} backfill kinds"
        )
    unpinned = set(domains) - KIND_OWNED_DOMAINS
    if unpinned:
        out.append(f"KIND_OWNED_DOMAINS missing backfill domains: {sorted(unpinned)}")
    for module, variant, _ in backfill_kinds():
        own_command = strip_line_comments(
            (SRC / "db" / f"{module}_commands.rs").read_text(encoding="utf-8")
        )
        if (
            f"backfill_cursors::{module}::load" not in own_command
            or f"backfill_cursors::{module}::save" not in own_command
        ):
            out.append(f"commands: `{module}` must use its generated cursor module")
        arm = step_arm_region(lib, variant)
        if (
            f"db::{module}_commands::" not in arm
            or "domain," not in arm
            or "&mut failed" not in arm
        ):
            out.append(
                f"lib.rs: `{variant}` arm must call `{module}_commands` with `domain` and `&mut failed`"
            )
    if lib.count("let domain =") != 1:
        out.append("lib.rs: domain must be derived once outside the match arms")
    allowlist_match = re.search(
        r"if\s*\(\s*!\s*\[([\s\S]*?)\]\s*\.includes\(domain\)\s*\)", gamestate
    )
    if not allowlist_match:
        out.append("gameStateStore.ts: default-arm allowlist missing")
        aliases: list[str] = []
    else:
        aliases = [
            part.strip().strip("'\"")
            for part in allowlist_match.group(1).split(",")
            if part.strip()
        ]
    for alias in aliases:
        if alias == "deaths":  # handled by the character-death event
            continue
        if not component_has_live_listener(component_texts, alias):
            out.append(
                f"src/components: no game-state-updated reload listener for `{alias}`"
            )
    refresh_region = function_region(gamestate, "function refreshDomain(")
    if not refresh_region:
        refresh_region = function_region(gamestate, "const refreshDomain =")
    listener_idx = gamestate.find("listen<string[]>('game-state-updated'")
    if listener_idx < 0:
        listener_idx = gamestate.find('listen<string[]>("game-state-updated"')
    if listener_idx >= 0:
        refresh_call = gamestate.find("refreshDomain(domain)", listener_idx)
        end = refresh_call + 100 if refresh_call >= 0 else listener_idx + 1500
        listener_region = gamestate[listener_idx:end]
    else:
        listener_region = ""
    if not refresh_region:
        out.append("gameStateStore.ts: refreshDomain function region not found")
    if not listener_region:
        out.append("gameStateStore.ts: game-state-updated listener region not found")
    case_domains = set(re.findall(r"case\s+['\"]([^'\"]+)['\"]\s*:", refresh_region))
    interceptor_domains = set(
        re.findall(r"domain\s*===\s*['\"]([^'\"]+)['\"]", listener_region)
    )
    non_kind_consumers = case_domains | interceptor_domains | set(aliases) | {"poems"}
    shadowed = (KIND_OWNED_DOMAINS - set(domains)) & non_kind_consumers
    if shadowed:
        out.append(f"KIND_OWNED_DOMAINS shadows non-kind consumers: {sorted(shadowed)}")
    foreign_reserved = non_kind_consumers - KIND_OWNED_DOMAINS
    for domain in sorted(set(domains) & case_domains):
        out.append(
            f"backfill kind domain `{domain}` must not have a refreshDomain case arm"
        )
    for domain in sorted(set(domains) & RESERVED_NON_KIND_DOMAINS):
        out.append(
            f"backfill kind domain `{domain}` reuses a reserved non-kind consumer"
        )
    for domain in sorted(set(domains) & interceptor_domains):
        if component_has_live_listener(component_texts, domain):
            out.append(
                f"backfill kind domain `{domain}` has both interceptor and component wiring"
            )
    for domain in sorted(set(domains) & KIND_OWNED_DOMAINS & non_kind_consumers):
        own_interceptor = (
            len(
                re.findall(
                    rf"domain\s*===\s*['\"]{re.escape(domain)}['\"]", listener_region
                )
            )
            == 1
        )
        own_component = (
            domain in SELF_WIRED_COMPONENT_KINDS
            and component_has_live_listener(component_texts, domain)
        )
        if not (own_interceptor or own_component):
            out.append(
                f"pinned backfill domain `{domain}` collides with a non-kind consumer"
            )
    for domain in domains:
        if domain in foreign_reserved and domain not in KIND_OWNED_DOMAINS:
            out.append(
                f"backfill kind domain `{domain}` collides with an existing non-kind consumer"
            )
        interceptor_ok = (
            len(
                re.findall(
                    rf"domain\s*===\s*['\"]{re.escape(domain)}['\"]", listener_region
                )
            )
            == 1
        )
        component_ok = domain in aliases and component_has_live_listener(
            component_texts, domain
        )
        if component_ok and domain not in SELF_WIRED_COMPONENT_KINDS:
            out.append(
                f"SELF_WIRED_COMPONENT_KINDS missing component-only domain `{domain}`"
            )
        if not (interceptor_ok or component_ok):
            out.append(
                f"gameStateStore.ts/components: no real consumer wiring for emitted domain `{domain}`"
            )
    if 'vec!["poems"]' not in poems:
        out.append("poem_commands.rs: missing poems game-state-updated emit")
    if "db::poem_commands::backfill_from_player_logs_with_emit" not in lib:
        out.append(
            "lib.rs: poem chain step must call backfill_from_player_logs_with_emit"
        )
    if COMPLETION_EMIT not in lib:
        out.append("lib.rs: missing startup-backfills-complete emit")
    return out


def self_test() -> int:
    """Prove the wiring checks fail on known-bad synthetic sources."""
    import tempfile

    global ROOT, SRC, LIB_RS
    global KIND_OWNED_DOMAINS, SELF_WIRED_COMPONENT_KINDS, RESERVED_NON_KIND_DOMAINS
    saved = (
        ROOT,
        SRC,
        LIB_RS,
        KIND_OWNED_DOMAINS,
        SELF_WIRED_COMPONENT_KINDS,
        RESERVED_NON_KIND_DOMAINS,
    )
    try:
        with tempfile.TemporaryDirectory(prefix="glogger-wiring-") as td:
            root = Path(td)

            def write(rel: str, *lines: str) -> Path:
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("\n".join(lines) + "\n", encoding="utf-8")
                return path

            write(
                "src-tauri/src/lib.rs",
                "pub fn run_startup_backfills() {}",
                "fn finish_backfill_step(result: Result<usize, String>) {",
                "    let domain = kind.key().replace('-', \"_\");",
                '    ah.emit("game-state-updated", vec![domain]).ok();',
                '    ah.emit("startup-backfills-complete", !failed).ok();',
                "}",
                "fn spawn_startup_backfills() {",
                "    for &kind in BackfillKind::ALL {",
                "        match kind {",
                "            BackfillKind::Alpha => finish_backfill_step(db::alpha_commands::run(), label, domain, &ah, &mut failed),",
                "            BackfillKind::Beta => finish_backfill_step(db::beta_commands::run(), label, domain, &ah, &mut failed),",
                "        }",
                "    }",
                "    db::poem_commands::backfill_from_player_logs_with_emit(&sm, &dbp, &ah);",
                "}",
            )
            write(
                "src-tauri/src/db/backfill_cursors.rs",
                "backfill_kinds!(",
                '    (alpha, Alpha, "alpha"),',
                '    (beta, Beta, "beta"),',
                ");",
            )
            for module in ("alpha", "beta"):
                write(
                    f"src-tauri/src/db/{module}_commands.rs",
                    f"fn run() {{ backfill_cursors::{module}::load(&conn); backfill_cursors::{module}::save(&tx); }}",
                )
            write("src-tauri/src/db/gamma_commands.rs", "fn run() {}")
            write(
                "src/stores/startupStore.ts",
                "const startBackfills = async () => {",
                '  await invoke("run_startup_backfills");',
                '  await listen<boolean>("startup-backfills-complete", (event) => log(event.payload));',
                '  await listen("character-death", () => {});',
                "};",
                'phase.value = "ready";',
                "startBackfills();",
                "error.value = `Game data failed to load: ${e}`;",
                "startBackfills();",
            )
            write(
                "src/stores/gameStateStore.ts",
                "async function refreshDomain(domain: string) {",
                "  switch (domain) {",
                "    case 'skills':",
                "      await invoke('get_game_state_skills');",
                "      break;",
                "    default:",
                "      if (!['poems', 'deaths'].includes(domain)) console.warn(domain);",
                "  }",
                "}",
                "listen<string[]>('game-state-updated', (event) => {",
                "  const domain = event.payload[0];",
                "  if (domain === 'alpha') { fetchAlpha(); continue; }",
                "  if (domain === 'beta') { fetchBeta(); continue; }",
                "  await refreshDomain(domain);",
                "});",
            )
            write(
                "src/components/DemoWidget.vue",
                '<script setup lang="ts">',
                "listen<string[]>('game-state-updated', (event) => {",
                "  if (event.payload.includes('poems')) {",
                "    loadPoems();",
                "  }",
                "});",
                "</script>",
            )
            write(
                "src-tauri/src/db/poem_commands.rs",
                'fn emit() { app.emit("game-state-updated", vec!["poems"]).ok(); }',
            )

            ROOT = root
            SRC = root / "src-tauri" / "src"
            LIB_RS = SRC / "lib.rs"
            KIND_OWNED_DOMAINS = {"alpha", "beta"}
            SELF_WIRED_COMPONENT_KINDS = set()
            RESERVED_NON_KIND_DOMAINS = {"skills"}

            baseline = check_backfill_wiring()
            if baseline:
                print(f"self-test FAIL: clean fixture: {baseline}", file=sys.stderr)
                return 1

            def mutant(
                name: str, edits: tuple[tuple[str, str, str], ...], expected: str
            ) -> str | None:
                touched: list[tuple[Path, str]] = []
                for rel, old, new in edits:
                    path = root / rel
                    text = path.read_text(encoding="utf-8")
                    if old not in text:
                        return f"{name}: fixture missing needle"
                    path.write_text(text.replace(old, new, 1), encoding="utf-8")
                    touched.append((path, text))
                found = check_backfill_wiring()
                for path, text in touched:
                    path.write_text(text, encoding="utf-8")
                if not any(expected in finding for finding in found):
                    return f"{name}: expected '{expected}', got {found}"
                return None

            cases = [
                (
                    "missing invoke",
                    (
                        (
                            "src/stores/startupStore.ts",
                            'invoke("run_startup_backfills")',
                            'invoke("nope")',
                        ),
                    ),
                    "missing invoke",
                ),
                (
                    "comment-faked macro",
                    (
                        (
                            "src-tauri/src/db/backfill_cursors.rs",
                            "backfill_kinds!(",
                            '// Example: backfill_kinds!((alpha, Alpha, "alpha"), (beta, Beta, "beta"));\nbackfill_kinds!(',
                        ),
                        (
                            "src-tauri/src/db/backfill_cursors.rs",
                            '    (beta, Beta, "beta"),',
                            '    (beta, Beta, "beta"),\n    (gamma, Gamma, "gamma"),',
                        ),
                    ),
                    "KIND_OWNED_DOMAINS missing",
                ),
                (
                    "case-arm collision",
                    (
                        (
                            "src/stores/gameStateStore.ts",
                            "    case 'skills':",
                            "    case 'alpha':\n      break;\n    case 'skills':",
                        ),
                    ),
                    "must not have a refreshDomain case arm",
                ),
                (
                    "dual wiring",
                    (
                        (
                            "src/components/DemoWidget.vue",
                            "});\n</script>",
                            "  if (event.payload.includes('alpha')) {\n    loadAlpha();\n  }\n});\n</script>",
                        ),
                        (
                            "src/stores/gameStateStore.ts",
                            "'poems', 'deaths'",
                            "'poems', 'deaths', 'alpha'",
                        ),
                    ),
                    "both interceptor and component wiring",
                ),
                (
                    "missing beta interceptor",
                    (
                        (
                            "src/stores/gameStateStore.ts",
                            "  if (domain === 'beta') { fetchBeta(); continue; }\n",
                            "",
                        ),
                    ),
                    "no real consumer wiring",
                ),
                (
                    "second domain derivation",
                    (
                        (
                            "src-tauri/src/lib.rs",
                            "fn spawn_startup_backfills() {",
                            'fn spawn_startup_backfills() {\n    let domain = "x";',
                        ),
                    ),
                    "domain must be derived once",
                ),
                (
                    "missing completion emit",
                    (("src-tauri/src/lib.rs", COMPLETION_EMIT, ""),),
                    "missing startup-backfills-complete",
                ),
                (
                    "non-emitting poem step",
                    (
                        (
                            "src-tauri/src/lib.rs",
                            "backfill_from_player_logs_with_emit",
                            "backfill_from_player_logs",
                        ),
                    ),
                    "poem chain step",
                ),
            ]
            for name, edits, expected in cases:
                error = mutant(name, edits, expected)
                if error:
                    print(f"self-test FAIL: {error}", file=sys.stderr)
                    return 1
        print("check-tauri-commands self-test: OK")
        return 0
    finally:
        (
            ROOT,
            SRC,
            LIB_RS,
            KIND_OWNED_DOMAINS,
            SELF_WIRED_COMPONENT_KINDS,
            RESERVED_NON_KIND_DOMAINS,
        ) = saved


def main(argv: list[str] | None = None) -> int:
    if "--self-test" in (argv if argv is not None else sys.argv[1:]):
        return self_test()
    try:
        defined = collect_defined()
    except OSError as e:
        return fail(f"cannot scan sources: {e}")
    registered = collect_registered()
    if registered is None:
        return fail("could not parse generate_handler! in src-tauri/src/lib.rs")

    findings: list[str] = []
    for path, lineno, name in defined:
        if name in registered:
            continue
        if name in ALLOWLISTED_UNREGISTERED:
            continue
        rel = path.relative_to(ROOT).as_posix()
        findings.append(f"{rel}:{lineno}: unregistered tauri command `{name}`")
    try:
        findings.extend(check_backfill_wiring())
    except OSError as e:
        return fail(f"cannot scan backfill wiring: {e}")
    if findings:
        for f in findings:
            print(f)
        return 1
    print("tauri-commands: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
