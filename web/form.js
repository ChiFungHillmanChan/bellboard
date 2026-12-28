// What the two dialogs share in which the user says what starts: the one for a new agent (app.js) and the one for a
// schedule (schedules.js).
import { el, put } from "./dom.js";
import { shortPath } from "./format.js";
import { sync } from "./sync.js";

const { invoke } = window.__TAURI__.core;

/** A card around an input that nobody sees, so the ring of the focus is around the card. A script says when: the oldest
 *  WebKit that the app runs in has no `:has()`. */
export function card(input) {
  const node = el("label", "tool", input, el("span"));
  input.addEventListener("focus", () => node.classList.toggle("focus", input.matches(":focus-visible")));
  input.addEventListener("blur", () => node.classList.remove("focus"));
  return node;
}

/** One of a few, as cards. `name`: of the group. `cards`: for each its value and its words. */
export function drawCards(box, name, cards, chosen, onPick) {
  sync(box, cards, ([value]) => value, ([value]) => {
    const input = Object.assign(el("input"), { type: "radio", name, value });
    input.addEventListener("change", () => onPick(value));
    return card(input);
  }, (node, [value, words]) => {
    const [input, label] = node.children;
    input.checked = value === chosen;
    node.classList.toggle("chosen", input.checked);
    put(label, words);
  });
}

/** What there is to choose from in a menu: for each its value and its words. */
export function drawOptions(select, options, chosen) {
  sync(select, options, ([value]) => String(value), ([value]) => Object.assign(el("option"), { value }), (node, [, words]) => put(node, words));
  select.value = String(chosen);
}

/** Folders from before. A click puts one into the field. */
export function drawFolders(box, folders, home, onPick) {
  sync(box, folders, (folder) => folder, (folder) => {
    const node = Object.assign(el("button"), { type: "button", title: folder });
    node.addEventListener("click", () => onPick(folder));
    return node;
  }, (node, folder) => put(node, shortPath(folder, home)));
}

/** What the rules for accounts say of the folder in such a dialog. The app is the only one that compares folders, so it is
 *  asked, from its memory and not from the disk: when the dialog is drawn with another tool or folder than the last time,
 *  only where there is a rule for this tool, and one question at a time. Until it has answered, the last answer stands.
 *  `drawn`: draws the dialog again. */
export function createRuleOf(drawn) {
  let [known, rule, asking] = ["", null, false];
  return (tool, folder, rules) => {
    const own = rules.filter((one) => one.tool === tool);
    if (!own.length) return null;
    const now = JSON.stringify([tool, folder, own]);
    if (now !== known && !asking) {
      asking = true;
      invoke("rule_for", { tool, folder }).catch(() => null).then((answer) => {
        [known, rule, asking] = [now, answer, false];
        drawn();
      });
    }
    return rule?.tool === tool ? rule : null;
  };
}

/** The account of a new agent for which the user has not picked one. Asked right before it is used: who presses Enter in
 *  the field of the folder does not wait for the answer above. */
export async function accountIn(tool, folder, rules, chosenName) {
  const rule = rules.some((one) => one.tool === tool) ? await invoke("rule_for", { tool, folder }) : null;
  return rule?.name ?? chosenName(tool);
}

/** The upper part of such a dialog slides where the window is low. A line says then that it goes on behind the foot. The
 *  answer draws that line: it has to be right as soon as the dialog has been drawn. */
export function slides(form) {
  const upper = form.firstElementChild;
  const mark = () => form.classList.toggle("slides", upper.scrollHeight > upper.clientHeight);
  new ResizeObserver(() => {
    mark();
    // It has less room now, or more. Whoever types there goes on seeing it.
    if (upper.contains(document.activeElement)) document.activeElement.scrollIntoView({ block: "nearest" });
  }).observe(upper);
  // Of a box for several lines a browser shows only the line with the cursor to who comes there with the keyboard. Under
  // the mouse nothing may move.
  let tab = false;
  form.addEventListener("keydown", ({ key }) => { tab = key === "Tab"; });
  form.addEventListener("pointerdown", () => { tab = false; });
  upper.addEventListener("focusin", ({ target }) => { if (tab) target.scrollIntoView({ block: "nearest" }); });
  return mark;
}
