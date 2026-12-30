#!/usr/bin/env python3
"""Install the project's git hooks.

Pre-commit-managed stages (pre-commit + pre-push + commit-msg, defined in
.pre-commit-config.yaml) via the mise-provided runner, plus directly
written post-checkout, post-merge, and post-rewrite hooks kept as simple
shell hooks independent of the pre-commit runner: post-checkout re-runs
`npm install` when the lockfile moved under a stale node_modules;
post-merge runs `scripts/todo-fold.py` on `main` when
`.scratch/inbox/*.md` exists; post-rewrite delegates rebase rewrites to
post-merge so `git pull --rebase` runs the same fold.

Idempotent: safe to re-run. Skipped-locally work is never silent — CI runs
the same mise tasks, and `git commit/push --no-verify` bypasses loudly.

Handoff with scripts/new_worktree.py: cut-time `mise exec -- npm install`
covers the fresh checkout; this post-checkout hook covers everything after
(branch switches, lockfile updates, stale-branch reuse).

Port of scripts/setup-hooks.sh (stdlib only, works in cmd/PowerShell/
git-bash alike).

Usage: python scripts/setup-hooks.py [--self-test]
"""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Fail-open post-checkout hook: never blocks a checkout (every failure path
# exits 0 with a one-line stderr note), fires only on branch checkouts
# ($3 == 1), and installs only when node_modules is missing or older than
# package-lock.json (npm's own stamp lives at node_modules/.package-lock.json).
POST_CHECKOUT_SH = """#!/bin/sh
# post-checkout: re-run npm install when the lockfile moved under a stale
# node_modules. Installed by scripts/setup-hooks.py (pre-commit cannot
# manage post-checkout). Fail-open: never blocks a checkout.
if [ "${GLOGGER_SKIP_POST_CHECKOUT:-}" = "1" ]; then
  exit 0
fi
if [ "$3" != "1" ]; then
  exit 0
fi
top=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "post-checkout: no toplevel, skipping npm sync" >&2; exit 0; }
cd "$top" || { echo "post-checkout: cannot cd to toplevel, skipping npm sync" >&2; exit 0; }
if [ -d node_modules ] && [ -f node_modules/.package-lock.json ] && [ ! package-lock.json -nt node_modules/.package-lock.json ]; then
  exit 0
fi
if command -v mise >/dev/null 2>&1; then
  mise exec -- npm install --no-audit --no-fund || { echo "post-checkout: npm install failed, continuing" >&2; exit 0; }
elif command -v npm >/dev/null 2>&1; then
  npm install --no-audit --no-fund || { echo "post-checkout: npm install failed, continuing" >&2; exit 0; }
elif command -v npm.cmd >/dev/null 2>&1; then
  npm.cmd install --no-audit --no-fund || { echo "post-checkout: npm install failed, continuing" >&2; exit 0; }
else
  echo "post-checkout: no npm toolchain found, skipping npm sync" >&2
  exit 0
fi
exit 0
"""

# Fail-open post-merge hook: folds local .scratch/inbox captures into
# TODO.md after main moves. Silent fast-path off `main` or with no inbox;
# every failure path exits 0 so a pull is never blocked.
POST_MERGE_SH = """#!/bin/sh
# post-merge: fold local .scratch/inbox captures into TODO.md after main
# moves. Installed by scripts/setup-hooks.py (pre-commit cannot manage
# post-merge). Fail-open: never blocks a pull or merge.
top=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "post-merge: no toplevel, skipping todo fold" >&2; exit 0; }
cd "$top" || { echo "post-merge: cannot cd to toplevel, skipping todo fold" >&2; exit 0; }
unset $(git rev-parse --local-env-vars 2>/dev/null) 2>/dev/null || true
branch=$(git rev-parse --abbrev-ref HEAD 2>/dev/null) || exit 0
[ "$branch" = "main" ] || exit 0
set -- .scratch/inbox/*.md
[ -e "$1" ] || exit 0
if command -v mise >/dev/null 2>&1; then
  mise exec -- python scripts/todo-fold.py --from-hook || echo "post-merge: todo fold failed, continuing" >&2
elif command -v python3 >/dev/null 2>&1; then
  python3 scripts/todo-fold.py --from-hook || echo "post-merge: todo fold failed, continuing" >&2
elif command -v python >/dev/null 2>&1; then
  python scripts/todo-fold.py --from-hook || echo "post-merge: todo fold failed, continuing" >&2
else
  echo "post-merge: no python/mise found, skipping todo fold" >&2
fi
exit 0
"""


# Rebase pulls end in post-rewrite, not post-merge; delegate rebase rewrites
# to the post-merge hook so the fold still runs on the next `main` pull.
POST_REWRITE_SH = """#!/bin/sh
# post-rewrite: git pull --rebase ends in post-rewrite (arg "rebase"), not
# post-merge. Installed by scripts/setup-hooks.py. Fail-open: never blocks.
[ "${1:-}" = "rebase" ] || exit 0
top=$(git rev-parse --show-toplevel 2>/dev/null) || exit 0
cd "$top" || exit 0
hook_dir=$(git rev-parse --git-path hooks 2>/dev/null) || exit 0
[ -x "$hook_dir/post-merge" ] || exit 0
exec "$hook_dir/post-merge"
"""


def hooks_dir() -> Path:
    proc = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--git-path", "hooks"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"git rev-parse --git-path hooks: {proc.stderr.strip()}")
    p = Path(proc.stdout.strip())
    # Linked worktrees resolve to the main repo hooks dir (absolute); a bare
    # "hooks"/".git/hooks" resolves against the repo root.
    return p if p.is_absolute() else ROOT / p


def install_post_checkout() -> Path:
    target = hooks_dir() / "post-checkout"
    target.parent.mkdir(parents=True, exist_ok=True)
    # Idempotent: one overwrite leaves exactly one working hook.
    target.write_text(POST_CHECKOUT_SH, encoding="utf-8", newline="\n")
    target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return target


def install_post_merge() -> Path:
    target = hooks_dir() / "post-merge"
    target.parent.mkdir(parents=True, exist_ok=True)
    # Idempotent: one overwrite leaves exactly one working hook.
    target.write_text(POST_MERGE_SH, encoding="utf-8", newline="\n")
    target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return target


def install_post_rewrite() -> Path:
    target = hooks_dir() / "post-rewrite"
    target.parent.mkdir(parents=True, exist_ok=True)
    # Idempotent: one overwrite leaves exactly one working hook.
    target.write_text(POST_REWRITE_SH, encoding="utf-8", newline="\n")
    target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return target


def self_test() -> int:
    """Pin the hook contract in /tmp scratch (never in the repo).

    Static pins on the embedded body plus live drills of the real hook text
    in temp git repos with a fake toolchain on PATH: stale/missing
    node_modules triggers exactly one install; clean tree exits silent;
    file checkouts ($3 == 0) never install; missing toolchain still exits 0.
    """
    import re

    passed = 0
    total = 0

    def check(name: str, ok: bool, detail: str = "") -> None:
        nonlocal passed, total
        total += 1
        if ok:
            passed += 1
        else:
            print(f"self-test FAIL: {name} {detail}")

    check("branch guard", 'if [ "$3" != "1" ]' in POST_CHECKOUT_SH)
    check("stamp check", "node_modules/.package-lock.json" in POST_CHECKOUT_SH)
    check(
        "mise preferred",
        POST_CHECKOUT_SH.index("command -v mise")
        < POST_CHECKOUT_SH.index("command -v npm"),
    )
    check("npm.cmd fallback", "npm.cmd" in POST_CHECKOUT_SH)
    check("no blocking exit", not re.search(r"exit [1-9]", POST_CHECKOUT_SH))
    check(
        "pre-commit hooks untouched",
        "pre-commit" not in POST_CHECKOUT_SH
        or "cannot\n# manage post-checkout" in POST_CHECKOUT_SH,
    )
    check(
        "post-merge main guard",
        '[ "$branch" = "main" ]' in POST_MERGE_SH
        and "set -- .scratch/inbox/*.md" in POST_MERGE_SH
        and '[ -e "$1" ] || exit 0' in POST_MERGE_SH,
    )
    check(
        "post-merge calls fold hook path",
        "scripts/todo-fold.py --from-hook" in POST_MERGE_SH,
    )
    check("post-merge no blocking exit", not re.search(r"exit [1-9]", POST_MERGE_SH))
    check(
        "post-rewrite rebase gate",
        '[ "${1:-}" = "rebase" ] || exit 0' in POST_REWRITE_SH,
    )
    check(
        "post-rewrite delegates to post-merge",
        'exec "$hook_dir/post-merge"' in POST_REWRITE_SH
        and '[ -x "$hook_dir/post-merge" ]' in POST_REWRITE_SH,
    )
    check(
        "post-rewrite no blocking exit", not re.search(r"exit [1-9]", POST_REWRITE_SH)
    )
    check(
        "post-merge clears git local env",
        "git rev-parse --local-env-vars" in POST_MERGE_SH,
    )
    check(
        "post-merge prefers mise before python",
        POST_MERGE_SH.index("command -v mise")
        < POST_MERGE_SH.index("command -v python3")
        < POST_MERGE_SH.index("command -v python "),
    )
    check(
        "post-checkout sentinel guard",
        "GLOGGER_SKIP_POST_CHECKOUT" in POST_CHECKOUT_SH,
    )

    def posix_shell() -> str:
        """Hook bodies are POSIX sh; Git for Windows keeps sh.exe off PATH."""
        for name in ("sh", "bash"):
            found = shutil.which(name)
            if found:
                return found
        git_exe = shutil.which("git")
        if git_exe:
            git_root = Path(git_exe).resolve().parent.parent
            for relative in ("bin/sh.exe", "usr/bin/sh.exe"):
                candidate = git_root / relative
                if candidate.is_file():
                    return str(candidate)
        raise RuntimeError("setup-hooks self-test needs sh, bash, or Git for Windows")

    shell = posix_shell()

    def clean_env(**extra: str) -> dict[str, str]:
        # A pre-commit hook exports GIT_INDEX_FILE/GIT_DIR/GIT_WORK_TREE for
        # the outer commit; scratch repos must not inherit them or `git
        # commit` writes into the wrong context and fails.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(extra)
        return env

    def make_repo(with_mise: bool = True) -> tuple[Path, Path]:
        tmp = Path(tempfile.mkdtemp(prefix="post-checkout-drill-"))
        bindir = tmp / "bin"
        bindir.mkdir()
        marker = tmp / "install-marker"
        if with_mise:
            (bindir / "mise").write_text(
                "#!/bin/sh\n"
                f'echo "mise $@" >> "{marker.as_posix()}"\n'
                "mkdir -p node_modules\n"
                "cp package-lock.json node_modules/.package-lock.json\n",
                encoding="utf-8",
            )
            os.chmod(bindir / "mise", 0o755)
        repo = tmp / "repo"
        repo.mkdir()
        env = clean_env(
            PATH=f"{bindir.as_posix()}{os.pathsep}{os.environ.get('PATH', '')}"
        )
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True, env=env)
        subprocess.run(
            ["git", "config", "user.email", "t@t"],
            cwd=repo,
            check=True,
            env=env,
        )
        subprocess.run(
            ["git", "config", "user.name", "t"], cwd=repo, check=True, env=env
        )
        (repo / "package-lock.json").write_text('{"v":1}\n', encoding="utf-8")
        hook = repo / "post-checkout"
        hook.write_text(POST_CHECKOUT_SH, encoding="utf-8", newline="\n")
        os.chmod(hook, 0o755)
        subprocess.run(
            ["git", "add", "package-lock.json"],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "commit", "-qm", "init"],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        return repo, marker

    def run_hook(
        repo: Path, flag: str, extra_path: str
    ) -> subprocess.CompletedProcess[str]:
        env = clean_env(PATH=f"{extra_path}{os.pathsep}{os.environ.get('PATH', '')}")
        return subprocess.run(
            [shell, str(repo / "post-checkout"), "HEAD", "HEAD", flag],
            cwd=repo,
            capture_output=True,
            text=True,
            check=False,
            env=env,
        )

    # Drill 1: missing node_modules triggers exactly one install.
    repo, marker = make_repo()
    bindir = str(repo.parent / "bin")
    proc = run_hook(repo, "1", bindir)
    check(
        "missing node_modules installs",
        proc.returncode == 0
        and marker.exists()
        and len(marker.read_text().splitlines()) == 1,
        f"rc={proc.returncode} stderr={proc.stderr.strip()}",
    )
    # Drill 2: clean tree exits silent (fast path).
    start = time.monotonic()
    proc = run_hook(repo, "1", bindir)
    elapsed = time.monotonic() - start
    check(
        "clean tree silent fast-path",
        proc.returncode == 0 and proc.stdout == "" and proc.stderr == "",
        f"rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
    )
    print(f"clean-tree no-op time: {elapsed:.3f}s")
    check("clean tree one install total", len(marker.read_text().splitlines()) == 1)
    # Drill 3: file checkout never installs, even when stale.
    (repo / "package-lock.json").write_text('{"v":2}\n', encoding="utf-8")
    proc = run_hook(repo, "0", bindir)
    check(
        "file checkout skips install",
        proc.returncode == 0 and len(marker.read_text().splitlines()) == 1,
        f"rc={proc.returncode} err={proc.stderr.strip()}",
    )
    # Drill 4: stale lockfile on branch checkout reinstalls once.
    proc = run_hook(repo, "1", bindir)
    check(
        "stale lockfile reinstalls",
        proc.returncode == 0 and len(marker.read_text().splitlines()) == 2,
        f"rc={proc.returncode} err={proc.stderr.strip()}",
    )
    # Drill 5: no toolchain fails open. PATH must still expose git (via a
    # shim delegating to the real git) but no mise/npm/npm.cmd, so the hook
    # survives the toplevel gate and actually reaches the no-toolchain else.
    shutil.rmtree(repo / "node_modules")
    (repo / "package-lock.json").write_text('{"v":3}\n', encoding="utf-8")
    gitonly = Path(tempfile.mkdtemp(prefix="post-checkout-gitonly-"))
    real_git = shutil.which("git")
    assert real_git is not None, "self-test needs git on PATH"
    (gitonly / "git").write_text(
        f'#!/bin/sh\nexec "{real_git}" "$@"\n', encoding="utf-8"
    )
    os.chmod(gitonly / "git", 0o755)
    env = clean_env(PATH=gitonly.as_posix())
    proc = subprocess.run(
        [shell, str(repo / "post-checkout"), "HEAD", "HEAD", "1"],
        cwd=repo,
        capture_output=True,
        text=True,
        check=False,
        env=env,
    )
    check(
        "missing toolchain exits 0 with one line",
        proc.returncode == 0
        and proc.stderr.strip().splitlines()
        == ["post-checkout: no npm toolchain found, skipping npm sync"],
        f"rc={proc.returncode} err={proc.stderr.strip()!r}",
    )

    # Drill 6: post-merge calls the fold script on main with an inbox and
    # stays silent off main.
    pm = Path(tempfile.mkdtemp(prefix="post-merge-drill-"))
    pm_repo = pm / "repo"
    pm_repo.mkdir()
    pm_bin = pm / "bin"
    pm_bin.mkdir()
    pm_marker = pm / "fold-called"
    (pm_bin / "mise").write_text(
        f'#!/bin/sh\necho "$@" >> "{pm_marker.as_posix()}"\n',
        encoding="utf-8",
    )
    os.chmod(pm_bin / "mise", 0o755)
    pm_env = clean_env(
        PATH=f"{pm_bin.as_posix()}{os.pathsep}{os.environ.get('PATH', '')}"
    )
    subprocess.run(
        ["git", "init", "-q", "-b", "main"], cwd=pm_repo, check=True, env=pm_env
    )
    # POST_REWRITE_SH resolves hooks via `git rev-parse --git-path hooks`,
    # which honors core.hooksPath (global or local). Pin the temp repo's
    # hooks path so the drill is independent of the host git configuration.
    subprocess.run(
        ["git", "config", "core.hooksPath", ".git/hooks"],
        cwd=pm_repo,
        check=True,
        env=pm_env,
    )
    subprocess.run(
        ["git", "config", "user.email", "t@t"], cwd=pm_repo, check=True, env=pm_env
    )
    subprocess.run(
        ["git", "config", "user.name", "t"], cwd=pm_repo, check=True, env=pm_env
    )
    (pm_repo / "README.md").write_text("x\n", encoding="utf-8")
    subprocess.run(
        ["git", "add", "README.md"],
        cwd=pm_repo,
        check=True,
        env=pm_env,
        capture_output=True,
    )
    subprocess.run(
        ["git", "commit", "-qm", "init"],
        cwd=pm_repo,
        check=True,
        env=pm_env,
        capture_output=True,
    )
    (pm_repo / ".scratch" / "inbox").mkdir(parents=True)
    (pm_repo / ".scratch" / "inbox" / "notes.md").write_text(
        "- capture\n", encoding="utf-8"
    )
    (pm_repo / "scripts").mkdir()
    (pm_repo / "scripts" / "todo-fold.py").write_text("", encoding="utf-8")
    pm_hook = pm_repo / "post-merge"
    pm_hook.write_text(POST_MERGE_SH, encoding="utf-8", newline="\n")
    os.chmod(pm_hook, 0o755)
    proc = subprocess.run(
        [shell, str(pm_hook)],
        cwd=pm_repo,
        capture_output=True,
        text=True,
        check=False,
        env=pm_env,
    )
    check(
        "post-merge calls fold on main with inbox",
        proc.returncode == 0
        and pm_marker.exists()
        and pm_marker.read_text(encoding="utf-8").strip()
        == "exec -- python scripts/todo-fold.py --from-hook",
        f"rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
    )
    subprocess.run(
        ["git", "checkout", "-q", "-b", "feature"],
        cwd=pm_repo,
        check=True,
        env=pm_env,
    )
    pm_marker.unlink(missing_ok=True)
    proc = subprocess.run(
        [shell, str(pm_hook)],
        cwd=pm_repo,
        capture_output=True,
        text=True,
        check=False,
        env=pm_env,
    )
    check(
        "post-merge silent off main",
        proc.returncode == 0 and not pm_marker.exists(),
        f"rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
    )
    hooks = pm_repo / ".git" / "hooks"
    hooks.mkdir(parents=True, exist_ok=True)
    (hooks / "post-merge").write_text(POST_MERGE_SH, encoding="utf-8", newline="\n")
    (hooks / "post-rewrite").write_text(POST_REWRITE_SH, encoding="utf-8", newline="\n")
    os.chmod(hooks / "post-merge", 0o755)
    os.chmod(hooks / "post-rewrite", 0o755)
    subprocess.run(
        ["git", "checkout", "-q", "main"], cwd=pm_repo, check=True, env=pm_env
    )
    pm_marker.unlink(missing_ok=True)
    proc = subprocess.run(
        [shell, str(hooks / "post-rewrite"), "rebase"],
        cwd=pm_repo,
        capture_output=True,
        text=True,
        check=False,
        env=pm_env,
    )
    check(
        "post-rewrite rebase runs fold via post-merge",
        proc.returncode == 0 and pm_marker.exists(),
        f"rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
    )
    pm_marker.unlink(missing_ok=True)
    proc = subprocess.run(
        [shell, str(hooks / "post-rewrite"), "amend"],
        cwd=pm_repo,
        capture_output=True,
        text=True,
        check=False,
        env=pm_env,
    )
    check(
        "post-rewrite amend silent",
        proc.returncode == 0 and not pm_marker.exists(),
        f"rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
    )
    shutil.rmtree(pm, ignore_errors=True)

    print(f"setup-hooks self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    # Self-test: `python scripts/setup-hooks.py --self-test` pins the
    # post-checkout contract (static pins + live /tmp drills above).
    if (argv or sys.argv[1:])[:1] == ["--self-test"]:
        return self_test()
    proc = subprocess.run(
        ["git", "-C", str(ROOT), "config", "--get", "core.hooksPath"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    # Clean up the pre-framework layout: .githooks/ no longer exists.
    if proc.returncode == 0 and proc.stdout.strip() == ".githooks":
        unset = subprocess.run(
            ["git", "-C", str(ROOT), "config", "--unset", "core.hooksPath"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )
        if unset.returncode != 0:
            print(f"setup-hooks: {unset.stderr.strip()}", file=sys.stderr)
            return 1
        print("Removed legacy core.hooksPath=.githooks.")
    install = subprocess.run(
        [
            "mise",
            "exec",
            "--",
            "pre-commit",
            "install",
            "--hook-type",
            "pre-commit",
            "--hook-type",
            "pre-push",
            "--hook-type",
            "commit-msg",
        ],
        cwd=ROOT,
        check=False,
    )
    if install.returncode != 0:
        return install.returncode
    print("pre-commit hooks installed.")
    try:
        target = install_post_checkout()
        merge_target = install_post_merge()
        rewrite_target = install_post_rewrite()
    except RuntimeError as exc:
        print(f"setup-hooks: {exc}", file=sys.stderr)
        return 1
    print(f"post-checkout hook installed: {target}.")
    print(f"post-merge hook installed: {merge_target}.")
    print(f"post-rewrite hook installed: {rewrite_target}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
