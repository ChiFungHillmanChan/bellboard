// What the app finds and does by itself: the section "Automation" of Settings, and the word above the board that leads
// there. The app closes nothing. The user does, with the button of each line here.
import { $, button, el, put } from "./dom.js";
import { daysAgo, lampOf, memory, shortPath } from "./format.js";
import { addSection, parts, row } from "./settings.js";
import { sync } from "./sync.js";

/** One of them has to be idle for this long before anything outside the section speaks of them, in milliseconds. */
const WORTH_A_WORD = 30 * 60_000;

/** Whether one that the app has found to be idle still is. The app looks only now and then, and the board is newer. */
export function rests({ key, since }, find) {
  const s = find(key);
  return Boolean(s?.terminal) && lampOf(s) === "idle" && s.since === since && !s.subagentRunning;
}
const resting = ({ auto, find }) => auto.idle.filter((one) => rests(one, find));

/** How many are idle and what they hold, or an empty string. */
export function idleWords(ctx) {
  const list = resting(ctx);
  if (!list.some(({ since }) => Date.now() - since >= WORTH_A_WORD)) return "";
  return ctx.t("idle.sum", list.length, memory(list.reduce((sum, { mb }) => sum + mb, 0)));
}

/** So many of these names, and before them how many more there are. */
export const few = (names, most) => [Math.max(0, names.length - most), ...names.slice(0, most)];

let now = null; // as the section was last drawn
/** A time or a size, which is only whole on one line. */
const whole = (text) => text.replaceAll(" ", "\u00a0");

let asked = null; // the button whose question came last, if it had the focus: the dialog has that while it is open

/** After the line at this place has gone, and the focus with it: who closes one after the other with the keyboard goes on
 *  from the next line that is left, from the one before when there is none, or from the title. */
function goOn(lines, place, title) {
  const left = (some) => some.filter((line) => line.isConnected);
  title.tabIndex = -1;
  (left(lines.slice(place))[0]?.control ?? left(lines.slice(0, place)).at(-1)?.control ?? title).focus();
}

function drawIdle(node, ctx) {
  const { find, nameOf, fullName, apart, toolOf, span, t } = ctx;
  const [title, about, rows] = node.children;
  const [dialog, lines, list] = [$("confirm"), [...rows.children], resting(ctx)];
  const has = dialog.open ? asked : document.activeElement;
  const place = lines.findIndex(({ control }) => control === has);
  put(title, t("idle.h"));
  put(about, t(list.length ? "idle.about" : "idle.none"));
  rows.hidden = !list.length;
  sync(rows, list, ({ key }) => key, ({ key }) => row({ control: button("btn", ({ currentTarget }) => {
    asked = document.activeElement === currentTarget ? currentTarget : null;
    now.closeIdle(key);
  }) }), (line, { key, since, mb, runs }) => {
    const s = find(key);
    const facts = [toolOf(s), apart(s).folder, t("idle.for", whole(span(Date.now() - since))), whole(memory(mb)), runs.length && t("idle.runs", ...few(runs, 2))];
    line.update({ label: nameOf(s), facts: facts.filter(Boolean).join(" · ") });
    line.querySelector("b").title = s.cwd;
    put(line.control, t("shut"));
    line.control.setAttribute("aria-label", t("tabs.close", fullName(s)));
  });
  if (place < 0 || lines[place].isConnected) return;
  if (!dialog.open) return goOn(lines, place, title);
  // Nothing behind a question can have the focus. When the dialog closes it finds nobody to give it back to.
  dialog.addEventListener("close", () => {
    const has = document.activeElement;
    if (has === document.body || dialog.contains(has)) goOn(lines, place, title);
  }, { once: true });
}

/** The page's own words for a code that the app wrote down. They are about then: the user reads them later. */
function whyOf({ why }, { reason, t }) {
  const key = `did.why.${why}`;
  return t(key) === key ? reason(why) : t(key);
}

/** What happened, in a sentence, or only the name of the agent when there are no words for that yet. */
function sentenceOf(one, ctx) {
  const name = ctx.nameOf({ ...one, cwd: one.folder });
  const key = `did.says.${one.kind}`;
  const words = ctx.t(key, name, whyOf(one, ctx));
  return words === key ? name : words;
}

function timeOf(at, t) {
  const [day, ago] = [new Date(at), daysAgo(Date.now(), at)];
  const date = ago < 2 ? t(`day.${ago}`) : day.toLocaleDateString(t("htmlLang"), { month: "short", day: "numeric" });
  return `${date} ${day.toLocaleTimeString(t("htmlLang"), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })}`;
}

let written = []; // what the log was last drawn from
/** It can be long and changes rarely, so it is not drawn again each time the page is. */
function drawLog(node, ctx) {
  const { log, lang, state, toolOf, t } = ctx;
  const from = [log, lang, new Date().toDateString()]; // "Today" is another day tomorrow
  if (from.every((one, i) => one === written[i])) return;
  written = from;
  const [title, none, rows] = node.children;
  put(title, t("did.h"));
  put(none, t("did.none"));
  none.hidden = log.length > 0;
  rows.hidden = !log.length;
  rows.replaceChildren(...log.map((one) => {
    const about = [toolOf(one), shortPath(one.folder, state.home)].filter(Boolean).join(" · ");
    return el("div", "did", el("span", "at", timeOf(one.at, t)), el("div", "", el("p", "", sentenceOf(one, ctx)), el("p", "small", about)));
  }));
}

addSection({
  id: "automation",
  title: "sections.automation",
  mark: idleWords,
  draw(root, ctx) {
    now = ctx;
    const [idle, did] = parts(root, () => ["idle-list", "did"].map((id) => {
      const node = el("section", "project", el("h3"), el("p", "small"), el("div", "rows"));
      node.id = id;
      return node;
    }));
    drawIdle(idle, ctx);
    drawLog(did, ctx);
  },
});
