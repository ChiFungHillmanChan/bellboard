import { clock, duration, freshness, lampOf, shortPath, withoutFolder } from "./format.js";
import { pickLang, t as translate, TEXT } from "./i18n.js";
import { sync } from "./sync.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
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

// ---- small DOM helpers. Session text only ever goes in through textContent.
function el(tag, cls, ...children) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  node.append(...children);
  return node;
}
function put(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

// ---- one session
const lastPart = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

function createRow(session) {
  const name = el("span", "name");
  const tool = el("span", "tag");
  const kind = el("span", "tag");
  const status = el("span", "state");
  const age = el("span", "age");
  const doing = el("div", "doing");
  const ago = el("span", "ago");
  const toggle = el("button", "subs-toggle");
  const subs = el("div", "subs");
  toggle.type = "button";
  toggle.addEventListener("click", () => {
    if (!opened.delete(session.key)) opened.add(session.key);
    render();
  });
  const row = el("div", "row", el("span", "lamp"), el("div", "", el("div", "line", name, tool, kind, status, age), el("div", "line", doing, ago), toggle, subs));
  row.parts = { name, tool, kind, status, age, doing, ago, toggle, subs };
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
  put(p.name, s.name || lastPart(s.cwd) || s.key);
  p.name.title = s.cwd;
  put(p.tool, state.tools.find((tool) => tool.id === s.tool)?.name ?? s.tool);
  p.kind.hidden = s.kind !== "background";
  put(p.kind, t("background"));
  put(p.status, t(`state.${s.status === "shell" ? "shell" : lamp}`));
  put(p.age, s.startedAt ? t(lamp === "stalled" ? "startedAgo" : "openFor", span(now - s.startedAt)) : "");
  putDoing(p.doing, s.doing, s.cwd, lamp === "open" ? "noProgress" : "noDoing");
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

function render() {
  document.documentElement.lang = t("htmlLang");
  for (const node of document.querySelectorAll("[data-t]")) put(node, t(node.dataset.t));
  for (const button of document.querySelectorAll("[data-set]")) {
    const { set, value } = button.dataset;
    if (set === "refreshMs") put(button, t("seconds", value / 1000));
    const chosen = set === "lang" ? lang : String(state?.settings[set]);
    button.setAttribute("aria-pressed", String(chosen === value));
  }

  const counts = state?.counts ?? { working: 0, waiting: 0, idle: 0, open: 0, stalled: 0 };
  const shown = Object.keys(TEXT.en.count).filter((k) => (k !== "stalled" && k !== "open") || counts[k] > 0);
  sync($("counts"), state ? shown : [], (k) => k, () => {
    return el("li", "", el("span", "lamp"), el("b"), el("span"));
  }, (node, k) => {
    node.dataset.state = k;
    put(node.children[1], String(counts[k]));
    put(node.children[2], t(`count.${k}`));
  });

  const source = state?.source;
  const notice = failure ?? (source === "none" ? [t("sourceNone"), state.lastError].filter(Boolean).join(" ") : source === "cli" ? t("sourceCli") : "");
  $("notice").hidden = !notice;
  put($("notice"), notice);

  const groups = state?.groups ?? [];
  $("empty").hidden = groups.length > 0;
  put($("empty-text"), t(state ? "boardEmpty" : "starting"));
  $("empty-hint").hidden = !state;
  put($("empty-folder"), state ? t("watching", shortPath(state.folder, state.home)) : "");
  sync($("board"), groups, (g) => g.root, createGroup, (node, g) => {
    put(node.parts.name, g.project);
    put(node.parts.root, shortPath(g.root, state.home));
    node.parts.root.title = g.root;
    sync(node.parts.rows, g.sessions, (s) => s.key, createRow, updateRow);
  });
  for (const key of opened) if (!groups.some((g) => g.sessions.some((s) => s.key === key))) opened.delete(key);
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
  $("new").showModal();
  renderNew();
  $("folder").focus();
}

$("new-cancel").addEventListener("click", () => $("new").close());
$("new-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!chosen) return put($("new-error"), t("launchError.noTool"));
  const typed = $("folder").value.trim();
  $("new-start").disabled = true;
  try {
    await invoke("launch", { tool: chosen, folder: typed });
    const folder = typed.startsWith("~") ? state.home + typed.slice(1) : typed;
    recent = [folder, ...recent.filter((f) => f !== folder)].slice(0, 6);
    localStorage.setItem("folders", JSON.stringify(recent));
    localStorage.setItem("tool", chosen);
    $("new").close();
  } catch (code) {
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

// Listen first, then ask for what was sent before this page was ready.
await listen("state", ({ payload }) => { onState(payload); render(); });
await listen("beat", ({ payload }) => { beat = payload; renderBeat(); });
const [firstState, firstBeat] = await invoke("get_state");
if (firstState && !state) onState(firstState);
beat ??= firstBeat;
render();
setInterval(() => (document.hidden ? null : render()), 1000); // ages count up, stale data shows
