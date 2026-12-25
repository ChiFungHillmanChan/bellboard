import { $, button, confirmed, el, put } from "./dom.js";
import { clock, daysAgo, duration, freshness, lampOf, matches, recapOf, shortPath, withoutFolder } from "./format.js";
import { pickLang, t as translate, TEXT } from "./i18n.js";
import * as side from "./side.js";
import { sync } from "./sync.js";
import { menuOn, onScreen, openHere, typedAlone } from "./term.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
document.documentElement.classList.toggle("mac", navigator.userAgent.includes("Macintosh"));

let state = null;
let beat = null;
let lang = pickLang("auto", navigator.language);
let failure = null;
const opened = new Set(); // sessions whose subagent list is open

const t = (key, ...args) => translate(lang, key, ...args);
const span = (ms) => {
  const d = duration(ms);
  return t(`dur.${d.unit}`, d.a, d.b);
};

const toolName = (id) => state?.tools.find((tool) => tool.id === id)?.name ?? id;
const sessions = () => state?.groups.flatMap((g) => g.sessions) ?? [];
const nameOf = (s) => s.name || lastPart(s.cwd) || toolName(s.tool);
/** The page's own words for a code; anything else is the tool's own message. */
const reason = (error) => {
  const key = `error.${error}`;
  return t(key) === key ? String(error || t("error.failed")) : t(key);
};

// ---- the filter. Which states and tool are picked is remembered; the search is not.
const filter = { chosen: new Set(), tool: "", text: "" };
try {
  const saved = JSON.parse(localStorage.getItem("filter")) ?? {};
  filter.chosen = new Set((saved.chosen ?? []).filter((k) => k in TEXT.en.count));
  filter.tool = saved.tool ?? "";
} catch {}
function filterChanged() {
  localStorage.setItem("filter", JSON.stringify({ chosen: [...filter.chosen], tool: filter.tool }));
  render();
}
$("search").addEventListener("input", () => { filter.text = $("search").value; render(); });
$("tool-filter").addEventListener("change", () => { filter.tool = $("tool-filter").value; filterChanged(); });
$("clear").addEventListener("click", () => {
  filter.chosen.clear();
  filter.tool = filter.text = $("search").value = "";
  filterChanged();
});

// ---- what can be done with a session
let trouble = null; // { key, text }: shown in the open view, or at the top
let past = null; // conversations from before, once they have been asked for
const find = (key) => sessions().find((s) => s.key === key) ?? past?.find((s) => s.key === key);
const PHONE = ["claude", "antigravity"]; // the makers whose own phone app takes over a session
function fail(key, error) {
  trouble = { key, text: reason(error) };
  render();
}

async function stop(s) {
  const stalled = lampOf(s) === "stalled";
  const outside = s.pid && !s.job && !s.terminal && navigator.userAgent.includes("Macintosh");
  const words = stalled ? "remove" : "stop";
  const answer = await confirmed({ title: t(`confirm.${words}H`, nameOf(s)), text: t(`confirm.${words}`), yes: t(words), check: outside ? t("confirm.window") : null });
  if (!answer) return;
  trouble = null;
  const run = (force) => invoke("stop", { key: s.key, remove: stalled, force, window: answer.checked });
  try {
    await run(false);
  } catch (error) {
    if (error !== "stillRunning") return fail(s.key, error);
    if (!(await confirmed({ title: t("confirm.forceH"), text: t("confirm.force"), yes: t("confirm.forceYes") }))) return;
    await run(true).catch((again) => fail(s.key, again));
  }
}

const moving = new Set(); // sessions on their way into this window

/** Goes on with a session in a terminal of this window. */
async function bringHere({ key }) {
  let s = find(key);
  if (!s || moving.has(key)) return;
  if (s.terminal) return openSide(s);
  // A background session has no window of its own, and one from before has ended already.
  if (!s.job && !s.past && !(await confirmed({ title: t("confirm.hereH", nameOf(s)), text: t("confirm.here"), yes: t("continueHere") }))) return;
  s = find(key);
  if (!s) return fail(key, "gone");
  if (s.terminal) return openSide(s);
  moving.add(key);
  trouble = null;
  side.open(s);
  side.current.starting = true;
  render();
  // It can take seconds. Someone who looks at something else by then stays there.
  const waiting = () => side.current.starting && side.current.key === key;
  try {
    const id = await openHere({ continue: { key } }, { tool: s.tool, folder: s.cwd, name: s.name });
    if (waiting()) side.open(s, id);
  } catch (error) {
    if (waiting()) side.current.starting = false;
    fail(key, error);
  }
  moving.delete(key);
  render();
}

function showWindow(s) {
  trouble = null;
  invoke("show", { key: s.key }).catch((error) => fail(s.key, error));
}

function openSide(s) {
  side.open(s);
  render();
}
$("side-close").addEventListener("click", () => { side.close(); render(); });
$("side-show").addEventListener("click", () => { const s = find(side.current.key); if (s) showWindow(s); });
$("side-here").addEventListener("click", () => { const s = find(side.current.key); if (s) bringHere(s); });
$("side-phone").addEventListener("click", async () => {
  const s = find(side.current.key);
  if (!s || !(await confirmed({ title: t("confirm.phoneH", nameOf(s)), text: t(`confirm.phone.${s.tool}`), yes: t("confirm.phoneYes"), calm: true }))) return;
  trouble = null;
  const step = (name) => invoke("to_phone", { key: s.key, step: name });
  try {
    await step("type");
    // Enter only when the command stands alone: something half typed must not be sent with it.
    for (let i = 0; i < 20 && !typedAlone(s.terminal, "/remote-control"); i++) await new Promise((done) => setTimeout(done, 100));
    if (typedAlone(s.terminal, "/remote-control")) return await step("enter");
    await step("undo");
    fail(s.key, "notAlone");
  } catch (error) {
    fail(s.key, error);
  }
});
$("side-stop").addEventListener("click", () => {
  const s = find(side.current.key);
  if (s) stop(s);
  else if (side.current.terminal !== null) invoke("terminal_close", { id: side.current.terminal });
});

// ---- questions
const sent = new Map(); // questions answered from here, and when
/** An answer that did not arrive brings the question back. */
const isSent = (s) => sent.has(askId(s)) && (beat?.at ?? 0) < sent.get(askId(s)) + 3000;
/** One question of one agent: from its record, or from what it reports in its terminal. */
const askId = (s) => s.ask?.id ?? (s.says ? `${s.terminal}:${s.says.number}` : undefined);
// The cards have just moved, so a second click could land on another question.
const settle = { shown: "", until: 0 };

async function answer(s, choice) {
  trouble = null;
  // The key must reach the question that the user has just read, so it has to be on the screen.
  if (!onScreen(s.terminal, s.ask.shown)) {
    openSide(s);
    return fail(s.key, "notSeen");
  }
  sent.set(s.ask.id, Date.now());
  render();
  await invoke("answer", { key: s.key, ask: s.ask.id, choice }).catch((error) => { sent.delete(s.ask.id); fail(s.key, error); });
}

/** The menu on the screen of an agent that waits. Codex takes the number at once. Other menus may
 *  not, so those are answered in the terminal. */
const menuFor = (s) => (s.tool === "codex" && s.terminal && s.says && !s.ask ? menuOn(s.terminal) : null);

/** Presses a number in the menu that is on the terminal's screen, if it is still the same one. */
async function pick(s, menu, choice) {
  trouble = null;
  if (JSON.stringify(menuOn(s.terminal)) !== JSON.stringify(menu)) {
    openSide(s);
    return fail(s.key, "notSeen");
  }
  const id = askId(s);
  sent.set(id, Date.now());
  render();
  await invoke("pick", { key: s.key, number: s.says.number, choice }).catch((error) => { sent.delete(id); fail(s.key, error); });
}

function createAsk(s) {
  const parts = { wait: el("span", "age"), name: el("b"), tool: el("span", "tag"), what: el("span", "small"), body: el("div", "ask-body"), actions: el("div", "ask-actions") };
  const node = el("article", "ask", el("div", "line", el("span", "lamp"), parts.name, parts.tool, parts.what, parts.wait), parts.body, parts.actions);
  node.parts = parts;
  return node;
}

function updateAsk(node, s) {
  const p = node.parts;
  node.dataset.state = "waiting";
  put(p.name, nameOf(s));
  put(p.tool, toolName(s.tool));
  const { ask, says } = s;
  const here = Boolean(s.terminal);
  put(p.what, ask?.kind === "permission" ? t("ask.permission", ask.tool) : ask ? "" : says?.need ? t(`ask.need.${says.need}`) : t(here ? "ask.otherHere" : "ask.other"));
  put(p.wait, s.since ? t("waitingFor", span(Date.now() - s.since)) : "");
  const menu = menuFor(s);
  const direct = here && ask?.simple;
  // Built again only when it asks something else, so a button is never replaced under the mouse.
  const now = JSON.stringify([ask ?? [says, menu, s.doing?.text], here, lang, s.pid]);
  if (node.dataset.now === now) return;
  node.dataset.now = now;
  const words = (cls, text) => { const n = el("div", cls); put(n, text); return n; };
  const act = (cls, text, run) => { const b = button(cls, () => { const live = find(s.key); if (live && performance.now() > settle.until) run(live); }); put(b, text); return b; };
  p.body.replaceChildren();
  p.actions.replaceChildren();
  if (ask?.kind === "permission") p.body.append(words("request", ask.text));
  else if (menu) {
    p.body.append(words("request", menu.text));
    const list = el("div", "choices");
    menu.choices.forEach((label, i) => {
      const node = act("choice", "", (live) => live.says?.number === says.number && pick(live, menu, i + 1));
      node.replaceChildren(words("", label));
      list.append(node);
    });
    p.body.append(list);
  } else if (says?.text) p.body.append(words("question", says.text));
  if (!ask && !menu && s.doing) p.body.append(words("request", withoutFolder(s.doing.text, s.cwd)));
  for (const q of ask?.questions ?? []) {
    p.body.append(words("question", q.multi ? `${q.text} (${t("ask.multi")})` : q.text));
    const list = el("div", "choices");
    q.choices.forEach((c, i) => {
      const node = direct ? act("choice", "", (live) => live.ask?.id === ask.id && answer(live, i + 1)) : el("div", "choice");
      node.replaceChildren(words("", c.label), words("small", c.description === c.label ? "" : c.description));
      list.append(node);
    });
    p.body.append(list);
  }
  if (direct && ask.kind === "permission") {
    p.actions.append(act("btn go", t("ask.allow"), (live) => live.ask?.id === ask.id && answer(live, 1)), act("btn", t("ask.deny"), (live) => live.ask?.id === ask.id && answer(live, 0)));
  }
  if (here) p.actions.append(act("btn", t("ask.goHere"), openSide));
  else if (s.job) p.actions.append(act("btn go", t("openHere"), bringHere));
  else if (s.pid) p.actions.append(act("btn go", t("ask.goThere"), showWindow));
}

// ---- one session
const lastPart = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

function createRow(session) {
  const act = (run) => () => { const s = find(session.key); if (s) run(s); };
  const name = button("name", act(openSide));
  const tool = el("span", "tag");
  const kind = el("span", "tag kind");
  const status = el("span", "state");
  const meter = el("span", "meter", el("i", "", el("b")), el("span"));
  const age = el("span", "age");
  const end = button("end", act(stop));
  const doing = el("div", "doing");
  const ago = el("span", "ago");
  const toggle = button("subs-toggle", () => {
    if (!opened.delete(session.key)) opened.add(session.key);
    render();
  });
  const subs = el("div", "subs");
  const row = el("div", "row", el("span", "lamp"), el("div", "", el("div", "line", name, tool, kind, status, age, end), el("div", "line", doing, meter, ago), toggle, subs));
  // The name is the button for the keyboard; the mouse can use the whole row.
  row.addEventListener("click", (event) => { if (!event.target.closest("button, .subs") && !String(getSelection())) act(openSide)(); });
  row.parts = { name, tool, kind, status, meter, age, end, doing, ago, toggle, subs };
  return row;
}

function putDoing(node, doing, folder, none = "noDoing") {
  const text = doing?.text ?? t(none);
  put(node, withoutFolder(text, folder));
  if (node.title !== text) node.title = text; // the whole line, with full paths
}

function updateRow(row, s) {
  const p = row.parts;
  const now = Date.now();
  const lamp = lampOf(s);
  row.dataset.state = lamp;
  row.classList.toggle("chosen", side.current.key === s.key);
  put(p.end, t(lamp === "stalled" ? "remove" : "stop"));
  side.drawMeter(p.meter, s.meter, t);
  put(p.name, nameOf(s));
  p.name.title = s.cwd;
  put(p.tool, toolName(s.tool));
  p.kind.hidden = s.kind !== "background";
  put(p.kind, t("background"));
  const state = t(`state.${s.status === "shell" ? "shell" : lamp}`);
  put(p.status, s.since && ["waiting", "working", "idle"].includes(lamp) ? `${state} · ${span(now - s.since)}` : state);
  put(p.age, s.startedAt ? t(lamp === "stalled" ? "startedAgo" : "openFor", span(now - s.startedAt)) : "");
  putDoing(p.doing, s.doing, s.cwd, ["claude", "codex", "antigravity"].includes(s.tool) ? "noDoing" : "noProgress");
  put(p.ago, s.doing?.at ? t("ago", span(now - s.doing.at)) : "");

  const open = opened.has(s.key) && s.subagentTotal > 0;
  p.toggle.hidden = s.subagentTotal === 0;
  put(p.toggle, t("subagents", s.subagentTotal, s.subagentRunning));
  p.toggle.setAttribute("aria-expanded", String(open));
  p.subs.hidden = !open;
  const hiddenCount = s.subagentTotal - s.subagents.length;
  const items = open ? [...s.subagents, ...(hiddenCount > 0 ? [{ id: "", more: hiddenCount }] : [])] : [];
  sync(p.subs, items, (a) => `sub:${a.id}`, createSub, (node, a) => updateSub(node, a, s.cwd));
}

function createSub(a) {
  if (a.more) return el("div", "more");
  const parts = { name: el("span", "name"), status: el("span", "state"), model: el("span", "model"), doing: el("div", "doing") };
  const node = el("div", "sub", el("div", "line", parts.name, parts.status, parts.model), parts.doing);
  node.parts = parts;
  return node;
}

function updateSub(node, a, folder) {
  if (a.more) return put(node, t("subMore", a.more));
  node.dataset.sub = a.state;
  put(node.parts.name, a.description || a.type || a.id);
  put(node.parts.status, t(`subState.${a.state}`));
  put(node.parts.model, a.model === "inherit" ? "" : a.model); // "inherit": the same model as its session
  node.parts.doing.hidden = a.state !== "running";
  putDoing(node.parts.doing, a.doing, folder);
}

// ---- the page
function createGroup() {
  const name = el("span");
  const root = el("small");
  const rows = el("div", "rows");
  const node = el("section", "project", el("h3", "", name, root), rows);
  node.parts = { name, root, rows };
  return node;
}

// ---- what happened while nobody was looking
const away = { left: null, from: null, back: null };
addEventListener("blur", () => { away.left ??= Date.now(); });
addEventListener("focus", () => {
  // A short look at something else is not being away.
  if (away.left && Date.now() - away.left > 60_000) Object.assign(away, { from: away.left, back: Date.now() });
  away.left = null;
  render();
});
$("recap-close").addEventListener("click", () => { away.from = null; render(); });

function renderRecap() {
  const list = away.from ? recapOf((state?.events ?? []).filter((e) => e.at <= away.back), away.from) : [];
  $("recap").hidden = !list.length;
  if (!list.length) return;
  put($("recap-h"), t("recap.h", span(away.back - away.from), list.length));
  sync($("recap-list"), list.slice(0, 8), (e) => e.key, (e) => {
    const line = button("recap-line", () => { const s = find(e.key); if (s) openSide(s); });
    line.append(el("span", "lamp"), el("b"), el("span", "small"), el("span", "doing"), el("span", "age"));
    return line;
  }, (line, e) => {
    const [, name, what, text, ago] = line.children;
    line.dataset.state = e.kind === "finished" ? "idle" : "unknown";
    line.disabled = !find(e.key);
    put(name, nameOf(e));
    put(what, t(`recap.${e.kind}`));
    putDoing(text, e, e.cwd);
    put(ago, t("ago", span(Date.now() - e.at)));
  });
}

// ---- conversations from before
let showsPast = false;
async function readPast() {
  const list = await invoke("past").catch(() => null);
  past = (list ?? []).map((p) => ({ ...p, past: true, status: "past", pid: null, kind: "interactive", subagents: [], subagentTotal: 0, subagentRunning: 0, doing: null }));
  render();
}
$("past-toggle").addEventListener("click", () => {
  showsPast = !showsPast;
  if (showsPast) readPast();
  render();
});

function renderPast() {
  $("past-toggle").setAttribute("aria-pressed", String(showsPast));
  $("past").hidden = !showsPast;
  $("board").hidden = $("asks").hidden = showsPast;
  if (!showsPast) return;
  const live = new Map(sessions().map((s) => [`past:${s.tool}:${s.sessionId}`, s]));
  const found = (past ?? []).filter((p) => matches(p, { chosen: new Set(), tool: filter.tool, text: filter.text }, toolName(p.tool)));
  const days = new Map();
  for (const p of found) {
    const ago = daysAgo(Date.now(), p.at);
    const day = ago < 2 ? t(`day.${ago}`) : new Date(p.at).toLocaleDateString(t("htmlLang"), { month: "long", day: "numeric", year: "numeric" });
    if (!days.has(day)) days.set(day, []);
    days.get(day).push(p);
  }
  const groups = days.size ? [...days] : [[t(past ? "pastNone" : "starting"), []]];
  sync($("past"), groups, ([day]) => day, createGroup, (node, [day, list]) => {
    put(node.parts.name, day);
    node.parts.rows.hidden = !list.length;
    sync(node.parts.rows, list, (p) => p.key, (p) => {
      const parts = { name: button("name", () => openSide(live.get(p.key) ?? p)), tool: el("span", "tag"), open: el("span", "state"), age: el("span", "age"), folder: el("div", "doing") };
      const row = el("div", "row", el("span", "lamp"), el("div", "", el("div", "line", parts.name, parts.tool, parts.open, parts.age), el("div", "line", parts.folder)));
      row.addEventListener("click", (event) => { if (!event.target.closest("button") && !String(getSelection())) parts.name.click(); });
      row.parts = parts;
      return row;
    }, (row, p) => {
      const now = live.get(p.key);
      row.dataset.state = now ? lampOf(now) : "past";
      row.classList.toggle("chosen", side.current.key === (now?.key ?? p.key));
      put(row.parts.name, nameOf(p));
      put(row.parts.tool, toolName(p.tool));
      put(row.parts.open, now ? t("isOpen") : "");
      put(row.parts.folder, shortPath(p.cwd, state?.home ?? ""));
      put(row.parts.age, new Date(p.at).toLocaleTimeString(t("htmlLang"), { hour: "2-digit", minute: "2-digit" }));
    });
  });
}

let told = null; // the language that the menu bar and the notifications use
function render() {
  if (told !== lang && state) invoke("page_language", { zh: (told = lang) === "zh" });
  document.documentElement.lang = t("htmlLang");
  for (const node of document.querySelectorAll("[data-t]")) put(node, t(node.dataset.t));
  for (const button of document.querySelectorAll("[data-set]")) {
    const { set, value } = button.dataset;
    if (set === "refreshMs") put(button, t("seconds", value / 1000));
    const chosen = set === "lang" ? lang : String(state?.settings[set]);
    button.setAttribute("aria-pressed", String(chosen === value));
  }

  const counts = state?.counts ?? { working: 0, waiting: 0, idle: 0, open: 0, stalled: 0 };
  const shown = Object.keys(TEXT.en.count).filter((k) => (k !== "stalled" && k !== "open") || counts[k] > 0 || filter.chosen.has(k));
  sync($("counts"), state ? shown : [], (k) => k, (k) => {
    const chip = button("chip", () => {
      if (!filter.chosen.delete(k)) filter.chosen.add(k);
      filterChanged();
    });
    chip.append(el("span", "lamp"), el("b"), el("span"));
    return chip;
  }, (node, k) => {
    node.dataset.state = k;
    node.setAttribute("aria-pressed", String(filter.chosen.has(k)));
    put(node.children[1], String(counts[k]));
    put(node.children[2], t(`count.${k}`));
  });

  const source = state?.source;
  const notice = failure ?? (trouble && trouble.key !== side.current.key ? trouble.text : null) ?? (source === "none" ? [t("sourceNone"), state.lastError].filter(Boolean).join(" ") : source === "cli" ? t("sourceCli") : "");
  $("notice").hidden = !notice;
  put($("notice"), notice);

  renderRecap();
  renderPast();
  const all = sessions();
  const groups = (state?.groups ?? []).map((g) => ({ ...g, sessions: g.sessions.filter((s) => matches(s, filter, toolName(s.tool))) })).filter((g) => g.sessions.length);
  $("empty").hidden = showsPast || all.length > 0;
  $("no-match").hidden = showsPast || !all.length || groups.length > 0;
  const used = [...new Set([...all.map((s) => s.tool), ...(showsPast ? past ?? [] : []).map((p) => p.tool), filter.tool])].filter(Boolean);
  sync($("tool-filter"), ["", ...used], (id) => id, (id) => { const o = el("option"); o.value = id; return o; }, (o, id) => put(o, id ? toolName(id) : t("allTools")));
  $("tool-filter").value = filter.tool;
  $("tool-filter").hidden = used.length < 2;
  $("search").placeholder = t("search");
  $("search").setAttribute("aria-label", t("search"));
  for (const node of document.querySelectorAll("[data-label]")) { node.title = t(node.dataset.label); node.setAttribute("aria-label", node.title); }
  // Who has waited longest comes first, and a new one never pushes the others down.
  const waiting = all.filter((s) => lampOf(s) === "waiting" && !isSent(s)).sort((a, b) => (a.since ?? 0) - (b.since ?? 0));
  const cards = JSON.stringify([notice, $("recap").hidden, waiting.map((s) => [s.key, s.ask ?? [s.says, menuFor(s), s.doing?.text], s.terminal])]);
  if (settle.shown !== cards) Object.assign(settle, { shown: cards, until: performance.now() + 600 });
  for (const id of sent.keys()) if (!all.some((s) => askId(s) === id)) sent.delete(id);
  sync($("asks"), waiting, (s) => s.key, createAsk, updateAsk);
  sync($("limits"), state?.limits ?? [], (l) => l.tool, () => el("span", "meter", el("i", "", el("b")), el("span")), (node, l) => {
    node.dataset.level = l.percent > 90 ? "full" : l.percent > 70 ? "high" : "fine";
    node.querySelector("b").style.width = `${Math.min(100, l.percent)}%`;
    put(node.children[1], t("limit", toolName(l.tool), Math.round(l.percent)));
    node.title = l.resetsAt ? t("limitHint", Math.round(l.windowMinutes / 144) / 10, new Date(l.resetsAt * 1000).toLocaleString(t("htmlLang"))) : "";
  });
  put($("empty-text"), t(state ? "boardEmpty" : "starting"));
  $("empty-hint").hidden = !state;
  put($("empty-folder"), state ? t("watching", shortPath(state.folder, state.home)) : "");
  sync($("board"), groups, (g) => g.root, createGroup, (node, g) => {
    put(node.parts.name, g.project);
    put(node.parts.root, shortPath(g.root, state.home));
    node.parts.root.title = g.root;
    sync(node.parts.rows, g.sessions, (s) => s.key, createRow, updateRow);
  });
  for (const key of opened) if (!all.some((s) => s.key === key)) opened.delete(key);
  if (state) side.render(state, past ? [...all, ...past] : all, t, toolName);
  const open = all.find((s) => s.key === side.current.key);
  $("side-phone").hidden = !open?.terminal || !PHONE.includes(open.tool) || lampOf(open) !== "idle";
  put($("side-error"), trouble && trouble.key === side.current.key ? trouble.text : "");
  renderNew();
  renderBeat();
}

function renderBeat() {
  if (!beat) return;
  const { stale, forMs } = freshness(Date.now(), beat.at, beat.everyMs);
  $("fresh").classList.toggle("stale", stale);
  put($("fresh"), stale ? t("staleFor", span(forMs)) : t("updatedAt", clock(beat.at)));
  put($("cost"), t("cost", beat.rssMb, beat.cpuPct.toFixed(1), beat.ms.toFixed(1)));
}

function onState(next) {
  state = next;
  lang = pickLang(state.settings.lang, navigator.language);
}

document.addEventListener("click", async (event) => {
  const { set, value } = event.target.closest?.("[data-set]")?.dataset ?? {};
  if (!set || !state) return;
  try {
    const settings = await invoke("set_settings", { patch: { [set]: set === "refreshMs" ? Number(value) : value } });
    failure = null;
    onState({ ...state, settings });
  } catch {
    failure = t("saveFailed");
  }
  render();
});

// ---- a new agent
let chosen = null;
let recent = []; // folders used before, newest first
try {
  recent = JSON.parse(localStorage.getItem("folders")) ?? [];
} catch {}

function createTool(tool) {
  const input = el("input");
  Object.assign(input, { type: "radio", name: "tool", value: tool.id });
  input.addEventListener("change", () => { chosen = tool.id; put($("new-error"), ""); renderNew(); });
  const node = el("label", "tool", input, el("span"));
  input.addEventListener("focus", () => node.classList.toggle("focus", input.matches(":focus-visible")));
  input.addEventListener("blur", () => node.classList.remove("focus"));
  return node;
}

function renderNew() {
  if (!$("new").open || !state) return;
  sync($("tools"), state.tools.filter((tool) => tool.installed), (tool) => tool.id, createTool, (node, tool) => {
    const [input, name] = node.children;
    input.checked = tool.id === chosen;
    node.classList.toggle("chosen", input.checked);
    put(name, tool.name);
  });
  $("phone-check").hidden = !PHONE.includes(chosen);
  $("phone-check").querySelector("input").disabled = $("outside").checked;
  put($("phone-hint"), PHONE.includes(chosen) ? ($("phone").checked ? t(`confirm.phone.${chosen}`) : "") : chosen === "codex" ? t("phoneCodex") : "");
  const absent = state.tools.filter((tool) => !tool.installed).map((tool) => tool.name);
  put($("absent"), absent.length ? t("notInstalled", ...absent) : "");
  const folders = [...new Set([...recent, ...state.groups.map((g) => g.root)])].filter((f) => f && f !== state.home).slice(0, 6);
  sync($("folders"), folders, (folder) => folder, (folder) => {
    const button = el("button");
    button.type = "button";
    button.title = folder;
    button.addEventListener("click", () => { $("folder").value = shortPath(folder, state.home); put($("new-error"), ""); });
    return button;
  }, (button, folder) => put(button, shortPath(folder, state.home)));
}

function openNew() {
  if (!state || $("new").open) return;
  $("menu").open = false;
  put($("new-error"), "");
  const usable = (id) => state.tools.some((tool) => tool.id === id && tool.installed);
  if (!usable(chosen)) chosen = [localStorage.getItem("tool"), ...state.tools.map((tool) => tool.id)].find(usable) ?? null;
  $("folder").value ||= shortPath(recent[0] ?? state.groups[0]?.root ?? "", state.home);
  $("phone").checked = false; // each time a new choice: it sends the conversation to the maker's servers
  $("new").showModal();
  renderNew();
  $("folder").focus();
}
for (const id of ["phone", "outside"]) $(id).addEventListener("change", renderNew);

$("new-cancel").addEventListener("click", () => $("new").close());
$("new-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!chosen) return put($("new-error"), t("launchError.noTool"));
  const typed = $("folder").value.trim();
  $("new-start").disabled = true;
  try {
    const folder = typed.startsWith("~") ? state.home + typed.slice(1) : typed;
    if ($("outside").checked) await invoke("launch", { tool: chosen, folder: typed });
    else {
      $("new").close(); // the terminal has to be visible to know its size
      side.prepare();
      const id = await openHere({ new: { tool: chosen, folder: typed, phone: $("phone").checked && PHONE.includes(chosen) } }, { tool: chosen, folder });
      if (side.current.starting && side.current.key === null) side.open(null, id);
      render();
    }
    recent = [folder, ...recent.filter((f) => f !== folder)].slice(0, 6);
    localStorage.setItem("folders", JSON.stringify(recent));
    localStorage.setItem("tool", chosen);
    $("new").close();
  } catch (code) {
    if (!$("new").open) $("new").showModal();
    if (side.current.starting) side.close();
    render();
    const key = `launchError.${code}`;
    put($("new-error"), t(key) === key ? t("launchError.failed") : t(key));
  }
  $("new-start").disabled = false;
});
document.addEventListener("click", (event) => {
  if (event.target.closest?.("[data-new]")) openNew();
  if (!event.target.closest?.("#menu")) $("menu").open = false;
});
document.addEventListener("keydown", (event) => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "n") { event.preventDefault(); openNew(); }
  if (event.key === "Escape") $("menu").open = false;
});

// A reload would lose the screens of the terminals that run here.
addEventListener("keydown", (event) => {
  if (event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) event.preventDefault();
});
addEventListener("contextmenu", (event) => { if (!event.target.closest?.("input")) event.preventDefault(); });

// Listen first, then ask for what was sent before this page was ready.
await listen("state", ({ payload }) => { onState(payload); render(); });
await listen("beat", ({ payload }) => { beat = payload; renderBeat(); side.readTalk(); });
await listen("terminal-ended", ({ payload }) => { side.terminalEnded(payload); render(); });
await listen("quit-asked", async ({ payload }) => {
  invoke("heard");
  if (await confirmed({ title: t("confirm.quitH", payload), text: t("confirm.quit"), yes: t("quit") })) invoke("quit");
});
await listen("go-to", ({ payload }) => {
  const s = sessions().find((one) => one.key === payload);
  showsPast = false;
  if (s) openSide(s);
});
await listen("close-asked", async ({ payload }) => {
  invoke("heard");
  if (payload === "stay") return invoke("hide");
  const dialog = $("closing");
  if (dialog.open) return;
  const place = t(navigator.userAgent.includes("Macintosh") ? "closing.mac" : "closing.windows");
  put($("closing-text"), t("closing.text", place));
  dialog.returnValue = "";
  dialog.showModal();
  await new Promise((done) => dialog.addEventListener("close", done, { once: true }));
  const choice = dialog.returnValue;
  if (!choice) return;
  if ($("closing-box").checked) await invoke("set_settings", { patch: { onClose: choice } }).catch(() => {});
  invoke(choice === "stay" ? "hide" : "quit");
});
const [firstState, firstBeat] = await invoke("get_state");
if (firstState && !state) onState(firstState);
beat ??= firstBeat;
render();
setInterval(() => (document.hidden ? null : render()), 1000); // ages count up, stale data shows
