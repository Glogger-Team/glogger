// agent-board-personal: theme-aware agent kanban (copy of the shipped `board` mod).
// Adds readable titles (board.md join, ticket labels, pane/title/tab name), a
// working space filter, per-column collapse, blocked highlights, and an overlay
// size so `mod.open --name agent-board-personal` is usable from any layout.
// Contrast on dracula: foreground 11.1, muted 5.4 on surface; blocked text only
// on a canvas pill (5.2:1) because blocked is 3.8:1 on surface.
import { View, div, svg, image } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import {
  agents,
  checking,
  closeOverlay,
  nextCommand,
  panes,
  props,
  readTextFile,
  run,
  setAgentOrder,
  setShared,
  shared,
  spaces,
  terminals,
  theme,
  watchFolder,
} from "herdr";
import { matchLive, parseBoard } from "./parse.js";

const DEFAULT_FILE = "F:/ProjectGorgon/glogger/.scratch/board.md";
const PREFS_KEY = "agentBoard.prefs";
const STATES = [
  { key: "blocked", label: "Needs you" },
  { key: "working", label: "Working" },
  { key: "done", label: "Done" },
  { key: "idle", label: "Idle" },
];

function tone(t, key) {
  if (key === "blocked") return t.blocked;
  if (key === "working") return t.working;
  if (key === "done") return t.done;
  return t.muted;
}

function ageOf(ms) {
  if (!Number.isFinite(ms) || ms < 0) return "<1m";
  const mins = Math.floor(ms / 60000);
  if (mins < 1) return "<1m";
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h`;
  return `${Math.floor(hours / 24)}d`;
}

const dot = (color, size = 7) => div().size(size).rounded(size).bg(color).flex_none();

export default class AgentBoardPersonal extends View {
  init(_p, cx) {
    this.file = props()?.file || DEFAULT_FILE;
    this.boardText = null;
    this.data = null;
    this.boardError = null;
    this.loading = false;
    this.watch = null;
    this.closed = false;
    this.observed = {};
    this.h = cx.focus_handle();
    if (checking()) return;
    this.refresh(cx);
    this.timers = [
      cx.timer.every(2000, (cx) => {
        if (this.closed) return;
        this.refresh(cx);
      }),
      cx.timer.every(30000, (cx) => {
        if (this.closed) return;
        cx.notify();
      }),
    ];
    const dir = this.dir();
    if (/[\\/]\.scratch$/i.test(dir)) {
      cx.spawn(async (cx) => {
        for (;;) {
          let paths = [];
          try {
            this.watch = watchFolder(dir);
            paths = await this.watch;
          } catch (_e) {
            break;
          }
          if (this.closed) break;
          if (!Array.isArray(paths)) break;
          this.refresh(cx);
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
  }

  dir() {
    const f = this.file.replace(/\\/g, "/");
    const i = f.lastIndexOf("/");
    return i >= 0 ? f.slice(0, i) : ".";
  }

  prefs() {
    const p = shared(PREFS_KEY);
    return p && typeof p === "object" && !Array.isArray(p) ? p : {};
  }

  setPrefs(patch, cx) {
    if (checking()) return;
    setShared(PREFS_KEY, { ...this.prefs(), ...patch });
    if (cx) cx.notify();
  }

  toggleCollapse(key, cx) {
    const cur = { ...(this.prefs().collapsed || {}) };
    if (cur[key]) delete cur[key];
    else cur[key] = true;
    this.setPrefs({ collapsed: cur }, cx);
  }

  toggleSpace(cx) {
    const next = this.prefs().spaceFilter === "active" ? "all" : "active";
    this.setPrefs({ spaceFilter: next }, cx);
  }

  refresh(cx) {
    if (this.loading) return;
    this.loading = true;
    cx.spawn(async (cx) => {
      let text = null;
      let error = null;
      try {
        text = await readTextFile(this.file);
      } catch (e) {
        error = e?.message ? String(e.message) : String(e);
      }
      this.loading = false;
      if (error) {
        this.boardError = error;
        cx.notify();
        return;
      }
      this.boardError = null;
      if (text !== this.boardText) {
        this.boardText = text;
        this.data = text ? parseBoard(text) : null;
      }
      cx.notify();
    });
  }

  onKey(e, cx) {
    const m = e.modifiers || {};
    if (m.control || m.alt || m.platform) return;
    const k = String(e.key || "").toLowerCase();
    if (k === "escape") {
      const ov = props()?.overlay;
      if (ov) closeOverlay(ov);
      else run("pane.go", { direction: "left" });
      cx.stop_propagation();
      return;
    }
    if (k === "s") {
      this.toggleSpace(cx);
    } else if (k === "1" || k === "2" || k === "3" || k === "4") {
      this.toggleCollapse(STATES[Number(k) - 1].key, cx);
    } else {
      return;
    }
    cx.stop_propagation();
  }

  icon(program, t, size = 15) {
    if (program?.icon) {
      return program.tint
        ? svg(program.icon).size(size).flex_none().text_color(t.foreground)
        : image(program.icon).size(size).flex_none();
    }
    return div().size(size).rounded(4).bg(t.accent).flex_none();
  }

  labelOf(term) {
    const labels = term?.labels && typeof term.labels === "object" ? term.labels : {};
    if (labels.ticket !== undefined && String(labels.ticket).trim() !== "") {
      const raw = String(labels.ticket).trim();
      const num = raw.replace(/^ticket[\s:_#-]*/i, "").replace(/^0+(?=\d)/, "");
      return { ticket: num ? `ticket ${num}` : raw, agent: labels.agent ? String(labels.agent) : null };
    }
    if (labels.agent) return { ticket: null, agent: String(labels.agent) };
    return { ticket: null, agent: null };
  }

  cardTitle(a, term, row) {
    if (row?.title) return row.title;
    const { ticket, agent } = this.labelOf(term);
    if (ticket) return ticket;
    if (agent) return agent;
    if (a.pane_name) return a.pane_name;
    const title = String(a.title || "").trim();
    const generic = !title || title === a.address || title === a.tab_name || title === a.space_name;
    if (!generic && title.length <= 48) return title;
    const tab = String(a.tab_name || "");
    if (tab && !/^\d+$/.test(tab)) return tab;
    return a.program?.name ? `${a.program.name} ${a.address}` : a.address;
  }

  chipBtn(t, id, label, active, accessible, tooltip, onClick) {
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
      .hover((s) => (active ? s.border_color(t.accent_foreground) : s.border_color(t.accent).text_color(t.foreground)))
      .focus((s) =>
        active ? s.border_color(t.accent_foreground) : s.bg(t.selected).text_color(t.foreground).border_color(t.accent)
      )
      .role("button")
      .accessibility_label(accessible)
      .tooltip(tooltip)
      .pressed(Boolean(active))
      .tab_index(0)
      .on_key_down((e, cx) => {
        const k = String(e.key || "");
        if (k === "enter" || k === " " || k === "space") {
          onClick(cx);
          cx.stop_propagation();
        }
      })
      .on_click((_e, cx) => onClick(cx))
      .child(label);
  }

  card(t, a, row, term) {
    const stateCol = tone(t, a.status);
    const blocked = a.status === "blocked";
    const title = this.cardTitle(a, term, row);
    const { ticket } = this.labelOf(term);
    const since = Number.isFinite(a.since) && a.since ? a.since : null;
    const seen = this.observed[a.address];
    if (!since && (!seen || seen.status !== a.status)) {
      this.observed[a.address] = { status: a.status, at: Date.now() };
    }
    const fallbackAt = this.observed[a.address]?.at ?? Date.now();
    const elapsed = `${ageOf(Date.now() - (since || fallbackAt))} observed`;
    const metaParts = [a.space_name];
    if (ticket) metaParts.push(ticket);
    if (row?.badge) metaParts.push(row.badge);
    const meta = metaParts.filter(Boolean).join(" · ");
    const pill = blocked
      ? div().flex_none().bg(t.canvas).px(5).py(1).rounded(4).text_size(10).font_semibold().text_color(t.blocked).child("needs you")
      : null;
    return h_flex()
      .id(`ab-card-${a.address}`)
      .w_full()
      .flex_none()
      .rounded(8)
      .overflow_hidden()
      .bg(t.surface)
      .border(1)
      .border_color(blocked ? t.blocked : t.border)
      .cursor_pointer()
      .hover((s) => s.border_color(t.accent))
      .focus((s) => s.border_color(t.accent))
      .role("button")
      .accessibility_label(`Focus agent ${title} (${a.status})`)
      .tooltip(`Focus ${a.address} in herdr`)
      .tab_index(0)
      .on_key_down((e, cx) => {
        const k = String(e.key || "");
        if (k === "enter" || k === " " || k === "space") {
          run("agent.focus", { terminal: a.address });
          cx.stop_propagation();
        }
      })
      .on_click(() => run("agent.focus", { terminal: a.address }))
      .child(div().w(3).flex_none().self_stretch().bg(stateCol))
      .child(
        v_flex()
          .flex_1()
          .min_w(0)
          .px(10)
          .py(8)
          .gap(4)
          .child(
            h_flex()
              .items_center()
              .gap(6)
              .text_size(10)
              .text_color(t.muted)
              .child(this.icon(a.program, t, 14))
              .child(div().truncate().child(a.program?.name || "agent"))
              .when(blocked, (e) => e.child(pill))
              .child(div().flex_1())
              .child(div().flex_none().child(a.address))
          )
          .child(div().text_size(13).font_semibold().text_color(t.foreground).truncate().child(title))
          .child(
            h_flex()
              .items_center()
              .gap(8)
              .text_size(10)
              .text_color(t.muted)
              .child(div().truncate().child(meta))
              .child(div().flex_1())
              .child(div().flex_none().child(elapsed))
          )
      );
  }

  columnHeader(t, state, count, collapsed, cx) {
    const col = tone(t, state.key);
    return h_flex()
      .id(`ab-col-${state.key}`)
      .w_full()
      .flex_none()
      .h(24)
      .px(4)
      .items_center()
      .gap(6)
      .rounded(6)
      .cursor_pointer()
      .hover((s) => s.bg(t.surface))
      .focus((s) => s.bg(t.selected))
      .role("button")
      .accessibility_label(`${collapsed ? "Expand" : "Collapse"} ${state.label} column`)
      .tooltip(`${collapsed ? "Expand" : "Collapse"} ${state.label} column`)
      .tab_index(0)
      .on_key_down((e, cx) => {
        const k = String(e.key || "");
        if (k === "enter" || k === " " || k === "space") {
          this.toggleCollapse(state.key, cx);
          cx.stop_propagation();
        }
      })
      .on_click((_e, cx) => this.toggleCollapse(state.key, cx))
      .child(div().text_size(11).text_color(t.muted).child(collapsed ? "▸" : "▾"))
      .child(dot(col, 8))
      .child(div().text_size(13).font_semibold().text_color(t.foreground).child(state.label))
      .child(
        div()
          .px(5)
          .py(1)
          .rounded(4)
          .bg(t.canvas)
          .text_size(10)
          .font_semibold()
          .text_color(col)
          .child(String(count))
      );
  }

  render(cx) {
    const t = theme();
    if (checking()) {
      return v_flex().size_full().bg(t.canvas);
    }
    const role = props()?.role;
    const list = agents();
    const active = spaces().find((s) => s.active);
    if (role === "header") {
      return v_flex()
        .size_full()
        .bg(t.surface)
        .px(26)
        .justify_center()
        .gap(12)
        .child(
          h_flex()
            .items_center()
            .gap(10)
            .child(
              h_flex()
                .gap(3)
                .items_center()
                .children([17, 12, 20].map((h) => div().w(5).h(h).rounded(2).bg(t.accent)))
            )
            .child(div().text_size(20).font_semibold().text_color(t.foreground).child(active?.name ?? "Project board"))
            .child(div().text_size(19).text_color(t.border).child("/"))
            .child(div().text_size(14).text_color(t.muted).child("Agent board"))
            .child(div().flex_1())
            .child(
              div().text_size(11).text_color(t.muted).child(`${list.length} agents across ${spaces().length} spaces`)
            )
        );
    }
    if (role === "terminals") {
      const tab = active?.tabs.find((x) => x.active);
      return h_flex()
        .size_full()
        .px(16)
        .items_center()
        .gap(8)
        .bg(t.surface)
        .child(dot(t.accent))
        .child(div().text_size(12).font_semibold().text_color(t.foreground).child("Live workspace"))
        .child(div().text_size(11).text_color(t.muted).child(`${active?.name ?? ""} / ${tab?.name ?? ""}`))
        .child(div().flex_1())
        .child(div().text_size(10).text_color(t.muted).child("TERMINALS"));
    }
    if (role === "pane") {
      const p = panes().find((x) => x.pane === props().pane);
      return h_flex()
        .size_full()
        .px(13)
        .items_center()
        .gap(7)
        .bg(t.chrome)
        .border_b(1)
        .border_color(t.border)
        .child(this.icon(p?.program, t, 14))
        .child(div().text_size(11).text_color(t.foreground).child(p?.program?.name ?? "Terminal"))
        .child(div().flex_1())
        .child(dot(tone(t, p?.status), 6));
    }

    setAgentOrder(
      STATES.flatMap((s) => list.filter((a) => a.status === s.key).map((a) => a.address))
    );

    const prefs = this.prefs();
    const spaceFilter = prefs.spaceFilter === "active" ? "active" : "all";
    const collapsedMap = prefs.collapsed || {};
    const termMap = new Map();
    for (const term of terminals()) {
      if (term?.address && !termMap.has(term.address)) termMap.set(term.address, term);
    }
    const rows = this.data?.rows || [];
    const join = rows.length ? matchLive(rows, list, terminals()) : { rowAgents: [], links: new Map() };
    const rowByAddress = new Map();
    rows.forEach((r, i) => {
      const a = join.rowAgents[i];
      if (a && !rowByAddress.has(a.address)) rowByAddress.set(a.address, r);
    });
    const visible = spaceFilter === "active" ? list.filter((a) => a.space === active?.id) : list;
    const filterLabel = spaceFilter === "active" ? `This space${active?.name ? `: ${active.name}` : ""}` : "All spaces";
    const summary =
      visible.length === list.length ? `${list.length} agent${list.length === 1 ? "" : "s"}` : `${visible.length} of ${list.length} agents`;

    const topBar = h_flex()
      .w_full()
      .flex_none()
      .px(12)
      .py(8)
      .gap(8)
      .items_center()
      .border_b(1)
      .border_color(t.border)
      .bg(t.chrome)
      .child(dot(t.accent, 8))
      .child(div().text_size(14).font_semibold().text_color(t.foreground).child("Agent board"))
      .child(div().text_size(11).text_color(t.muted).child(summary))
      .when(Boolean(this.boardError), (e) =>
        e.child(
          div()
            .text_size(11)
            .text_color(t.muted)
            .child(
              this.data
                ? "board.md unreadable — showing last read"
                : "board.md unreadable — labels only"
            )
        )
      )
      .child(div().flex_1())
      .child(
        this.chipBtn(
          t,
          "ab-space-filter",
          filterLabel,
          spaceFilter === "active",
          `Space filter: ${filterLabel}`,
          "Toggle all spaces vs this space (s)",
          (c) => this.toggleSpace(c)
        )
      );

    const columns = h_flex()
      .flex_1()
      .min_h(0)
      .min_w(0)
      .w_full()
      .gap(12)
      .p(12)
      .children(
        STATES.map((state) => {
          const cards = visible.filter((a) => a.status === state.key);
          const collapsed = Boolean(collapsedMap[state.key]);
          const body = collapsed
            ? null
            : cards.length
              ? v_flex()
                  .flex_1()
                  .min_h(0)
                  .overflow_y_scrollbar()
                  .gap(8)
                  .children(
                    cards.map((a) =>
                      this.card(t, a, rowByAddress.get(a.address), termMap.get(a.address))
                    )
                  )
              : v_flex()
                  .flex_1()
                  .child(div().text_size(11).text_color(t.muted).child("No agents"));
          return v_flex()
            .flex_1()
            .min_w(0)
            .min_h(0)
            .h_full()
            .gap(8)
            .child(this.columnHeader(t, state, cards.length, collapsed, cx))
            .when(!collapsed, (e) => e.child(body));
        })
      );

    const focused = Boolean(this.h && this.h.is_focused());
    return v_flex()
      .id("agent-board-root")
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
      .child(topBar)
      .child(columns);
  }
}
