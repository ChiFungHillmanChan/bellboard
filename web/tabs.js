// The strip of the terminals in this window: one line at the top of the panel, with the lamp and the name of
// each. It shows what the board knows already, so a terminal that is not chosen costs nothing here.
import { el, put } from "./dom.js";
import { sync } from "./sync.js";

/** The numbers of the terminals as they stand in the strip. `board`: those that the board has, in its order.
 *  `all`: every one of this window. `before`: the strip until now. One that the board does not have (any more)
 *  stays behind the one that it stood behind. */
export function inOrder(board, all, before) {
  const list = board.filter((id) => all.includes(id));
  const known = before.filter((id) => all.includes(id));
  known.forEach((id, i) => { if (!list.includes(id)) list.splice(i ? list.indexOf(known[i - 1]) + 1 : 0, 0, id); });
  return [...list, ...all.filter((id) => !list.includes(id))];
}

const tabsOf = (root) => [...root.querySelectorAll("[role=tab]")];
const chosenOf = (root) => root.querySelector("[aria-selected=true]");

function createTab({ id }) {
  const tab = el("button", "tab-pick", el("span", "lamp"), el("span", "tab-name"));
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", "terms");
  tab.dataset.id = id;
  const node = el("div", "tab", tab, el("button", "tab-close", "✕"));
  node.setAttribute("role", "presentation");
  for (const button of node.children) button.type = "button";
  return node;
}

/** `sessions`: { id, name, tool, folder, state, says, keys } of each terminal: `state` is that of its lamp or
 *  "ended", `says` the words for it, and `keys` its shortcut, if it has one. `chosen`: the id of the one on the
 *  screen. `onClose` also hears whether it was closed with the keyboard. */
export function drawTabs(root, sessions, chosen, { onPick, onClose, t }) {
  const [list] = root.children;
  root.hidden = !sessions.length;
  const now = JSON.stringify([chosen, sessions, t("tabs.label")]);
  if (root.drawn === now) return;
  if (!root.drawn) listen(root);
  root.drawn = now;
  root.close = onClose;
  list.setAttribute("aria-label", t("tabs.label"));
  sync(list, sessions, ({ id }) => `tab:${id}`, createTab, (node, { id, name, tool, folder, state, says, keys }) => {
    const [tab, close] = node.children;
    tab.dataset.state = state;
    tab.setAttribute("aria-selected", String(id === chosen));
    put(tab.lastElementChild, name);
    tab.title = [name, [tool, says].filter(Boolean).join(" · "), folder, keys].filter(Boolean).join("\n");
    tab.setAttribute("aria-label", [name, says].filter(Boolean).join(", "));
    tab.onclick = () => onPick(id);
    close.hidden = state !== "ended";
    close.title = t("tabs.close", name);
    close.setAttribute("aria-label", close.title);
    // The next one can be under the pointer by the second half of a double click.
    close.onclick = (event) => { if (event.detail < 2) onClose(id, event.detail === 0); };
  });
  rove(root);
  if (root.dataset.chosen !== String(chosen)) reveal(root);
  root.dataset.chosen = chosen;
  edges(root);
}

/** The Tab key stops once in the strip: where the focus is, or else at the terminal on the screen. */
function rove(root) {
  const all = tabsOf(root);
  const stop = all.find((tab) => tab.parentElement.contains(document.activeElement)) ?? chosenOf(root) ?? all[0];
  for (const tab of all) for (const button of tab.parentElement.children) button.tabIndex = tab === stop ? 0 : -1;
}

/** Slides the strip to the terminal on the screen. In the middle it has its neighbours beside it. */
const reveal = (root) => chosenOf(root)?.scrollIntoView({ block: "nearest", inline: "center" });

const FADE = 28; // as in styles.css
/** Those that wait for the user and whose lamp is out of sight, or fades, on either side. */
function away(root) {
  const { scrollLeft, clientWidth } = root.firstElementChild;
  const found = { left: [], right: [] };
  for (const tab of tabsOf(root)) {
    if (tab.dataset.state !== "waiting") continue;
    const { offsetLeft, offsetWidth } = tab.firstElementChild;
    if (offsetLeft - scrollLeft < FADE) found.left.push(tab);
    else if (offsetLeft + offsetWidth - scrollLeft > clientWidth - FADE) found.right.push(tab);
  }
  return found;
}

/** Marks the sides where more is out of sight, and where someone waits there. */
function edges(root) {
  const { scrollLeft, clientWidth, scrollWidth } = root.firstElementChild;
  const { left, right } = away(root);
  const mark = (more, waiting) => (!more ? "" : waiting.length ? "waiting" : "more");
  root.dataset.left = mark(scrollLeft > 1, left);
  root.dataset.right = mark(scrollLeft + clientWidth < scrollWidth - 1, right);
}

/** Gives the keys to the tab of this terminal. */
export const focusTab = (root, id) => tabsOf(root).find((tab) => tab.dataset.id === String(id))?.focus();

function listen(root) {
  const [list] = root.children;
  list.addEventListener("keydown", (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const all = tabsOf(root);
    const at = all.indexOf(event.target);
    if (at < 0) return;
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: -1 }[event.key];
    if (to !== undefined) all.at(to % all.length).focus();
    else if (["Delete", "Backspace"].includes(event.key) && event.target.dataset.state === "ended") root.close(Number(event.target.dataset.id), true);
    else return;
    event.preventDefault();
  });
  for (const type of ["focusin", "focusout"]) list.addEventListener(type, () => rove(root));
  // It has no scroll bar, and most mice have a wheel for one direction only.
  list.addEventListener("wheel", (event) => {
    if (event.deltaX || event.ctrlKey || list.scrollWidth <= list.clientWidth) return;
    list.scrollLeft += event.deltaY;
    event.preventDefault();
  }, { passive: false });
  list.addEventListener("scroll", () => edges(root), { passive: true });
  // The orange mark is a part of the root itself. A click on it slides to the next one that waits.
  root.addEventListener("click", (event) => {
    if (event.target !== root) return;
    const { left, right } = away(root);
    const box = list.getBoundingClientRect();
    const next = event.clientX < box.left + box.width / 2 ? left.at(-1) : right[0];
    next?.scrollIntoView({ block: "nearest", inline: "center" });
  });
  // The panel has another width. The root has that of the panel, whatever is in the strip.
  new ResizeObserver(() => { reveal(root); edges(root); }).observe(root);
}
