// The Settings view: the list of sections, and the one that is chosen. It covers the board, and is
// drawn where the board is drawn, so it stands still while nobody looks.
import { $, button, createMeter, el, put, putMeter } from "./dom.js";
import { clock, freshness, shortPath } from "./format.js";
import { keysOf } from "./keys.js";
import { sync } from "./sync.js";

/** Every section there can be, in the order of the list. */
const ORDER = ["general", "agents", "accounts", "automation", "phone", "calls", "about"];
const sections = [];
let chosen = null;
let entered = null; // the one that the user has come to and that knows it
let ctx = null; // as the page was last drawn

/** `title`: a key of i18n.js. `draw(root, ctx)`: called when the section is shown and each time the
 *  page is drawn while it is. `root` is always the same node, empty at first; what is in it has to be
 *  updated in place, or a button would be replaced under the mouse. `ctx` is made in app.js.
 *  `mark(ctx)`: what in it wants to be seen, in a few words, or an empty string.
 *  `enter(ctx)`: called each time the user comes to it, to ask for what is only read then. */
export function addSection({ id, title, draw, mark = () => "", enter = () => {} }) {
  const [heading, root] = [el("h3"), el("div", "section")];
  sections.push({ id, title, draw, mark, enter, heading, root, node: el("section", "", heading, root) });
  sections.sort((a, b) => ORDER.indexOf(a.id) - ORDER.indexOf(b.id));
}

export const settingsOpen = () => !$("settings").hidden;
export const sectionOpen = (id) => settingsOpen() && chosen?.id === id;

function show(open) {
  $("settings").hidden = !open;
  $("home").hidden = open;
  $("split").classList.toggle("covered", open);
  $("open-settings").setAttribute("aria-expanded", String(open));
}

/** Without an id it is the section that was shown last. */
export function openSettings(id) {
  chosen = sections.find((s) => s.id === id) ?? chosen ?? sections[0];
  entered = null;
  show(true);
  drawSettings(ctx);
  reveal();
  $("settings-h").focus();
}

export function closeSettings() {
  if (!settingsOpen()) return;
  show(false);
  $("open-settings").focus();
}

/** In a narrow window the list is one line that slides. In its middle the chosen one has its neighbours beside it. */
const reveal = () => $("settings-nav").querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "center" });
/** Not each time the page is drawn: whoever slides the list looks for another section. */
let wide = 0;
new ResizeObserver(([{ contentRect }]) => {
  if (contentRect.width === wide) return;
  wide = contentRect.width;
  reveal();
}).observe($("settings-nav"));

export function drawSettings(next) {
  ctx = next;
  if (!settingsOpen() || !ctx?.state) return;
  const create = (s) => button("", () => { chosen = s; drawSettings(ctx); reveal(); });
  sync($("settings-nav"), sections, (s) => s.id, create, (node, s) => {
    put(node, ctx.t(s.title));
    if (s === chosen) node.setAttribute("aria-current", "true");
    else node.removeAttribute("aria-current");
    node.title = s.mark(ctx);
    node.classList.toggle("marked", Boolean(node.title));
  });
  if ($("settings-body").firstChild !== chosen.node) {
    $("settings-body").replaceChildren(chosen.node);
    $("settings-body").scrollTop = 0;
  }
  put(chosen.heading, ctx.t(chosen.title));
  chosen.draw(chosen.root, ctx);
  if (entered === chosen) return;
  entered = chosen;
  chosen.enter(ctx);
}

// ---- what a section is made of. Each of these gives a node with an `update`, which takes the same
// things again, any of them, and changes only what is different.

/** A sentence of the page's own, in which each command, which is what stands in quotation marks, stays on one line. Not
 *  for a text with something from outside in it: a folder can have such marks in its name too. */
function say(node, text) {
  if (node.textContent === text) return;
  node.replaceChildren(...text.split(/(“.+?”|「.+?」)/).map((part, i) => (i % 2 ? el("span", "command", part) : part)));
}

/** One setting: its name and one plain sentence on the left, its control, if it has one, on the right. `facts`: in place
 *  of `hint`, for what comes from outside. */
export function row(props) {
  const [name, sentence, place] = [el("b"), el("p", "small"), el("div", "control")];
  const node = el("div", "pref", el("div", "", name, sentence), place);
  node.update = ({ label, hint, facts, control }) => {
    if (label !== undefined) put(name, label);
    if (hint !== undefined) say(sentence, hint);
    if (facts !== undefined) put(sentence, facts);
    if (control && control !== node.control) place.replaceChildren(node.control = control);
    // For who cannot see that they stand side by side.
    if (node.control?.getAttribute("role") === "group") node.control.setAttribute("aria-label", name.textContent);
  };
  node.update(props);
  return node;
}

/** One of a few. `options`: for each its value, its words, and their language if that is always the same. */
export function choice(props) {
  const node = el("div", "seg");
  node.setAttribute("role", "group");
  let now = { options: [] };
  node.update = (props) => {
    now = { ...now, ...props };
    sync(node, now.options, ([value]) => String(value), ([value]) => button("", () => now.onPick(value)), (one, [value, label, lang]) => {
      put(one, label);
      if (lang) one.lang = lang;
      one.setAttribute("aria-pressed", String(value === now.value));
    });
  };
  node.update(props);
  return node;
}

/** On or off. `label`: for who cannot see the name beside it. `disabled`: it cannot be moved now. */
export function toggle(props) {
  let now = {};
  const node = button("switch", () => now.onChange(!now.on));
  node.append(el("i"));
  node.setAttribute("role", "switch");
  node.update = (props) => {
    now = { ...now, ...props };
    node.setAttribute("aria-checked", String(Boolean(now.on)));
    node.setAttribute("aria-label", now.label ?? "");
    node.disabled = Boolean(now.disabled);
  };
  node.update(props);
  return node;
}

/** The fixed parts of a section, made the first time. */
export function parts(root, make) {
  if (!root.childElementCount) root.append(...make());
  return root.children;
}

const onMac = () => document.documentElement.classList.contains("mac");

// ---- the sections

/** What there is to choose from. A setting that is not here is on or off. */
const OPTIONS = {
  lang: () => [["zh", "中文", "zh-Hant"], ["en", "English", "en"]],
  refreshMs: (t) => [1000, 5000].map((ms) => [ms, t("seconds", ms / 1000)]),
  notify: (t) => ["off", "waiting", "all"].map((value) => [value, t(`notify.${value}`)]),
  onClose: (t) => ["ask", "stay", "quit"].map((value) => [value, t(`close.${value}`)]),
};

/** The app's own settings, one row each, by the names that `set_settings` has for them. */
function drawOwn(root, ids, { state, lang, t, set }) {
  const values = { ...state.settings, lang }; // the language that is used, also when none was chosen
  sync(root, ids, (id) => id, (id) => {
    const pick = (value) => set({ [id]: value });
    return row({ control: OPTIONS[id] ? choice({ onPick: pick }) : toggle({ onChange: pick }) });
  }, (node, id) => {
    const label = t(`set.${id}.name`);
    node.update({ label, hint: t(`set.${id}.hint`) });
    node.control.update(OPTIONS[id] ? { value: values[id], options: OPTIONS[id](t) } : { on: values[id], label });
  });
}

/** The shortcuts of the window (keys.js), or the first and the last of several, and what they do. */
const SHORTCUTS = [["new", "tabs.add"], ["next", "tabs.next"], ["prev", "tabs.prev"], ["nth:1 nth:9", "shortcuts.nth"], ["wide", "wide"], ["say", "shortcuts.say"], ["settings", "settings"]];

/** They never change, so this is written once for each language and not each time the page is drawn. */
function drawShortcuts(node, { lang, t }) {
  if (node.dataset.lang === lang) return;
  node.dataset.lang = lang;
  const rows = SHORTCUTS.map(([what, name]) => {
    const [first, last] = what.split(" ").flatMap((one) => keysOf(one, onMac())).map((keys) => el("kbd", "", keys));
    const between = t(what.includes(" ") ? "shortcuts.to" : "shortcuts.or");
    return row({ label: t(name), control: last ? el("span", "small", first, ` ${between} `, last) : first });
  });
  node.replaceChildren(el("h3", "", t("shortcuts.h")), el("div", "rows", ...rows), el("p", "small", t("shortcuts.hint")));
}

addSection({
  id: "general",
  title: "sections.general",
  draw(root, ctx) {
    const [rows, shortcuts] = parts(root, () => {
      const shortcuts = el("section", "project");
      shortcuts.id = "shortcuts";
      return [el("div", "rows"), shortcuts];
    });
    drawOwn(rows, Object.keys(OPTIONS), ctx);
    drawShortcuts(shortcuts, ctx);
  },
});

/** Which tools this computer has, and what can be done with each. Of those that it does not have, only the ones that
 *  Bellboard reads in full have a row of their own. The app looks for them by itself now and then, and tells the page
 *  only of what has changed: drawing this looks for nothing. */
addSection({
  id: "agents",
  title: "sections.agents",
  draw(root, { state, tools, t }) {
    const [rows, elsewhere] = parts(root, () => [el("div", "rows"), el("p", "small")]);
    const missing = tools.filter((tool) => !tool.installed);
    const others = missing.filter((tool) => !tool.full).map((tool) => tool.name);
    const list = [...tools.filter((tool) => tool.installed), ...missing.filter((tool) => tool.full)];
    if (others.length) list.push({ id: "others", name: t("agents.others"), others });
    sync(rows, list, (one) => one.id, ({ others }) => {
      const node = row({});
      node.found = [el("span"), el("span", "path")];
      node.firstChild.append(el("p", "small", ...node.found));
      if (others) node.querySelector("b").after(node.others = el("p", "small"));
      return node;
    }, (node, { name, installed, path, full, others }) => {
      node.update({ label: name, hint: t(full ? "agents.full" : "agents.basic") });
      if (others) put(node.others, t("agents.names", ...others));
      node.classList.toggle("absent", !installed);
      const [found, place] = node.found;
      put(found, installed ? `${t("agents.found")} ` : t(others ? "agents.missingOne" : "agents.missing"));
      put(place, shortPath(path ?? "", state.home));
      if (place.title !== (path ?? "")) place.title = path ?? "";
    });
    put(elsewhere, t("agents.elsewhere"));
  },
});

/** The makers' own remote control. What leaves the computer while it is on stands above the switch. */
addSection({
  id: "phone",
  title: "sections.phone",
  draw(root, ctx) {
    const [about, makers, own] = parts(root, () => [el("p", "small"), el("div", "rows"), el("div", "rows")]);
    put(about, ctx.t("phoneAbout"));
    sync(makers, ctx.tools.filter((tool) => tool.phone), (tool) => tool.id, () => row({}), (node, { id, name }) => {
      node.update({ label: name, hint: ctx.t(`confirm.phone.${id}`) });
    });
    drawOwn(own, ["phoneNew"], ctx);
  },
});

/** Everything that the app asks of other programs or of the internet by itself. What is new there has
 *  to be here too. */
addSection({
  id: "calls",
  title: "sections.calls",
  draw(root, ctx) {
    const [about, rows, needed] = parts(root, () => [el("p", "small"), el("div", "rows"), el("div", "rows")]);
    const mac = onMac(); // only there a menu bar can show it, and a shell is asked
    put(about, ctx.t("local"));
    drawOwn(rows, ["updates", "usage", ...(mac ? ["barUsage"] : [])], ctx);
    // The board does not work without these, so they have no switch.
    sync(needed, ["agents", ...(mac ? ["shell"] : []), "line", "schedules"], (id) => id, () => row({}), (node, id) => {
      node.update({ label: ctx.t(`needed.${id}.name`), hint: ctx.t(`needed.${id}.hint`) });
    });
  },
});

addSection({
  id: "about",
  title: "sections.about",
  mark: ({ newer, t }) => (newer ? t("update.to", newer.version) : ""),
  draw(root, { t, span, beat, version, newer, update }) {
    const [rows] = parts(root, () => {
      const list = el("div", "rows", row({ control: button("btn go", () => ctx.update()) }), row({}), row({}));
      const [app, fresh, cost] = list.children;
      [app.control.id, fresh.id, cost.id] = ["update", "fresh", "cost"];
      return [list];
    });
    const [app, fresh, cost] = rows.children;
    app.update({ label: `Bellboard ${version ?? ""}`, hint: newer ? t("about.newer", newer.version) : t("about.none") });
    app.control.hidden = !newer;
    if (newer) {
      app.control.disabled = newer.percent !== null;
      app.control.title = newer.notes;
      put(app.control, newer.percent === null ? t("update.to", newer.version) : t("update.loading", newer.percent));
    }
    if (!beat) return;
    const { stale, forMs } = freshness(Date.now(), beat.at, beat.everyMs);
    fresh.classList.toggle("stale", stale);
    fresh.update({ label: t("about.fresh"), hint: stale ? t("staleFor", span(forMs)) : t("updatedAt", clock(beat.at)) });
    cost.update({ label: t("about.cost"), hint: t("cost", beat.rssMb, beat.cpuPct.toFixed(1), beat.ms.toFixed(1)) });
  },
});

// ---- the accounts of the tools, and which one new agents use
addSection({
  id: "accounts",
  title: "sections.accounts",
  draw(root, ctx) {
    const { state, t, toolName } = ctx;
    const [about, tools, add, promise] = parts(root, () => {
      const add = button("btn", () => ctx.addAccount());
      add.id = "account-add";
      return [el("p", "small"), el("div"), el("div", "", add), el("p", "small")];
    });
    const of = (tool) => state.accounts.filter((a) => a.tool === tool);
    const used = [...new Set(state.accounts.map((a) => a.tool))];
    put(about, used.some((tool) => of(tool).length > 1) ? t("accounts.pick") : used.length ? "" : t("accounts.empty"));
    about.hidden = !about.textContent;
    add.hidden = promise.hidden = !used.length;
    put(add.firstChild, t("accounts.add"));
    put(promise, t("accounts.hint"));
    sync(tools, used, (tool) => tool, () => el("section", "project", el("h3"), el("div", "rows")), (node, tool) => {
      put(node.firstChild, toolName(tool));
      node.lastChild.setAttribute("role", "group");
      node.lastChild.setAttribute("aria-label", toolName(tool));
      sync(node.lastChild, of(tool), (a) => a.id, createAccount, (one, a) => updateAccount(one, a, of(tool).length > 1, ctx));
    });
  },
});

function createAccount({ tool, name }) {
  const pick = el("input");
  Object.assign(pick, { type: "radio", name: `account-${tool}` });
  pick.addEventListener("change", () => ctx.chooseAccount(tool, name));
  const p = { pick, name: el("b"), plan: el("span", "tag"), use: el("span", "use"), email: el("p", "small"), limits: el("div", "account-limits"), at: el("p", "small") };
  const node = el("div", "account", el("label", "line", pick, p.name, p.plan, p.use), p.email, p.limits, p.at);
  node.parts = p;
  return node;
}

function updateAccount(node, a, several, { state, t, span, accountName }) {
  const p = node.parts;
  p.pick.hidden = !several;
  p.pick.checked = a.chosen;
  node.classList.toggle("chosen", several && a.chosen);
  put(p.name, accountName(a));
  put(p.plan, a.plan);
  p.plan.hidden = !a.plan;
  put(p.use, several ? t(a.chosen ? "accounts.used" : "accounts.use") : "");
  put(p.email, a.email);
  p.email.hidden = !a.email;
  sync(p.limits, a.limits, (l) => `${l.models ?? ""}:${l.minutes}`, () => el("div", "line", el("span", "small"), createMeter(), el("span", "resets")), (line, l) => {
    const [name, meter, resets] = line.children;
    const length = l.minutes % 1440 ? t("accounts.hours", l.minutes / 60) : t("dur.d", l.minutes / 1440);
    put(name, [l.models, length].filter(Boolean).join(" · "));
    putMeter(meter, l.percent);
    const at = new Date(l.resetsAt * 1000);
    const soon = at - Date.now() < 20 * 3_600_000;
    put(resets, l.resetsAt ? t("accounts.resets", at.toLocaleString(t("htmlLang"), { ...(soon ? {} : { month: "short", day: "numeric" }), hour: "2-digit", minute: "2-digit", hourCycle: "h23" })) : "");
  });
  const unknown = a.tool === "claude" ? "accounts.noneClaude" : state.settings.usage ? "accounts.none" : "accounts.off";
  put(p.at, a.signedIn === false ? t("accounts.signedOut") : a.limits.length ? t("accounts.at", span(Date.now() - a.at)) : t(unknown));
}
