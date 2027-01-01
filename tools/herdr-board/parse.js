const strip = (s) => String(s ?? "").replace(/\*\*/g, "").replace(/`/g, "").trim();
const norm = (s) => String(s ?? "").toLowerCase().replace(/[^a-z0-9]+/g, "");

export function withTitleDate(text, date) {
  const d = String(date ?? "").trim();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(d)) return null;
  const src = String(text ?? "");
  const bom = src.startsWith("\uFEFF") ? "\uFEFF" : "";
  const body = bom ? src.slice(1) : src;
  const eol = body.includes("\r\n") ? "\r\n" : "\n";
  const lines = body.split(/\r?\n/);
  const mask = fenceMask(lines);
  for (let i = 0; i < lines.length; i++) {
    if (mask[i] || !lines[i].startsWith("# ")) continue;
    const line = lines[i];
    let next;
    if (/(\bupdated\s+)\d{4}-\d{2}-\d{2}/i.test(line)) {
      next = line.replace(/(\bupdated\s+)\d{4}-\d{2}-\d{2}/i, `$1${d}`);
    } else {
      next = `${line.replace(/\s+$/, "")} (updated ${d})`;
    }
    if (next === line) return null;
    lines[i] = next;
    return bom + lines.join(eol);
  }
  return null;
}

export function classify(state) {
  const s = strip(state).toLowerCase();
  const negMerged =
    /(?:\b(?:not|never|non|isn['’]?t|wasn['’]?t|hasn['’]?t|haven['’]?t|aren['’]?t|weren['’]?t|couldn['’]?t|won['’]?t|shouldn['’]?t|wouldn['’]?t|mustn['’]?t|didn['’]?t|doesn['’]?t|don['’]?t|cannot|can['’]?t)(?:[- ]+(?:yet|been|be|fully|quite|actually|being|all|completely)){0,3}[- ]+merged\b|\bun[- ]?merged\b|\bto be merged\b)/i;
  if (/^(?:queued|unblocked)\b/i.test(s)) return "idle";
  if (
    /\btabled\b/.test(s) ||
    /\bblocked\b/.test(s) ||
    /\bpr[- ]ready\b/.test(s) ||
    /\bready to (?:push|pr|merge|be (?:merged|pushed))\b/.test(s) ||
    /\bneeds? to be merged\b/.test(s) ||
    s.includes("awaiting")
  )
    return "blocked";
  if (s.includes("in flight") || /\bworking\b/.test(s) || /\bactive\b/.test(s)) return "working";
  if (/\bmerged\b/.test(s) && !negMerged.test(s)) return "done";
  if (s.includes("queued") || s.includes("unblocked")) return "idle";
  return "unknown";
}

function leadOf(state) {
  const bold = String(state ?? "").match(/^\s*\*\*(.+?)\*\*/);
  const raw = bold ? strip(bold[1]) : strip(state).split(/[;(]/)[0].trim();
  return raw.replace(/^[\s:—–-]+/, "").trim();
}

export function badgeOf(state) {
  const s = leadOf(state);
  return s.length > 44 ? s.slice(0, 42).trimEnd() + "…" : s;
}

function detailOf(state) {
  let s = strip(state);
  const lead = leadOf(state);
  if (lead && s.toLowerCase().startsWith(lead.toLowerCase())) {
    s = s.slice(lead.length).replace(/^[\s:;—–-]+/, "");
  }
  if (s.length > 190) s = s.slice(0, 188).trimEnd() + "…";
  return s;
}

function isSepRow(cells) {
  return cells.length > 0 && cells.every((c) => /^:?-{1,}:?$/.test(c.trim()));
}

function parseTable(rows) {
  const parsed = rows.map((l) =>
    l.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim())
  );
  const clean = parsed.filter((r) => !isSepRow(r));
  if (clean.length < 2) return null;
  return { header: clean[0].map(strip), rows: clean.slice(1) };
}

function tablesInLines(lines) {
  const out = [];
  let run = null;
  for (const l of lines) {
    if (/^\s*\|.*\|\s*$/.test(l)) {
      if (!run) run = [];
      run.push(l);
    } else if (run) {
      const tb = parseTable(run);
      if (tb) out.push(tb);
      run = null;
    }
  }
  if (run) {
    const tb = parseTable(run);
    if (tb) out.push(tb);
  }
  return out;
}

function tablesIn(sec) {
  const lines = sec.mask
    ? sec.lines.map((l, i) => (sec.mask[i] ? "" : l))
    : sec.lines;
  return tablesInLines(lines);
}

function fenceMask(lines) {
  const mask = [];
  let fence = "";
  for (const l of lines) {
    const s = l.trim();
    let indent = 0;
    for (const ch of l) {
      if (ch === " ") indent++;
      else if (ch === "\t") indent += 4;
      else break;
    }
    if (fence) {
      if (indent <= 3) {
        let run = 0;
        while (s[run] === fence[0]) run++;
        if (run >= fence.length && !s.slice(run).trim()) fence = "";
      }
      mask.push(true);
    } else if (
      indent <= 3 &&
      (s.startsWith("```") || s.startsWith("~~~"))
    ) {
      const ch = s[0];
      let run = 0;
      while (s[run] === ch) run++;
      fence = ch.repeat(run);
      mask.push(true);
    } else mask.push(false);
  }
  return mask;
}

export function ticketsFrom(text) {
  const out = new Set();
  const s = String(text ?? "");
  const m = s.match(/\btickets?\s+((?:\d+\s*[/,]\s*)*\d+)/i);
  if (m) {
    for (const part of m[1].split(/[/,]/)) {
      const n = Number(part.trim());
      if (Number.isFinite(n)) out.add(String(n));
    }
  }
  for (const mm of s.matchAll(/\bticket[\s:_#-]*0*(\d+)\b/gi)) out.add(String(Number(mm[1])));
  return [...out];
}

export function prsFrom(text) {
  const out = new Set();
  for (const m of String(text ?? "").matchAll(/\bPR\s*#\s*(\d+)\b/gi)) out.add(String(Number(m[1])));
  return [...out];
}

// Track-row PR refs that describe the row's own state: the lead group when it
// carries a PR ref, else the pre-semicolon clause cut at a parenthetical after
// the first PR ref (Cargo #12516 (PR #11 work in flight) still counts).
export function ownPrsFrom(state) {
  const lead = leadOf(state);
  let scope;
  if (/\bPR\s*#\s*\d+/i.test(lead)) {
    scope = lead;
  } else {
    scope = strip(state).split(";")[0];
    const first = /\bPR\s*#\s*\d+/i.exec(scope);
    if (first) {
      const paren = scope.indexOf("(", first.index + first[0].length);
      if (paren !== -1) scope = scope.slice(0, paren);
    }
  }
  const gate =
    /\b(?:after|once|until|before|when|waiting\s+on|blocked\s+on|rebased\s+on|based\s+on|depends?\s+on|gated\s+by|pending(?:\s+on)?|behind)\b/i.exec(
      scope
    );
  if (gate) scope = scope.slice(0, gate.index);
  return prsFrom(scope);
}

export function agentTokensFrom(cell) {
  return strip(cell)
    .replace(/\s*\([^)]*\)(?=\s*(?:[+,/;|]|$))/g, "")
    .split(/[+,/;|]/)
    .map((s) => s.trim())
    .filter((s) => s && !/^[—–-]+$/.test(s));
}

export function branchesFrom(cell) {
  const s = strip(cell);
  const out = new Set();
  for (const m of s.matchAll(/\b(?:feature|fix|bugfix|hotfix|chore|release)[-_/][A-Za-z0-9._/-]+/g)) {
    out.add(m[0].replace(/[.,;:)]+$/, ""));
  }
  return [...out];
}

function normTicket(v) {
  const m = String(v ?? "").trim().match(/^(?:ticket[\s:_#-]*)?0*(\d+)$/i);
  return m ? String(Number(m[1])) : null;
}

const TITLE_STOP = new Set(["parent", "worker", "review", "merged"]);

export function frontierKind(blockedBy) {
  const s = strip(blockedBy).trim();
  if (!s || /^none\b/i.test(s) || /^[—–-](\s|$)/.test(s)) return "ready";
  if (/^merged\b/i.test(s)) return "merged";
  if (/^done\b/i.test(s)) return "complete";
  return "blocked";
}

export function frontierClaimRefs(blockedBy) {
  if (frontierKind(blockedBy) !== "merged") return [];
  let claim = strip(blockedBy).split(";")[0].trim();
  const group = /^merged\b[^#(]*\(([^)]*)\)/i.exec(claim);
  if (group) {
    claim = group[1];
  } else {
    const open = claim.indexOf("(");
    if (open !== -1) claim = claim.slice(0, open);
  }
  const out = new Set();
  for (const m of claim.matchAll(/#(\d+)\b/g)) out.add(String(Number(m[1])));
  return [...out];
}

function frontierGroups(section) {
  let cur = { label: "Frontier", lines: [] };
  const groups = [cur];
  const srcLines = section.mask
    ? section.lines.map((l, i) => (section.mask[i] ? "" : l))
    : section.lines;
  for (const l of srcLines) {
    if (l.startsWith("### ")) {
      cur = { label: l.slice(4).trim(), lines: [] };
      groups.push(cur);
    } else cur.lines.push(l);
  }
  const out = [];
  for (const g of groups) {
    for (const tb of tablesInLines(g.lines)) {
      const hdr = tb.header.map((h) => h.toLowerCase());
      const claimed = new Set();
      const claim = (col) => {
        if (col >= 0) claimed.add(col);
        return col;
      };
      const ticketCol = claim(hdr.findIndex((h) => h === "ticket"));
      const backlogCol = claim(hdr.findIndex((h) => h === "backlog"));
      const blockedCol = claim(hdr.findIndex((h) => /^blocked/.test(h)));
      if (ticketCol < 0 && backlogCol < 0 && blockedCol < 0) continue;
      const spare = () => {
        for (let i = 0; i < tb.header.length; i++) {
          if (!claimed.has(i)) {
            claimed.add(i);
            return i;
          }
        }
        return -1;
      };
      const tIdx = ticketCol >= 0 ? ticketCol : spare();
      const bIdx = backlogCol >= 0 ? backlogCol : spare();
      const kIdx = blockedCol >= 0 ? blockedCol : spare();
      const cell = (cells, idx) => (idx >= 0 ? strip(cells[idx] ?? "") : "");
      const label = g.label.replace(/\s*\([^)]*\)\s*$/, "").trim() || "Frontier";
      const rows = tb.rows.map((cells) => {
        const blockedBy = cell(cells, kIdx);
        return {
          ticket: cell(cells, tIdx),
          backlog: cell(cells, bIdx),
          blockedBy,
          kind: frontierKind(blockedBy),
          claimRefs: frontierClaimRefs(blockedBy),
        };
      });
      if (rows.length) out.push({ label, rows });
    }
  }
  const merged = [];
  const byLabel = new Map();
  for (const g of out) {
    const existing = byLabel.get(g.label);
    if (existing) existing.rows.push(...g.rows);
    else {
      const fresh = { label: g.label, rows: [...g.rows] };
      byLabel.set(g.label, fresh);
      merged.push(fresh);
    }
  }
  return merged;
}

export function parseBoard(text) {
  const cleanText = String(text ?? "").replace(/^\uFEFF/, "");
  const lines = cleanText.replace(/\r\n?/g, "\n").split("\n");
  const mask = fenceMask(lines);
  let title = "";
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (!mask[i] && l.startsWith("# ")) {
      title = l.slice(2).trim();
      break;
    }
  }
  const updated = (title.match(/updated\s+(\d{4}-\d{2}-\d{2})/i) || [])[1] || "";

  const sections = [];
  let cur = null;
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (!mask[i] && l.startsWith("## ")) {
      cur = { heading: l.slice(3).trim(), lines: [], mask: [] };
      sections.push(cur);
    } else if (cur) {
      cur.lines.push(l);
      cur.mask.push(mask[i]);
    }
  }

  let tracks = null;
  let tracksHeading = "";
  for (let i = sections.length - 1; i >= 0 && !tracks; i--) {
    const tabs = tablesIn(sections[i]);
    for (let j = tabs.length - 1; j >= 0; j--) {
      const idx = tabs[j].header.findIndex((h) => /^(state|status)$/i.test(h));
      if (idx >= 0) {
        tracks = { table: tabs[j], stateCol: idx };
        tracksHeading = sections[i].heading;
        break;
      }
    }
  }

  let rows = [];
  if (tracks) {
    const { table, stateCol } = tracks;
    const hdr = table.header.map((h) => h.toLowerCase());
    const agentCol = hdr.findIndex((h) => /^agent/.test(h));
    const worktreeCol = hdr.findIndex((h) => /^(worktree|branch|wt)$/.test(h));
    rows = table.rows.map((cells) => {
      const state = cells[stateCol] ?? "";
      const badge = badgeOf(state);
      const titleCell = cells[0] ?? "";
      const agentCell = agentCol >= 0 ? cells[agentCol] ?? "" : "";
      const worktreeCell = worktreeCol >= 0 ? cells[worktreeCol] ?? "" : "";
      const meta = cells
        .filter((c, i) => i !== 0 && i !== stateCol && !/^[—–-]*$/.test((c ?? "").trim()))
        .join(" · ");
      return {
        title: strip(titleCell),
        meta: strip(meta),
        badge,
        detail: detailOf(state),
        kind: classify(leadOf(state)),
        tickets: ticketsFrom(`${titleCell} ${worktreeCell} ${agentCell}`),
        agentTokens: agentTokensFrom(agentCell),
        branches: branchesFrom(worktreeCell),
        prs: prsFrom(state),
        ownPrs: ownPrsFrom(state),
      };
    });
  }

  const nextSec = sections.find((s) => /^next action/i.test(s.heading));
  let nextLines = [];
  if (nextSec) {
    const markerAt = nextSec.lines.findIndex(
      (l, i) =>
        !nextSec.mask[i] && /^ {0,3}<!-- board-sync:start -->[ \t]*$/.test(l)
    );
    nextLines = markerAt >= 0 ? nextSec.lines.slice(0, markerAt) : nextSec.lines;
  }
  const nextAction = nextLines.join("\n").trim();

  const frontierSec = sections.find((s) => /frontier/i.test(s.heading));
  const frontier = frontierSec ? frontierGroups(frontierSec) : [];
  const sectionDate = (tracksHeading.match(/(\d{4}-\d{2}-\d{2})/) || [])[1] || "";

  return { title, updated, sectionDate, tracksHeading, rows, nextAction, frontier };
}

function escapeRe(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

const normBranch = (s) =>
  String(s ?? "").toLowerCase().replace(/[^a-z0-9.]+/g, "");

function branchHit(text, branch, allowPrefix = false) {
  const t = String(text ?? "").toLowerCase();
  const b = String(branch ?? "").toLowerCase().trim();
  if (!t || !b) return false;
  const raw = new RegExp(
    `(^|[^a-z0-9._-])${escapeRe(b)}(?=$|[^a-z0-9._/-])`
  );
  if (raw.test(t)) return true;
  const nb = normBranch(b);
  if (!nb) return false;
  const composite = /[\\/_-]/.test(b);
  const parts = t.split(/[\\/\s]+/).filter(Boolean);
  for (let i = 0; i < parts.length; i++) {
    let joined = "";
    for (let j = i; j < parts.length; j++) {
      joined += normBranch(parts[j]);
      if (joined === nb) {
        if (j === parts.length - 1 || (allowPrefix && composite)) return true;
      }
      if (joined.length >= nb.length) break;
    }
  }
  return false;
}

export function matchLive(rows, liveAgents, terminals) {
  const byAddress = new Map();
  for (const t of terminals || []) {
    if (t && t.address) byAddress.set(t.address, t);
  }
  const rowAgents = (rows || []).map((r) => {
    let best = null;
    for (const a of liveAgents || []) {
      const term = byAddress.get(a.address) || {};
      let score = 0;

      const labels = term.labels && typeof term.labels === "object" ? term.labels : {};
      for (const [key, value] of Object.entries(labels)) {
        const k = String(key).toLowerCase();
        if (k.startsWith("herdr.") || k === "where") continue;
        const v = String(value ?? "");
        const nt = normTicket(v);
        if (nt && r.tickets.includes(nt)) score = Math.max(score, 4);
        const nv = norm(v);
        if (nv && r.agentTokens.some((t) => norm(t) === nv)) score = Math.max(score, 4);
        if (r.branches.some((b) => branchHit(v, b))) score = Math.max(score, 4);
        for (const mm of v.matchAll(/\bticket[\s:_#-]*0*(\d+)\b/gi)) {
          if (r.tickets.includes(String(Number(mm[1])))) score = Math.max(score, 4);
        }
      }

      const name = String(term.name ?? "");
      if (name) {
        const nt = normTicket(name);
        if (nt && r.tickets.includes(nt)) score = Math.max(score, 3);
        const nn = norm(name);
        if (nn && r.agentTokens.some((t) => norm(t) === nn)) score = Math.max(score, 3);
        for (const mm of name.matchAll(/\bticket[\s:_#-]*0*(\d+)\b/gi)) {
          if (r.tickets.includes(String(Number(mm[1])))) score = Math.max(score, 3);
        }
      }

      const tabName = String(a.tab_name ?? "");
      if (tabName) {
        for (const mm of tabName.matchAll(/\bticket[\s:_#-]*0*(\d+)\b/gi)) {
          if (r.tickets.includes(String(Number(mm[1])))) score = Math.max(score, 3);
        }
        const ntn = norm(tabName);
        if (ntn) {
          for (const t of r.agentTokens) {
            const nt = norm(t);
            if (nt.length >= 3 && ntn.includes(nt)) score = Math.max(score, 2);
          }
        }
      }

      const cwd = String(term.cwd ?? "").toLowerCase();
      if (cwd) {
        for (const b of r.branches) {
          if (branchHit(cwd, b, true)) score = Math.max(score, 3);
        }
      }

      const titleText = String(a.title ?? "");
      if (titleText) {
        const ntitle = norm(titleText);
        for (const t of r.agentTokens) {
          const nt = norm(t);
          if (nt.length >= 5 && !TITLE_STOP.has(nt) && ntitle.includes(nt)) score = Math.max(score, 1);
        }
      }

      if (!score) continue;
      const rank = a.status === "blocked" ? 3 : a.status === "working" ? 2 : a.status === "done" ? 1 : 0;
      const cand = { agent: a, score, rank, since: a.since ?? 0 };
      if (
        !best ||
        cand.score > best.score ||
        (cand.score === best.score &&
          (cand.rank > best.rank || (cand.rank === best.rank && cand.since > best.since)))
      ) {
        best = cand;
      }
    }
    return best ? best.agent : null;
  });

  const links = new Map();
  (rows || []).forEach((r, i) => {
    const a = rowAgents[i];
    if (a && !links.has(a.address)) links.set(a.address, r.title);
  });
  return { rowAgents, links };
}
