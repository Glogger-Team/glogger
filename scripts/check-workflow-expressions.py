#!/usr/bin/env python3
"""Gate: workflow expression identifiers + LF policy + needs/output wiring.

Three mechanical defect shapes:

1. Hyphenated filter/output names (e.g. `run-all`) are invalid GitHub
   expression identifiers: `needs.changes.outputs.run-all` never resolves,
   and the workflow fails at admission with `startup_failure` and zero
   jobs — no logs, banner text only. Every dorny/paths-filter key and every
   `needs.<job>.outputs.<name>` / `steps.<id>.outputs.<name>` dereference
   must be `[A-Za-z_][A-Za-z0-9_]*`.
2. `.gitattributes` mandates LF everywhere (`* text=auto eol=lf`), but a
   Python `str.replace` write silently flips a file to CRLF, failing
   `yamllint new-lines` at commit time. Workflows must be pure LF.
3. Dangling `needs.<job>.outputs.<name>` wiring (one-migration-per-PR gate,
   branch `feature/vip-json-logging`): removing `needs: [changes]` from a
   job while its steps still gate on `needs.changes.outputs.*` silently
   skips those steps on PRs (null dereference evaluates false — no error,
   just missing checks); likewise replacing a `changes` output mapping
   (e.g. `version_sync` → `migration_chain`) while downstream jobs still
   gate on the removed output. Every `needs.<J>.outputs.*` dereference
   inside a job requires `J` in that job's `needs:` list (flow-form,
   scalar, and block-form lists are all parsed), and every
   `needs.changes.outputs.<N>` requires `N` in the `changes` job outputs.

4. A `$UPPER_VAR` used in a step's `run:` block but declared in no
   `env:` scope (workflow, job, step) and assigned nowhere in the same
   block: the variable expands to empty and the step passes silently.
   The `lint.yml` `runall=$FILTER_RUN_ALL` log line was exactly this
   shape. Runner-provided `GITHUB_*`/`RUNNER_*` variables and shell-local
   uppercase assignments are allowed; `--self-test` pins both sides.

Stdlib only (matches check-lint-parity.py conventions).
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"

# `${{ needs.<job>.outputs.<name> }}` / `${{ steps.<id>.outputs.<name> }}`
DEREF_RE = re.compile(r"(?:needs|steps)\.[A-Za-z0-9_.]+\.outputs\.([A-Za-z0-9_.-]+)")
VALID_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
# `needs.<job>.outputs.<name>` — job and output name per dereference.
NEEDS_DEREF_RE = re.compile(r"needs\.([A-Za-z0-9_-]+)\.outputs\.([A-Za-z0-9_.-]+)")
# Two-space `job:` headers, their four-space `needs:` lists (flow
# `[...]`, scalar `name`, quoted variants, or block-form `- name` items),
# and the `changes` job's six-space `outputs:` mappings
# (`name: ${{ steps... }}`).
JOB_RE = re.compile(r"^  ([A-Za-z0-9_-]+):\s*$")
NEEDS_LIST_RE = re.compile(r"^    needs: \[(.*?)\]\s*$")
NEEDS_SCALAR_RE = re.compile(r"^    needs: (\S+)\s*$")
NEEDS_BLOCK_ITEM_RE = re.compile(r"^      - (\S+)\s*$")
OUTPUT_MAP_RE = re.compile(r"^      ([A-Za-z0-9_-]+): \$\{\{")
# Env-declaration reconciliation (defect shape 4). Only uppercase
# env-style names are checked; lowercase shell locals and loop variables
# are outside the contract.
SHELL_VAR_RE = re.compile(r"(?<!\\)\$([A-Z][A-Z0-9_]*)")
LOCAL_ASSIGN_RE = re.compile(r"^\s*([A-Z][A-Z0-9_]*)\s*=")
WF_ENV_RE = re.compile(r"^  ([A-Z][A-Z0-9_]*):")
JOB_ENV_RE = re.compile(r"^      ([A-Z][A-Z0-9_]*):")
STEP_ENV_RE = re.compile(r"^          ([A-Z][A-Z0-9_]*):")
STEP_START_RE = re.compile(r"^      - name:")
RUN_BLOCK_RE = re.compile(r"^        run: [|>]-?\s*$")
BUILTIN_ENV = {"HOME", "PATH", "PWD", "SHELL", "USER", "TMPDIR", "CI"}


def strip_quotes(s: str) -> str:
    """Unquote a YAML scalar (`"changes"`, `'changes'`)."""
    s = s.strip()
    if len(s) >= 2 and s[0] == s[-1] and s[0] in "\"'":
        return s[1:-1]
    return s


def check_file(path: Path) -> list[str]:
    findings: list[str] = []
    raw = path.read_bytes()
    if b"\r\n" in raw:
        n = raw.count(b"\r\n")
        findings.append(
            f"workflow-expressions: {path.name} has {n} CRLF line "
            "endings (repo policy is LF-only; normalize before commit)"
        )
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        print(
            f"workflow-expressions: cannot decode {path.name} as UTF-8",
            file=sys.stderr,
        )
        return ["decode-error"]
    for i, line in enumerate(text.splitlines(), start=1):
        for m in DEREF_RE.finditer(line):
            name = m.group(1)
            if not VALID_RE.match(name):
                findings.append(
                    f"workflow-expressions: {path.name}:{i}: "
                    f"output name '{name}' is not a valid expression "
                    "identifier (hyphens/dots fail admission with "
                    "startup_failure, zero jobs) — rename to underscores"
                )
    findings.extend(check_wiring(path, text))
    findings.extend(check_env_refs(path, text))
    return findings


def check_wiring(path: Path, text: str) -> list[str]:
    """Every `needs.<J>.outputs.*` deref in a job must resolve: J in the
    reader's `needs:` list, and (for J == changes) the output mapped by
    changes. Flow-form, scalar, and block-form `needs:` are all parsed."""
    findings: list[str] = []
    in_jobs = False
    job: str | None = None
    needs: set[str] = set()
    needs_block = False
    in_outputs = False
    changes_outputs: set[str] = set()
    # Pass 1: the changes job's output mappings.
    for line in text.splitlines():
        if re.match(r"^jobs:\s*$", line):
            in_jobs = True
            continue
        if not in_jobs:
            continue
        m = JOB_RE.match(line)
        if m:
            job = m.group(1)
            in_outputs = False
            continue
        if job == "changes" and re.match(r"^    outputs:\s*$", line):
            in_outputs = True
            continue
        if re.match(r"^(?:\S|  \S|    \S)", line):
            in_outputs = False
            continue
        m = OUTPUT_MAP_RE.match(line)
        if m and job == "changes" and in_outputs:
            changes_outputs.add(m.group(1))
    # Pass 2: per-job segments. Each job's `needs:` is collected before any
    # of its derefs are checked — YAML key order is insignificant, so `if:`
    # may precede `needs:` and a single streaming pass would false-positive.
    segments: list[tuple[str, list[tuple[int, str]]]] = []
    seg_job: str | None = None
    seg_lines: list[tuple[int, str]] = []
    seg_in_jobs = False
    for i, line in enumerate(text.splitlines(), start=1):
        if re.match(r"^jobs:\s*$", line):
            seg_in_jobs = True
            continue
        if not seg_in_jobs:
            continue
        m = JOB_RE.match(line)
        if m:
            if seg_job is not None:
                segments.append((seg_job, seg_lines))
            seg_job = m.group(1)
            seg_lines = []
            continue
        if seg_job is None:
            continue
        seg_lines.append((i, line))
    if seg_job is not None:
        segments.append((seg_job, seg_lines))
    for job, lines in segments:
        needs = set()
        needs_block = False
        for _, line in lines:
            if needs_block:
                m = NEEDS_BLOCK_ITEM_RE.match(line)
                if m:
                    needs.add(strip_quotes(m.group(1)))
                    continue
                if line.strip() == "" or line.strip().startswith("#"):
                    continue
                break
            if re.match(r"^    needs:\s*$", line):
                needs_block = True
                continue
            m = NEEDS_LIST_RE.match(line)
            if m:
                needs = {strip_quotes(n) for n in m.group(1).split(",") if n.strip()}
                break
            m = NEEDS_SCALAR_RE.match(line)
            if m:
                needs = {strip_quotes(m.group(1))}
                break
        for i, line in lines:
            for d in NEEDS_DEREF_RE.finditer(line):
                dep, name = d.group(1), d.group(2)
                if dep not in needs:
                    findings.append(
                        f"workflow-expressions: {path.name}:{i}: "
                        f"`needs.{dep}.outputs.*` dereferenced without "
                        f"`{dep}` in this job's `needs:` — steps gate false "
                        "on PRs (add the need, don't just silence the step)"
                    )
                elif dep == "changes" and name not in changes_outputs:
                    findings.append(
                        f"workflow-expressions: {path.name}:{i}: "
                        f"`needs.changes.outputs.{name}` has no `changes` "
                        "outputs mapping — the gate never runs on PRs "
                        "(re-add the mapping, don't just silence the step)"
                    )
    return findings


def check_env_refs(path: Path, text: str) -> list[str]:
    """Flag uppercase `$VAR` uses in `run:` blocks with no declaration.

    Scopes: workflow-level `env:`, job-level `env:`, step-level `env:`,
    and assignments earlier in the same block. Runner-provided
    `GITHUB_*`/`RUNNER_*` names need no declaration.
    """
    findings: list[str] = []
    wf_env: set[str] = set()
    job_env: set[str] = set()
    step_env: set[str] = set()
    block_vars: set[str] = set()
    lines = text.splitlines()

    def step_declares_later(start: int, name: str) -> bool:
        # YAML mapping order is irrelevant: `env:` may follow `run:` in a step.
        for follow in lines[start : start + 40]:
            if STEP_START_RE.match(follow) or JOB_RE.match(follow):
                break
            m = STEP_ENV_RE.match(follow)
            if m and m.group(1) == name:
                return True
        return False

    in_jobs = False
    mode = ""
    for i, line in enumerate(lines, start=1):
        if re.match(r"^jobs:\s*$", line):
            in_jobs = True
            mode = ""
            continue
        if not in_jobs:
            if re.match(r"^env:\s*$", line):
                mode = "wf-env"
                continue
            if mode == "wf-env":
                m = WF_ENV_RE.match(line)
                if m:
                    wf_env.add(m.group(1))
                    continue
                mode = ""
            continue
        m = JOB_RE.match(line)
        if m:
            job_env, step_env, block_vars, mode = set(), set(), set(), ""
            continue
        if STEP_START_RE.match(line):
            step_env, block_vars, mode = set(), set(), ""
            continue
        if re.match(r"^    env:\s*$", line):
            mode = "job-env"
            continue
        if re.match(r"^        env:\s*$", line):
            mode = "step-env"
            continue
        if RUN_BLOCK_RE.match(line):
            mode = "run"
            continue
        if mode in {"job-env", "step-env"} and (
            not line.strip() or line.lstrip().startswith("#")
        ):
            continue
        if mode == "job-env":
            m = JOB_ENV_RE.match(line)
            if m:
                job_env.add(m.group(1))
                continue
            mode = ""
        if mode == "step-env":
            m = STEP_ENV_RE.match(line)
            if m:
                step_env.add(m.group(1))
                continue
            mode = ""
        if mode == "run":
            if line.startswith("          ") or not line.strip():
                if line.lstrip().startswith("#"):
                    continue
                m = LOCAL_ASSIGN_RE.match(line)
                if m:
                    block_vars.add(m.group(1))
                declared = wf_env | job_env | step_env | block_vars
                for var in SHELL_VAR_RE.findall(line):
                    if var in declared or var in BUILTIN_ENV:
                        continue
                    if var.startswith(("GITHUB_", "RUNNER_")):
                        continue
                    if step_declares_later(i, var):
                        continue
                    findings.append(
                        f"workflow-expressions: {path.name}:{i}: ${var} used "
                        "in a run: block but declared in no env: scope and "
                        "assigned nowhere in the block (expands empty)"
                    )
                continue
            mode = ""
    return findings


def self_test() -> int:
    bad = """name: env probe
on: workflow_dispatch
env:
  DECLARED: yes
jobs:
  probe:
    runs-on: ubuntu-latest
    steps:
      - name: bad
        env:
          STEP_VALUE: yes
        run: |
          echo "$DECLARED $STEP_VALUE $MISSING_VALUE"
          LOCAL_VALUE=ok
          echo "$LOCAL_VALUE $GITHUB_OUTPUT"
"""
    probe = Path("self-test.yml")
    findings = check_env_refs(probe, bad)
    if len(findings) != 1 or "MISSING_VALUE" not in findings[0]:
        print(
            f"workflow-expressions self-test: expected 1 MISSING_VALUE finding, got {findings}"
        )
        return 1
    fixed = bad.replace("$MISSING_VALUE", "$DECLARED")
    if check_env_refs(probe, fixed):
        print("workflow-expressions self-test: declared variable reported as missing")
        return 1
    late_env = (
        fixed
        + """      - name: env-after-run
        run: |
          echo "$LATE_VALUE"
        env:
          LATE_VALUE: yes
"""
    )
    if check_env_refs(probe, late_env):
        print(
            "workflow-expressions self-test: env declared after run reported as missing"
        )
        return 1
    print("workflow-expressions self-test: 3/3 passed")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv[1:]:
        return self_test()
    if not WORKFLOWS.is_dir():
        print("workflow-expressions: .github/workflows/ missing", file=sys.stderr)
        return 2
    fail = 0
    for path in sorted(WORKFLOWS.glob("*.yml")):
        for finding in check_file(path):
            print(finding)
            fail = 1
    return fail


if __name__ == "__main__":
    sys.exit(main(sys.argv))
