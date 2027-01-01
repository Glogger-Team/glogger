// glogger-board: reads .scratch/board.md plus live herdr agents and cached `gh pr view` state.
// UI pass notes: type scale 14/13/12/11, spacing 4/8/12/16, controls 24px min.
// Contrast on the dracula theme (measured): foreground 11.1:1 and muted 5.4:1 on surface;
// dim is 2.5:1 so it is never used for text; done 8.6, working 6.9, accent 4.9;
// blocked is 3.8:1 on surface, so blocked text sits on canvas pills (5.2:1); the two
// 11px chrome labels (date warning, stale footer) are 5.0:1 on chrome (AA).
import { View, div } from "gpui-kit";
import { h_flex, v_flex, TextView, InputState, Input } from "gpui-base";
import {
  agents,
  appHome,
  checking,
  closeOverlay,
  exec,
  layoutOptions,
  nextCommand,
  notify,
  props,
  readTextFile,
  run,
  setShared,
  setWindowTitle,
  shared,
  terminals,
  theme,
  watchFolder,
  window,
  writeTextFile,
} from "herdr";
import { matchLive, parseBoard, withTitleDate } from "./parse.js";

const DEFAULT_FILE = "F:/ProjectGorgon/glogger/.scratch/board.md";
const REPO = "Glogger-Team/glogger";
const STALE_MS = 30 * 60 * 1000;
const MTIME_CHECK_MS = 15000;
const PR_TTL_MS = 60000;
const PR_PENDING_TTL_MS = 15000;
const STAT_SCRIPT =
  "try{const s=require('fs').statSync(process.argv[process.argv.length-1]);process.stdout.write(String(s.mtimeMs))}catch(e){}";

const dot = (color, size = 7) => div().size(size).rounded(size).bg(color).flex_none();

function tone(t, kind) {
  if (kind === "done") return t.done;
  if (kind === "working") return t.working;
  if (kind === "blocked") return t.blocked;
  return t.muted;
}

// Frontier row kind and claim refs come from parse.js (single parser).

function textSignature(text) {
  let h = 5381;
  const s = String(text ?? "");
  for (let i = 0; i < s.length; i++) h = ((h * 33) ^ s.charCodeAt(i)) >>> 0;
  return `${s.length}:${h.toString(16)}`;
}

function clockOf(ms) {
  const d = new Date(ms);
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function ageOf(ms) {
  if (!Number.isFinite(ms) || ms < 0) return "";
  const mins = Math.floor(ms / 60000);
  if (mins < 1) return "<1m";
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h`;
  return `${Math.floor(hours / 24)}d`;
}

const PR_URL = (n) => `https://github.com/${REPO}/pull/${n}`;

function linkify(text, { bare = false } = {}) {
  const s = String(text ?? "");
  if (!bare) {
    return s.replace(
      /\bPR\s*#(\d+)\b/g,
      (m, n) => `[PR #${n}](${PR_URL(n)})`
    );
  }
  return s.replace(
    /(\bPR\s*#(\d+)\b)|((?:^|[\s(,/])#(\d+)\b)/g,
    (m, _pr, nPr, hash, nHash) => {
      if (nPr) return `[PR #${nPr}](${PR_URL(nPr)})`;
      const lead = hash.slice(0, hash.length - `#${nHash}`.length);
      return `${lead}[#${nHash}](${PR_URL(nHash)})`;
    }
  );
}

const CI_FAIL = [
  "FAILURE",
  "ERROR",
  "TIMED_OUT",
  "CANCELLED",
  "ACTION_REQUIRED",
  "STARTUP_FAILURE",
];
const CI_PASS = ["SUCCESS", "NEUTRAL", "SKIPPED"];

function ciOf(rollup) {
  if (!Array.isArray(rollup) || !rollup.length) return "none";
  let pending = false;
  for (const c of rollup) {
    const v = String(c?.conclusion || c?.state || c?.status || "").toUpperCase();
    if (CI_FAIL.includes(v)) return "fail";
    if (CI_PASS.includes(v)) continue;
    pending = true;
  }
  return pending ? "pending" : "pass";
}

function shortHeading(h) {
  return String(h ?? "").replace(/\s*\(.*$/, "").trim();
}

function agentLabel(a) {
  const tab = String(a?.tab_name || "");
  if (tab && !/^\d+$/.test(tab)) return tab;
  return a?.title || a?.program?.name || tab || a?.address || "";
}

function isActivateKey(key) {
  const k = String(key || "");
  return k === "enter" || k === " " || k === "space";
}

export default class GloggerBoard extends View {
  init(_p, cx) {
    this.file = props()?.file || DEFAULT_FILE;
    this.text = null;
    this.data = null;
    this.error = null;
    this.loading = false;
    this.readAt = null;
    this.mtime = null;
    this.mtimeChecked = 0;
    this.mtimeBusy = false;
    this.lastAttempt = 0;
    this.sawHidden = false;
    this.prsBusy = false;
    this.filterInput = null;
    this.filterFocused = false;
    this.closed = false;
    this.title = null;
    this.instanceId = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
    this.watch = null;
    this.h = cx.focus_handle();
    if (checking()) return;
    this.filterInput = InputState.new({
      placeholder: "Filter frontier rows…",
      value: String(this.prefs().frontierFilter || ""),
    });
    this.filterInput.on("change", (_e, cx) => {
      this.setPrefs({ frontierFilter: this.filterInput.value() }, cx);
    });
    this.filterInput.on("focus", (_e, cx) => {
      this.filterFocused = true;
      cx.notify();
    });
    this.filterInput.on("blur", (_e, cx) => {
      this.filterFocused = false;
      cx.notify();
    });
    this.refresh(cx);
    this.timers = [
      cx.timer.every(1000, (cx) => {
        if (this.closed) return;
        if (window()?.visible === false) {
          if (this.text !== null) this.sawHidden = true;
          return;
        }
        const interval = this.intervalMs();
        if (Date.now() - this.lastAttempt < interval) return;
        this.refresh(cx);
      }),
    ];
    const watchDir = this.watchableDir();
    if (watchDir) {
      cx.spawn(async (cx) => {
        for (;;) {
          let paths = [];
          try {
            this.watch = watchFolder(watchDir);
            paths = await this.watch;
          } catch (_e) {
            break;
          }
          if (this.closed) break;
          if (!Array.isArray(paths)) break;
          if (window()?.visible === false) {
            if (this.text !== null) this.sawHidden = true;
          } else {
            this.refresh(cx);
          }
        }
      });
    }
    cx.spawn(async (cx) => {
      for (;;) {
        let c = null;
        try {
          c = await nextCommand();
        } catch (_e) {
          break;
        }
        if (this.closed) break;
        if (c === "focus") {
          this.h.focus();
          cx.notify();
        } else if (c === "refresh") {
          this.refresh(cx);
        } else if (c === "raw" || c === "status" || c === "frontier") {
          this.setPrefs({ view: c }, cx);
        }
      }
    });
  }

  async close(_cx) {
    this.closed = true;
    for (const tm of this.timers || []) {
      if (tm?.cancel) tm.cancel();
    }
    this.timers = [];
    if (this.watch?.cancel) this.watch.cancel();
    if (this.title !== null) {
      const wasOwner = shared("gloggerBoard.titleOwner") === this.instanceId;
      this.title = null;
      if (wasOwner && !checking()) {
        setWindowTitle(null);
        setShared("gloggerBoard.titleOwner", null);
      }
    }
  }

  prefs() {
    const p = shared("gloggerBoard.prefs");
    return p && typeof p === "object" && !Array.isArray(p) ? p : {};
  }

  setPrefs(patch, cx) {
    if (checking()) return;
    setShared("gloggerBoard.prefs", { ...this.prefs(), ...patch });
    if (cx) cx.notify();
  }

  resetPrefs(cx) {
    if (checking()) return;
    setShared("gloggerBoard.prefs", {});
    if (this.filterInput) this.filterInput.set_value("");
    if (cx) cx.notify();
  }

  prCache() {
    const p = shared("gloggerBoard.prs");
    return p && typeof p === "object" && !Array.isArray(p) ? p : {};
  }

  watchableDir() {
    const dir = this.dir();
    return /[\\/]\.scratch$/i.test(dir) ? dir : null;
  }

  intervalMs() {
    const opts = layoutOptions() || {};
    const secs = Number(opts.refresh_seconds);
    return (Number.isFinite(secs) && secs >= 1 ? secs : 2) * 1000;
  }

  refresh(cx) {
    if (this.loading) return;
    this.loading = true;
    this.lastAttempt = Date.now();
    const base = this.text;
    cx.spawn(async (cx) => {
      let text = null;
      let error = null;
      try {
        text = await readTextFile(this.file);
      } catch (e) {
        error = e?.message ? String(e.message) : String(e);
      }
      this.loading = false;
      if (this.text !== base) return;
      if (error) {
        this.error = error;
        cx.notify();
        return;
      }
      if (text === null) {
        this.error = `Not found at ${this.file}. Check that .scratch/board.md exists, or set the panel's file prop.`;
        this.text = null;
        this.data = null;
        this.mtime = null;
        this.readAt = null;
        cx.notify();
        return;
      }
      this.error = null;
      this.readAt = Date.now();
      const hiddenGap = this.sawHidden;
      this.sawHidden = false;
      if (text !== this.text) {
        const hadText = this.text !== null;
        this.text = text;
        this.data = parseBoard(text);
        this.mtime = Date.now();
        this.mtimeChecked = 0;
        if (!checking()) {
          const sig = textSignature(text);
          if (shared("gloggerBoard.hiddenNotify") !== sig) {
            setShared("gloggerBoard.hiddenNotify", sig);
            if (hadText && hiddenGap) {
              notify({
                title: "Board updated",
                body: `${this.data.rows.length} tracks · ${this.data.updated || "board.md"}`,
                level: "info",
              });
            }
          }
        }
      }
      cx.notify();
      this.refreshMtime(cx);
      this.refreshPrs(cx);
    });
  }

  refreshMtime(cx) {
    if (this.mtimeBusy) return;
    const now = Date.now();
    if (this.mtime !== null && now - this.mtimeChecked < MTIME_CHECK_MS) return;
    this.mtimeBusy = true;
    this.mtimeChecked = now;
    cx.spawn(async (cx) => {
      try {
        const r = await exec("node", ["-e", STAT_SCRIPT, this.file], { timeout: 5000 });
        const n = Number(String(r.stdout || "").trim());
        if (this.text !== null && Number.isFinite(n) && n > 0) this.mtime = n;
      } catch (_e) {
        // keep the last known mtime
      }
      this.mtimeBusy = false;
      if (this.text !== null) cx.notify();
    });
  }

  refreshPrs(cx) {
    if (this.prsBusy || !this.data) return;
    const now = Date.now();
    const cache = this.prCache();
    const need = [];
    for (const r of this.data.rows) {
      for (const n of r.prs || []) {
        const cur = cache[n];
        const ttl = cur?.pending ? PR_PENDING_TTL_MS : PR_TTL_MS;
        if ((!cur || now - (cur.at || 0) > ttl) && !need.includes(n)) need.push(n);
      }
    }
    if (!need.length) return;
    this.prsBusy = true;
    if (!checking()) {
      const reserved = { ...this.prCache() };
      for (const n of need) reserved[n] = { ...(reserved[n] || {}), at: now, pending: true };
      setShared("gloggerBoard.prs", reserved);
    }
    cx.spawn(async (cx) => {
      for (const n of need) {
        let entry;
        try {
          const r = await exec(
            "gh",
            ["pr", "view", String(n), "--repo", REPO, "--json", "state,mergeStateStatus,statusCheckRollup"],
            { timeout: 15000 }
          );
          if (r.code !== 0) {
            throw new Error(String(r.stderr || `exit ${r.code}`).trim().slice(0, 120));
          }
          const j = JSON.parse(String(r.stdout || "{}"));
          entry = {
            at: Date.now(),
            state: String(j.state || "?"),
            merge: String(j.mergeStateStatus || ""),
            ci: ciOf(j.statusCheckRollup),
            error: null,
          };
        } catch (e) {
          entry = {
            at: Date.now(),
            error: e?.message ? String(e.message).slice(0, 120) : String(e),
          };
        }
        if (!checking()) setShared("gloggerBoard.prs", { ...this.prCache(), [n]: entry });
        cx.notify();
      }
      this.prsBusy = false;
    });
  }

  updateTitle(d, live) {
    if (this.closed || this.file !== DEFAULT_FILE) return;
    const working = live.filter((a) => a.status === "working").length;
    const blockedAgents = live.filter((a) => a.status === "blocked").length;
    const need = d ? d.rows.filter((r) => r.kind === "blocked").length : 0;
    const parts = [];
    if (working) parts.push(`${working} working`);
    if (blockedAgents) parts.push(`${blockedAgents} blocked`);
    if (need) parts.push(`${need} need you`);
    const title = parts.length ? `glogger · ${parts.join(" · ")}` : "glogger board";
    const changed = title !== this.title;
    const owner = shared("gloggerBoard.titleOwner");
    if (!changed && owner) return;
    this.title = title;
    if (checking()) return;
    setWindowTitle(title);
    if (owner !== this.instanceId) {
      setShared("gloggerBoard.titleOwner", this.instanceId);
    }
  }

  checkFlips(d, live, join) {
    if (checking()) return;
    const stored = shared("gloggerBoard.flips");
    const prev =
      stored && typeof stored === "object" && !Array.isArray(stored) ? stored : {};
    const prevAgents =
      prev.agents && typeof prev.agents === "object" ? prev.agents : null;
    let prevRowsAll =
      prev.rows && typeof prev.rows === "object" && !Array.isArray(prev.rows)
        ? prev.rows
        : {};
    const legacyRows = Object.values(prevRowsAll).some(
      (v) => v && typeof v === "object" && ("kind" in v || "badge" in v)
    );
    if (legacyRows) prevRowsAll = {};
    const prevRows =
      prevRowsAll[this.file] && typeof prevRowsAll[this.file] === "object"
        ? prevRowsAll[this.file]
        : null;
    const pending = [];
    const agentMap = {};
    for (const a of live) agentMap[a.address] = a.status;
    if (prevAgents) {
      for (const a of live) {
        const was = prevAgents[a.address];
        if (was && was !== a.status && a.status === "blocked") {
          const track = join.links.get(a.address);
          pending.push({
            title: `Agent needs you: ${agentLabel(a)}`,
            body: `${a.address} · ${a.space_name}${track ? ` · ↳ ${track}` : ""}`,
            level: "warning",
            action: { name: "agent.focus", args: { terminal: a.address } },
          });
        }
      }
    }
    const nextRowsAll = { ...prevRowsAll };
    let rowsChanged = false;
    if (d) {
      const rowMap = {};
      for (const r of d.rows) {
        if (!rowMap[r.title] || r.kind === "blocked") {
          rowMap[r.title] = { badge: r.badge, kind: r.kind };
        }
      }
      if (prevRows) {
        const told = new Set();
        for (const r of d.rows) {
          if (r.kind !== "blocked" || told.has(r.title)) continue;
          const was = prevRows[r.title];
          if (was === undefined || was.kind !== "blocked") {
            told.add(r.title);
            pending.push({
              title: `Board: ${r.badge || "track needs you"}`,
              body: r.title,
              level: "warning",
            });
          }
        }
      }
      rowsChanged = JSON.stringify(prevRows) !== JSON.stringify(rowMap);
      if (rowsChanged) nextRowsAll[this.file] = rowMap;
    }
    const agentsChanged =
      !prevAgents || JSON.stringify(prevAgents) !== JSON.stringify(agentMap);
    if (agentsChanged || rowsChanged) {
      setShared("gloggerBoard.flips", { agents: agentMap, rows: nextRowsAll });
    }
    for (const n of pending) notify(n);
  }

  dir() {
    const f = this.file.replace(/\\/g, "/");
    const i = f.lastIndexOf("/");
    return i >= 0 ? f.slice(0, i) : ".";
  }

  async openPath(path) {
    const p = String(path).replace(/\\/g, "/").replace(/'/g, "''");
    try {
      const script = `$p='${p}'; if (Get-Command code -ErrorAction SilentlyContinue) { & code -g $p } else { Start-Process $p }`;
      const r = await exec("powershell", ["-NoProfile", "-Command", script], { timeout: 10000 });
      if (r.code !== 0) throw new Error(String(r.stderr || `exit ${r.code}`).trim().slice(0, 120));
    } catch (e) {
      notify({
        title: "Could not open file",
        body: e?.message ? String(e.message).slice(0, 120) : String(e),
        level: "error",
      });
    }
  }

  async openUrl(url) {
    try {
      const r = await exec(
        "powershell",
        ["-NoProfile", "-Command", `Start-Process '${String(url).replace(/'/g, "''")}'`],
        { timeout: 8000 }
      );
      if (r.code !== 0) throw new Error(String(r.stderr || `exit ${r.code}`).trim().slice(0, 120));
    } catch (e) {
      notify({
        title: "Could not open link",
        body: e?.message ? String(e.message).slice(0, 120) : String(e),
        level: "error",
      });
    }
  }

  async copySummary(cx) {
    if (checking()) return;
    const d = this.data;
    if (!d) return;
    const lines = [`glogger board — ${d.updated || "updated ?"}`];
    for (const r of d.rows) {
      lines.push(`- ${r.title}: ${r.badge}${r.meta ? ` (${r.meta})` : ""}`);
    }
    if (d.nextAction) lines.push("", `Next action: ${d.nextAction.replace(/\s+/g, " ").trim()}`);
    const text = lines.join("\n");
    if ((window()?.platform || "") !== "windows") {
      notify({ title: "Clipboard unsupported", body: "Copy uses PowerShell on Windows.", level: "warning" });
      return;
    }
    try {
      const clipPath = `${appHome()}/data/glogger-board-clip.txt`;
      const prev = await readTextFile(clipPath);
      await writeTextFile(clipPath, text, prev);
      const q = clipPath.replace(/'/g, "''");
      const r = await exec(
        "powershell",
        ["-NoProfile", "-Command", `Get-Content -LiteralPath '${q}' -Raw -Encoding UTF8 | Set-Clipboard`],
        { timeout: 10000 }
      );
      if (r.code !== 0) throw new Error(String(r.stderr || `exit ${r.code}`).trim().slice(0, 120));
      notify({
        title: "Copied board summary",
        body: `${d.rows.length} tracks${d.nextAction ? " + next action" : ""}`,
        level: "success",
        timeout: 2500,
      });
    } catch (e) {
      notify({
        title: "Copy failed",
        body: e?.message ? String(e.message).slice(0, 120) : String(e),
        level: "error",
      });
    }
  }

  async fixTitleDate(cx) {
    if (checking() || this.saving) return;
    const sectionDate = this.data?.sectionDate;
    if (!sectionDate || this.text === null) return;
    const next = withTitleDate(this.text, sectionDate);
    if (!next) return;
    this.saving = true;
    try {
      try {
        await writeTextFile(this.file, next, this.text);
      } catch (_e) {
        notify({
          title: "Couldn't update the title date",
          body: "board.md changed on disk — refreshed; try again.",
          level: "error",
        });
        this.refresh(cx);
        return;
      }
      this.text = next;
      this.data = parseBoard(next);
      this.mtime = Date.now();
      this.mtimeChecked = Date.now();
      this.readAt = Date.now();
      notify({
        title: "Title date updated",
        body: `updated ${sectionDate}`,
        level: "success",
        timeout: 2500,
      });
      cx.notify();
    } finally {
      this.saving = false;
    }
  }

  onKey(e, cx) {
    const m = e.modifiers || {};
    if (m.control || m.alt || m.platform) return;
    const k = String(e.key || "").toLowerCase();
    if (this.filterFocused) {
      if (k === "escape") {
        const ov = props()?.overlay;
        if (ov) closeOverlay(ov);
        else this.h.focus();
        cx.stop_propagation();
      }
      return;
    }
    if (k === "escape") {
      const ov = props()?.overlay;
      if (ov) closeOverlay(ov);
      else run("pane.go", { direction: "left" });
      cx.notify();
      cx.stop_propagation();
      return;
    }
    if (k === "1") {
      this.setPrefs({ view: "status" }, cx);
    } else if (k === "2") {
      this.setPrefs({ view: "frontier" }, cx);
    } else if (k === "3") {
      this.setPrefs({ view: "raw" }, cx);
    } else if (k === "a") {
      const opts = layoutOptions() || {};
      const on = this.prefs().activeOnly ?? opts.active_only === true;
      this.setPrefs({ activeOnly: !on }, cx);
    } else if (k === "c") {
      const opts = layoutOptions() || {};
      const on = this.prefs().compact ?? opts.compact === true;
      this.setPrefs({ compact: !on }, cx);
    } else if (k === "r") {
      this.refresh(cx);
      cx.stop_propagation();
      return;
    } else if (k === "o") {
      this.openPath(this.file);
      cx.stop_propagation();
      return;
    } else if (k === "y") {
      this.copySummary(cx);
      cx.stop_propagation();
      return;
    } else {
      return;
    }
    cx.notify();
    cx.stop_propagation();
  }

  chip(t, id, label, active, onClick, opts = {}) {
    const visible = opts.toggle ? (active ? `✓ ${label}` : label) : label;
    return h_flex()
      .id(id)
      .flex_none()
      .h(24)
      .px(8)
      .items_center()
      .rounded(6)
      .bg(active ? t.accent : t.surface)
      .border(1)
      .border_color(active ? t.accent : t.input)
      .text_size(11)
      .when(active, (e) => e.font_semibold())
      .text_color(active ? t.accent_foreground : t.muted)
      .cursor_pointer()
      .hover((s) =>
        active ? s.border_color(t.accent_foreground) : s.border_color(t.accent).text_color(t.foreground)
      )
      .focus((s) =>
        active
          ? s.border_color(t.accent_foreground)
          : s.bg(t.selected).text_color(t.foreground).border_color(t.accent)
      )
      .role(opts.role || "button")
      .accessibility_label(opts.label || (opts.toggle ? `${label}, ${active ? "on" : "off"}` : label))
      .when(opts.selected !== undefined, (e) => e.aria_selected(Boolean(opts.selected)))
      .when(opts.pressed !== undefined, (e) => e.pressed(Boolean(opts.pressed)))
      .when(Boolean(opts.tooltip), (e) => e.tooltip(opts.tooltip))
      .tab_index(0)
      .on_key_down((e, cx) => {
        if (isActivateKey(e.key)) {
          onClick(cx);
          cx.stop_propagation();
        }
      })
      .on_click((_e, cx) => onClick(cx))
      .child(visible);
  }

  toolBtn(t, id, label, accessible, tooltip, onClick) {
    return h_flex()
      .id(id)
      .flex_none()
      .h(24)
      .px(8)
      .items_center()
      .justify_center()
      .rounded(6)
      .bg(t.surface)
      .border(1)
      .border_color(t.input)
      .text_size(11)
      .text_color(t.muted)
      .cursor_pointer()
      .hover((s) => s.border_color(t.accent).text_color(t.foreground))
      .focus((s) => s.bg(t.selected).text_color(t.foreground).border_color(t.accent))
      .role("button")
      .accessibility_label(accessible)
      .tooltip(tooltip)
      .tab_index(0)
      .on_key_down((e, cx) => {
        if (isActivateKey(e.key)) {
          onClick(cx);
          cx.stop_propagation();
        }
      })
      .on_click((_e, cx) => onClick(cx))
      .child(label);
  }

  sectionHead(t, label, right) {
    return h_flex()
      .w_full()
      .items_center()
      .gap(8)
      .child(div().text_size(11).font_semibold().text_color(t.muted).child(label))
      .child(div().flex_1())
      .when(Boolean(right), (e) => e.child(div().text_size(11).text_color(t.muted).child(right)));
  }

  groupHeader(t, label, right, collapsed, onToggle) {
    return h_flex()
      .id(`gb-group-${label}`)
      .w_full()
      .items_center()
      .gap(8)
      .p(10)
      .rounded(8)
      .bg(t.surface)
      .border(1)
      .border_color(t.border)
      .cursor_pointer()
      .hover((s) => s.border_color(t.accent))
      .focus((s) => s.border_color(t.accent))
      .role("button")
      .accessibility_label(`${collapsed ? "Expand" : "Collapse"} frontier group ${label}`)
      .tooltip(`${collapsed ? "Expand" : "Collapse"} group ${label}`)
      .tab_index(0)
      .on_key_down((e, cx) => {
        if (isActivateKey(e.key)) {
          onToggle(cx);
          cx.stop_propagation();
        }
      })
      .on_click((_e, cx) => onToggle(cx))
      .child(div().text_size(11).font_semibold().text_color(t.muted).child(collapsed ? "▸" : "▾"))
      .child(div().flex_1().text_size(11).font_semibold().text_color(t.muted).child(label))
      .when(Boolean(right), (e) => e.child(div().text_size(11).text_color(t.muted).child(right)));
  }

  rich(t, id, text, size, color, full, bare = false) {
    const md = linkify(text, { bare });
    const wrap = () => (full ? div().w_full() : div());
    if (md.includes("](")) {
      const tv = TextView.markdown(id, md).selectable(true);
      return wrap()
        .text_size(size)
        .text_color(color)
        .child(full ? tv.w_full() : tv);
    }
    return wrap().text_size(size).text_color(color).child(text);
  }

  prNode(t, n, i) {
    const st = this.prCache()[n];
    let label;
    let col;
    if (!st || st.pending) {
      label = `PR #${n} · checking…`;
      col = t.muted;
    } else if (st.error) {
      label = `PR #${n} · status unavailable`;
      col = t.muted;
    } else {
      const ci = st.ci === "pass" ? "✓" : st.ci === "fail" ? "✗" : st.ci === "pending" ? "…" : "";
      const mergeBit =
        st.state === "OPEN" && st.merge && st.merge.toUpperCase() !== "CLEAN"
          ? ` · ${st.merge.toLowerCase()}`
          : "";
      label = `PR #${n} · ${st.state.toLowerCase()}${mergeBit}${ci ? ` · checks ${ci}` : ""}`;
      col =
        st.state === "MERGED"
          ? t.done
          : st.state === "OPEN"
            ? st.ci === "fail" ||
              ["BLOCKED", "DIRTY", "BEHIND"].includes(st.merge.toUpperCase())
              ? t.blocked
              : t.working
            : t.muted;
    }
    const url = PR_URL(n);
    return h_flex()
      .id(`gb-pr-${i}-${n}`)
      .flex_none()
      .h(24)
      .px(8)
      .items_center()
      .rounded(6)
      .bg(t.canvas)
      .border(1)
      .border_color(t.input)
      .text_size(11)
      .font_semibold()
      .text_color(col)
      .cursor_pointer()
      .hover((s) => s.border_color(t.accent).text_color(t.foreground))
      .focus((s) => s.bg(t.selected).text_color(t.foreground).border_color(t.accent))
      .role("link")
      .accessibility_label(`Open PR #${n} on GitHub`)
      .tooltip(`Open PR #${n} on GitHub`)
      .tab_index(0)
      .on_key_down((e, cx) => {
        if (isActivateKey(e.key)) {
          this.openUrl(url);
          cx.stop_propagation();
        }
      })
      .on_click(() => this.openUrl(url))
      .child(label);
  }

  trackCard(t, r, i, agent, compact) {
    const kindCol = tone(t, r.kind);
    const liveCol = agent ? tone(t, agent.status) : null;
    const prs = r.prs || [];
    const blockedKind = r.kind === "blocked";
    const blockedLive = agent?.status === "blocked";
    const badgeRich = this.rich(t, `gb-badge-${i}`, r.badge, 11, kindCol, false).font_semibold();
    const badgeWrap = blockedKind ? div().bg(t.canvas).px(5).py(2).rounded(4).child(badgeRich) : badgeRich;
    const liveAge = agent?.since ? ageOf(Date.now() - agent.since) : "";
    const liveText = agent
      ? `● ${agent.status} ${agent.address}${liveAge ? ` · ${liveAge}` : ""}`
      : "";
    if (compact) {
      const liveEl = agent
        ? div()
            .flex_none()
            .text_size(11)
            .font_semibold()
            .text_color(liveCol)
            .when(blockedLive, (e) => e.bg(t.canvas).px(5).py(2).rounded(4))
            .child(`● ${agent.status} ${agent.address}`)
        : null;
      return h_flex()
        .id(`gb-track-${i}`)
        .items_center()
        .gap(8)
        .w_full()
        .p(8)
        .rounded(8)
        .bg(t.surface)
        .border(1)
        .border_color(t.border)
        .child(dot(kindCol, 8))
        .child(
          div()
            .flex_1()
            .min_w(0)
            .truncate()
            .text_size(12)
            .font_semibold()
            .text_color(t.foreground)
            .child(r.title)
        )
        .when(Boolean(r.badge), (e) => e.child(badgeWrap.flex_none()))
        .when(Boolean(agent), (e) => e.child(liveEl))
        .when(Boolean(agent), (e) =>
          e.child(
            this.toolBtn(
              t,
              `gb-focus-${i}`,
              "Focus",
              `Focus agent ${agent.address}`,
              `Focus ${agent.address} in herdr`,
              () => run("agent.focus", { terminal: agent.address })
            )
          )
        );
    }
    const presence = agent
      ? `${agent.space_name} / ${agentLabel(agent)}${agent.focused ? " · focused" : ""}${agent.pinned ? " · pinned" : ""}`
      : "";
    const liveRow = agent
      ? h_flex()
          .items_center()
          .gap(8)
          .w_full()
          .child(
            div()
              .text_size(11)
              .font_semibold()
              .text_color(liveCol)
              .when(blockedLive, (e) => e.bg(t.canvas).px(5).py(2).rounded(4))
              .child(liveText)
          )
          .child(div().flex_1())
          .child(
            this.toolBtn(
              t,
              `gb-focus-${i}`,
              "Focus",
              `Focus agent ${agent.address}`,
              `Focus ${agent.address} in herdr`,
              () => run("agent.focus", { terminal: agent.address })
            )
          )
      : null;
    return v_flex()
      .id(`gb-track-${i}`)
      .w_full()
      .gap(4)
      .p(12)
      .rounded(8)
      .bg(t.surface)
      .border(1)
      .border_color(t.border)
      .child(div().text_size(13).font_semibold().text_color(t.foreground).child(r.title))
      .when(Boolean(r.badge) || Boolean(agent), (e) =>
        e.child(
          h_flex()
            .items_center()
            .gap(8)
            .w_full()
            .when(Boolean(r.badge), (x) => x.child(badgeWrap))
            .when(Boolean(agent), (x) => x.child(liveRow))
        )
      )
      .when(prs.length > 0, (e) =>
        e.child(
          h_flex()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(prs.map((n) => this.prNode(t, n, i)))
        )
      )
      .when(Boolean(agent), (e) => e.child(div().text_size(11).text_color(t.muted).truncate().child(presence)))
      .when(Boolean(r.meta), (e) => e.child(div().text_size(11).text_color(t.muted).child(r.meta)))
      .when(Boolean(r.detail), (e) => {
        const collapsible = r.kind === "done";
        const expanded = this.prefs().expanded || {};
        const open = !collapsible || Boolean(expanded[r.title]);
        const rows = [];
        if (collapsible) {
          rows.push(
            this.toolBtn(
              t,
              `gb-detail-toggle-${i}`,
              open ? "Hide details" : "Details",
              `${open ? "Hide" : "Show"} details for ${r.title}`,
              open ? "Hide merged track details" : "Show merged track details",
              (cx) => {
                const next = { ...(this.prefs().expanded || {}) };
                if (open) delete next[r.title];
                else next[r.title] = true;
                this.setPrefs({ expanded: next }, cx);
              }
            )
          );
        }
        if (open) rows.push(this.rich(t, `gb-detail-${i}`, r.detail, 12, t.muted, true));
        return e.child(v_flex().w_full().gap(4).items_start().children(rows));
      });
  }

  frontierCard(t, r, key) {
    const kind = r.kind || "blocked";
    const merged = kind === "merged";
    const complete = kind === "complete";
    const ready = kind === "ready";
    const blocked = kind === "blocked";
    const terminal = merged || complete;
    const col = merged ? t.muted : terminal || ready ? t.done : t.blocked;
    const readyNote = ready
      ? String(r.blockedBy || "")
          .replace(/^none\b\s*(?:[—–-]\s*)?/i, "")
          .replace(/^[—–-]\s*/, "")
          .trim()
      : "";
    const statusText = terminal
      ? r.blockedBy
      : ready
        ? readyNote
          ? `ready · ${readyNote}`
          : "ready"
        : `blocked by ${r.blockedBy}`;
    const openable = /[/\\]/.test(r.ticket);
    const statusEl = this.rich(t, `gb-frontier-status-${key}`, statusText, 11, col, false, merged).font_semibold();
    const statusWrap = blocked ? div().bg(t.canvas).px(5).py(2).rounded(4).self_start().child(statusEl) : statusEl;
    return h_flex()
      .id(`gb-frontier-${key}`)
      .items_start()
      .gap(8)
      .w_full()
      .p(10)
      .rounded(8)
      .bg(t.surface)
      .border(1)
      .border_color(t.border)
      .child(dot(col, 8))
      .child(
        v_flex()
          .flex_1()
          .min_w(0)
          .gap(4)
          .child(
            div()
              .text_size(12)
              .font_semibold()
              .text_color(terminal ? t.muted : t.foreground)
              .truncate()
              .child(r.ticket)
          )
          .when(Boolean(r.backlog), (e) =>
            e.child(div().text_size(11).text_color(t.muted).child(r.backlog))
          )
          .child(statusWrap)
      )
      .when(openable, (e) =>
        e.child(
          this.toolBtn(
            t,
            `gb-frontier-open-${key}`,
            "Open",
            `Open ticket file ${r.ticket}`,
            "Open ticket file in editor",
            () => this.openPath(`${this.dir()}/${r.ticket.replace(/\\/g, "/")}`)
          )
        )
      );
  }

  agentCard(t, a, track) {
    const col = tone(t, a.status);
    const blocked = a.status === "blocked";
    const liveAge = a.since ? ageOf(Date.now() - a.since) : "";
    const statusEl = div().text_size(11).font_semibold().text_color(col).child(a.status);
    const statusWrap = blocked ? div().bg(t.canvas).px(5).py(2).rounded(4).child(statusEl) : statusEl;
    return h_flex()
      .id(`gb-agent-${a.address}`)
      .items_center()
      .gap(8)
      .w_full()
      .p(10)
      .rounded(8)
      .bg(t.surface)
      .border(1)
      .border_color(t.border)
      .cursor_pointer()
      .hover((s) => s.border_color(t.accent))
      .focus((s) => s.border_color(t.accent))
      .role("button")
      .accessibility_label(`Focus agent ${agentLabel(a)} (${a.status})`)
      .tooltip(`Focus agent ${a.address}`)
      .tab_index(0)
      .on_key_down((e, cx) => {
        if (isActivateKey(e.key)) {
          run("agent.focus", { terminal: a.address });
          cx.stop_propagation();
        }
      })
      .on_click(() => run("agent.focus", { terminal: a.address }))
      .child(dot(col, 8))
      .child(
        v_flex()
          .flex_1()
          .min_w(0)
          .gap(2)
          .child(
            div()
              .text_size(12)
              .font_semibold()
              .text_color(t.foreground)
              .truncate()
              .child(agentLabel(a))
          )
          .child(
            div()
              .text_size(11)
              .text_color(t.muted)
              .truncate()
              .child(
                `${a.space_name} · ${a.address}${a.focused ? " · focused" : ""}${a.pinned ? " · pinned" : ""}`
              )
          )
          .when(Boolean(track), (e) =>
            e.child(div().text_size(11).text_color(t.muted).truncate().child(`↳ ${track}`))
          )
      )
      .child(
        v_flex()
          .flex_none()
          .items_end()
          .gap(2)
          .child(statusWrap)
          .when(Boolean(liveAge), (e) => e.child(div().text_size(11).text_color(t.muted).child(liveAge)))
      );
  }

  header(t, d, view, activeOnly, compact) {
    const updated = d?.updated || "";
    const sectionDate = d?.sectionDate || "";
    const hasSaved = Object.keys(this.prefs()).length > 0;
    const dateMismatch = Boolean(updated && sectionDate && updated !== sectionDate);
    const missingTitleDate = Boolean(d?.title && !updated && sectionDate);
    const dateNeedsFix = dateMismatch || missingTitleDate;
    const dateText = dateMismatch
      ? `Update title: ${updated.slice(5)} → ${sectionDate.slice(5)}`
      : missingTitleDate
        ? `Add title date: ${sectionDate.slice(5)}`
        : updated
          ? `updated ${updated}`
          : "";
    const dateHint = dateMismatch
      ? `Board title says updated ${updated}; the newest section is ${sectionDate}. Update the title date.`
      : missingTitleDate
        ? `Board title has no (updated YYYY-MM-DD); the newest section is ${sectionDate}. Add the title date.`
        : updated
          ? `Board says updated ${updated}`
          : "";
    const viewChip = (id, label, v, hotkey) =>
      this.chip(
        t,
        id,
        label,
        view === v,
        (cx) => this.setPrefs({ view: v }, cx),
        { role: "tab", selected: view === v, label: `${label} view`, tooltip: `${label} view (${hotkey})` }
      );
    return v_flex()
      .w_full()
      .flex_none()
      .bg(t.chrome)
      .border_b(1)
      .border_color(t.border)
      .child(
        h_flex()
          .w_full()
          .px(12)
          .pt(8)
          .pb(4)
          .gap(8)
          .items_center()
          .child(dot(t.accent, 8))
          .child(div().text_size(14).font_semibold().text_color(t.foreground).child("glogger board"))
          .child(div().flex_1())
          .child(this.toolBtn(t, "gb-open", "Open", "Open board.md in editor", "Open board.md in editor (o)", () => this.openPath(this.file)))
          .child(this.toolBtn(t, "gb-copy", "Copy", "Copy board summary", "Copy track summary (y)", (cx) => this.copySummary(cx)))
          .child(this.toolBtn(t, "gb-refresh", "↻", "Refresh board", "Refresh now (r)", (cx) => this.refresh(cx)))
      )
      .when(Boolean(dateText) || hasSaved, (e) =>
        e.child(
          h_flex()
            .w_full()
            .px(12)
            .pb(4)
            .gap(8)
            .items_center()
            .when(Boolean(dateText), (x) =>
              x.child(
                div()
                  .text_size(11)
                  .text_color(dateNeedsFix ? t.blocked : t.muted)
                  .tooltip(dateHint)
                  .child(dateText)
              )
            )
            .when(dateNeedsFix || hasSaved, (x) =>
              x
                .child(div().flex_1())
                .when(dateNeedsFix, (y) =>
                  y.child(
                    this.toolBtn(
                      t,
                      "gb-fix-date",
                      "Fix",
                      dateMismatch
                        ? "Update the board title date"
                        : "Add the board title date",
                      "Write the newest section date into the board.md title line",
                      (cx) => this.fixTitleDate(cx)
                    )
                  )
                )
                .when(hasSaved, (y) =>
                  y.child(
                    this.toolBtn(
                      t,
                      "gb-reset-prefs",
                      "Look defaults",
                      "Use Look defaults",
                      "Clear saved view, filter, expanded-detail overrides; fall back to Settings → Look board options",
                      (cx) => this.resetPrefs(cx)
                    )
                  )
                )
            )
        )
      )
      .child(
        h_flex()
          .w_full()
          .px(12)
          .pb(8)
          .pt(2)
          .gap(8)
          .items_center()
          .flex_wrap()
          .child(
            h_flex()
              .items_center()
              .gap(4)
              .role("tab_list")
              .accessibility_label("Board views")
              .child(viewChip("gb-chip-status", "Status", "status", "1"))
              .child(viewChip("gb-chip-frontier", "Frontier", "frontier", "2"))
              .child(viewChip("gb-chip-raw", "Raw", "raw", "3"))
          )
          .child(div().flex_1())
          .child(
            this.chip(
              t,
              "gb-chip-active",
              "Active only",
              activeOnly,
              (cx) => this.setPrefs({ activeOnly: !activeOnly }, cx),
              {
                toggle: true,
                pressed: activeOnly,
                label: `Active only, ${activeOnly ? "on" : "off"}`,
                tooltip: "Hide merged tracks and rows (a)",
              }
            )
          )
          .child(
            this.chip(
              t,
              "gb-chip-compact",
              "Compact",
              compact,
              (cx) => this.setPrefs({ compact: !compact }, cx),
              {
                toggle: true,
                pressed: compact,
                label: `Compact cards, ${compact ? "on" : "off"}`,
                tooltip: "One-line track cards (c)",
              }
            )
          )
      );
  }

  render(cx) {
    const t = theme();
    const d = this.data;
    const live = agents();
    const join = d ? matchLive(d.rows, live, terminals()) : { rowAgents: [], links: new Map() };
    const liveSummary = ["working", "blocked", "done", "idle"]
      .map((s) => [s, live.filter((a) => a.status === s).length])
      .filter(([, n]) => n > 0)
      .map(([s, n]) => `${n} ${s}`)
      .join(" · ");

    if (!checking()) {
      this.updateTitle(d, live);
      this.checkFlips(d, live, join);
    }

    const prefs = this.prefs();
    const opts = layoutOptions() || {};
    const defaultView = ["status", "frontier", "raw"].includes(opts.default_view)
      ? opts.default_view
      : "status";
    const view = ["status", "frontier", "raw"].includes(prefs.view) ? prefs.view : defaultView;
    const activeOnly = typeof prefs.activeOnly === "boolean" ? prefs.activeOnly : opts.active_only === true;
    const compact = typeof prefs.compact === "boolean" ? prefs.compact : opts.compact === true;

    let body;
    if (this.text === null && this.error) {
      body = v_flex()
        .p(12)
        .gap(8)
        .child(div().text_size(13).font_semibold().text_color(t.blocked).child("Can't read board.md"))
        .child(div().text_size(12).text_color(t.muted).child(this.error));
    } else if (this.text === null) {
      body = v_flex().p(12).gap(8).child(div().text_size(12).text_color(t.muted).child("Reading board.md…"));
    } else if (view === "raw") {
      body = v_flex()
        .w_full()
        .p(12)
        .gap(8)
        .when(Boolean(this.error), (e) =>
          e.child(
            div()
              .text_size(11)
              .text_color(t.blocked)
              .child(`Couldn't refresh — showing last read. ${this.error}`)
          )
        )
        .child(
          div()
            .w_full()
            .text_size(12)
            .child(TextView.markdown("gb-raw", this.text).w_full().selectable(true))
        );
    } else if (!d || (!d.rows.length && !d.nextAction && !(d.frontier || []).length)) {
      body = v_flex()
        .w_full()
        .p(12)
        .gap(8)
        .when(Boolean(this.error), (e) =>
          e.child(
            div()
              .text_size(11)
              .text_color(t.blocked)
              .child(`Couldn't refresh — showing last read. ${this.error}`)
          )
        )
        .child(
          div()
            .w_full()
            .text_size(12)
            .child(TextView.markdown("gb-raw-fallback", this.text).w_full().selectable(true))
        );
    } else if (view === "frontier") {
      const filterText = String(prefs.frontierFilter || "").trim();
      const terms = filterText.toLowerCase().split(/\s+/).filter(Boolean);
      const matches = (r) => {
        if (!terms.length) return true;
        const hay = `${r.ticket} ${r.backlog} ${r.blockedBy}`.toLowerCase();
        return terms.every((term) => hay.includes(term));
      };
      const collapsedMap = prefs.collapsed || {};
      const groups = (d.frontier || [])
        .map((g) => {
          const base = activeOnly
            ? g.rows.filter((r) => !/^\s*(merged|done)\b/i.test(r.blockedBy || ""))
            : g.rows;
          const rows = base.filter(matches);
          return { label: g.label, rows, total: base.length };
        })
        .filter((g) => g.rows.length);
      const parts = [];
      if (this.error) {
        parts.push(
          div().text_size(11).text_color(t.blocked).child(`Couldn't refresh — showing last read. ${this.error}`)
        );
      }
      if (this.filterInput && !this.filterFocused) {
        const want = String(prefs.frontierFilter || "");
        if (this.filterInput.value() !== want) this.filterInput.set_value(want);
      }
      if (this.filterInput) {
        parts.push(
          h_flex()
            .w_full()
            .gap(8)
            .items_center()
            .child(div().text_size(11).text_color(t.muted).child("Filter"))
            .child(
              div()
                .flex_1()
                .min_w(0)
                .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
                .child(
                  Input.new(this.filterInput)
                    .w_full()
                    .h(28)
                    .px(8)
                    .gap(6)
                    .items_center()
                    .rounded(6)
                    .border(1)
                    .border_color(this.filterFocused ? t.accent : t.input)
                    .bg(t.surface)
                    .text_size(12)
                    .text_color(t.foreground)
                    .accessibility_label("Filter frontier rows")
                )
            )
            .when(Boolean(filterText), (x) =>
              x.child(
                this.toolBtn(t, "gb-filter-clear", "Clear", "Clear frontier filter", "Clear the frontier filter", (cx) => {
                  if (this.filterInput) this.filterInput.set_value("");
                  this.setPrefs({ frontierFilter: "" }, cx);
                })
              )
            )
        );
      }
      if (groups.length) {
        groups.forEach((g, gi) => {
          const collapsed = Boolean(collapsedMap[g.label]);
          const right =
            g.rows.length !== g.total ? `${g.rows.length} of ${g.total}` : String(g.rows.length);
          const children = [
            this.groupHeader(t, g.label, right, collapsed, (cx) => {
              const next = { ...(this.prefs().collapsed || {}) };
              if (collapsed) delete next[g.label];
              else next[g.label] = true;
              this.setPrefs({ collapsed: next }, cx);
            }),
          ];
          if (!collapsed) {
            children.push(
              v_flex()
                .w_full()
                .gap(8)
                .children(g.rows.map((r, ri) => this.frontierCard(t, r, `${gi}-${ri}`)))
            );
          }
          parts.push(v_flex().w_full().gap(8).children(children));
        });
      } else {
        parts.push(
          div()
            .text_size(12)
            .text_color(t.muted)
            .child(
              terms.length
                ? `No frontier rows match “${filterText}”. Clear the filter to see all.`
                : activeOnly && (d.frontier || []).length > 0
                  ? "No active frontier rows — all merged or done. Turn off Active only to show them."
                  : "No frontier tables in board.md yet."
            )
        );
      }
      body = v_flex().w_full().gap(16).p(12).children(parts);
    } else {
      const parts = [];
      if (this.error) {
        parts.push(
          div().text_size(11).text_color(t.blocked).child(`Couldn't refresh — showing last read. ${this.error}`)
        );
      }
      const rows = [];
      d.rows.forEach((r, i) => {
        if (activeOnly && r.kind === "done") return;
        rows.push({ r, i, agent: join.rowAgents[i] });
      });
      if (d.rows.length) {
        const trackSection = [];
        trackSection.push(
          this.sectionHead(
            t,
            "Tracks",
            rows.length !== d.rows.length ? `${rows.length} of ${d.rows.length}` : String(rows.length)
          )
        );
        if (d.tracksHeading) {
          trackSection.push(
            div().text_size(11).text_color(t.muted).child(shortHeading(d.tracksHeading))
          );
        }
        if (rows.length) {
          trackSection.push(
            v_flex()
              .w_full()
              .gap(8)
              .children(rows.map(({ r, i, agent }) => this.trackCard(t, r, i, agent, compact)))
          );
        } else {
          trackSection.push(
            div()
              .text_size(12)
              .text_color(t.muted)
              .child("All tracks are merged. Turn off Active only to show them.")
          );
        }
        parts.push(v_flex().w_full().gap(8).children(trackSection));
      }
      if (d.nextAction) {
        parts.push(
          v_flex()
            .w_full()
            .gap(8)
            .child(this.sectionHead(t, "Next action", ""))
            .child(
              div()
                .w_full()
                .text_size(12)
                .child(TextView.markdown("gb-next", linkify(d.nextAction)).w_full().selectable(true))
            )
        );
      }
      parts.push(
        v_flex()
          .w_full()
          .gap(8)
          .child(this.sectionHead(t, "Live agents", liveSummary))
          .when(live.length > 0, (e) =>
            e.child(
              v_flex()
                .w_full()
                .gap(8)
                .children(live.map((a) => this.agentCard(t, a, join.links.get(a.address))))
            )
          )
          .when(live.length === 0, (e) =>
            e.child(div().text_size(12).text_color(t.muted).child("No agents are reporting status."))
          )
      );
      body = v_flex().w_full().gap(16).p(12).children(parts);
    }

    const shortPath = this.file.split(/[\\/]/).slice(-2).join("/");
    const age = this.mtime ? ageOf(Date.now() - this.mtime) : "";
    const stale = this.mtime ? Date.now() - this.mtime > STALE_MS : false;
    const footer = h_flex()
      .w_full()
      .flex_none()
      .px(12)
      .py(6)
      .gap(8)
      .items_center()
      .border_t(1)
      .border_color(t.border)
      .bg(t.chrome)
      .child(div().text_size(11).text_color(t.muted).truncate().child(shortPath))
      .child(div().flex_1())
      .when(Boolean(age), (e) =>
        e.child(
          div()
            .text_size(11)
            .text_color(stale ? t.blocked : t.muted)
            .child(stale ? `stale · edited ${age} ago` : `edited ${age} ago`)
        )
      )
      .when(Boolean(this.readAt), (e) =>
        e.child(div().text_size(11).text_color(t.muted).child(`read ${clockOf(this.readAt)}`))
      );

    const focused = Boolean(this.h && this.h.is_focused());
    return v_flex()
      .id("glogger-board-root")
      .track_focus(this.h)
      .on_key_down((e, cx) => this.onKey(e, cx))
      .on_mouse_down("left", (_e, cx) => {
        if (this.h && !this.h.is_focused()) {
          this.h.focus();
          cx.notify();
        }
      })
      .size_full()
      .min_w(0)
      .bg(t.canvas)
      .overflow_hidden()
      .border(1)
      .border_color(focused ? t.accent : t.border)
      .child(this.header(t, d, view, activeOnly, compact))
      .child(v_flex().flex_1().min_h(0).min_w(0).w_full().overflow_y_scrollbar().child(body))
      .child(footer);
  }
}
