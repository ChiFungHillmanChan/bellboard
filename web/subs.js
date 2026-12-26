// The subagents of an agent: under its row on the board, and beside its terminal as one line that opens into a
// list. `words` has what the page's own words need: { t, span, putDoing, folder }.
import { el, put, putCut } from "./dom.js";
import { sync } from "./sync.js";

export const subName = (a) => a.description || a.type || a.id;
export const subKey = (a) => `sub:${a.id}`;
/** Those that the app has sent, and at the end how many more there are. */
export const subItems = ({ subagents, subagentTotal }) => [...subagents, ...(subagentTotal > subagents.length ? [{ id: "", more: subagentTotal - subagents.length }] : [])];

export function createSub(a) {
  if (a.more) return el("div", "more");
  const parts = { name: el("span", "name"), status: el("span", "state"), model: el("span", "model"), ago: el("span", "ago"), doing: el("div", "doing") };
  const node = el("div", "sub", el("div", "line", parts.name, parts.status, parts.model, parts.ago), parts.doing);
  node.parts = parts;
  return node;
}

/** `now`: with it the line also says what kind of subagent it is, and when it last wrote. The board has no room
 *  for that. */
export function updateSub(node, a, now, { t, span, putDoing, folder }) {
  if (a.more) return put(node, t("subMore", a.more));
  const { name, status, model, ago, doing } = node.parts;
  node.dataset.sub = a.state;
  putCut(name, subName(a));
  put(status, t(`subState.${a.state}`));
  // "inherit": the same model as its session.
  putCut(model, [now && a.type !== subName(a) && a.type, a.model !== "inherit" && a.model].filter(Boolean).join(" · "));
  ago.hidden = !now || !a.lastAt;
  if (!ago.hidden) put(ago, t("ago", span(now - a.lastAt)));
  doing.hidden = a.state !== "running";
  putDoing(doing, a.doing, folder);
}

function createPick(a) {
  if (a.more) return createSub(a);
  const node = el("button", "pick", createSub(a));
  node.type = "button";
  return node;
}

/** The line and its list in `root`. `open`: whether the list is. `chosen`: the id of the subagent whose
 *  conversation is shown. */
export function drawSubs(root, session, { open, chosen, onToggle, onPick, ...words }) {
  const [line, list] = root.children;
  root.hidden = !session?.subagentTotal;
  if (root.hidden) return void delete root.dataset.opened;
  put(line, words.t("subagents", session.subagentTotal, session.subagentRunning));
  line.setAttribute("aria-expanded", String(open));
  line.onclick = onToggle;
  list.hidden = !open;
  const now = Date.now();
  sync(list, open ? subItems(session) : [], subKey, createPick, (node, a) => {
    updateSub(a.more ? node : node.firstElementChild, a, now, words);
    if (a.more) return;
    node.onclick = () => onPick(a);
    if (a.id === chosen) node.setAttribute("aria-current", "true");
    else node.removeAttribute("aria-current");
  });
  hold(root, open ? session.key : "");
}

/** The line and room for two that run, as the first one is seldom the last. A third would be cut through
 *  its name, so that nobody takes it for the end of the list. */
const LEAST = 152;

/** An open list is as high as its rows need when the user opens it, but at least LEAST, and at most a third of
 *  the panel or what leaves the terminal its five rows (styles.css). It keeps that and slides: if it grew by
 *  itself, the tool in the terminal would get another size each time that a subagent begins or ends. */
function hold(root, opened) {
  if (root.dataset.opened === opened) return;
  root.style.cssText = opened && "flex: none; max-height: none"; // for a moment, to measure
  const { height } = root.getBoundingClientRect();
  root.style.cssText = opened && height ? `height: ${Math.max(height, LEAST)}px` : "";
  if (height || !opened) root.dataset.opened = opened;
}

/** Gives the keys to the row of a subagent, or to the line when that row is not there any more. */
export function focusSub(root, a) {
  const [line, list] = root.children;
  ([...list.children].find((node) => node.dataset.key === subKey(a)) ?? line).focus();
}
