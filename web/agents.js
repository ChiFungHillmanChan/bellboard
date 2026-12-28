// The tools: the section "Agents" of Settings, and the dialog with which the user adds one of their own, by a name and the
// command that they type for it. What can be added, and whether its program is there, is for the app to say
// (core/src/own.rs).
import { inList, keepPlace } from "./auto.js";
import { $, button, el, put, putCut } from "./dom.js";
import { shortPath } from "./format.js";
import { addSection, parts, row } from "./settings.js";
import { sync } from "./sync.js";

let ctx = null; // as the page was last drawn

/** Which tools this computer has, and what can be done with each: sign in, in the tool's own way, and take away one that
 *  the user has added. Of those that it does not have, only the ones that Bellboard reads in full and those of the user
 *  have a row of their own. The app looks for them by itself now and then, and tells the page only of what has changed:
 *  drawing this looks for nothing. */
addSection({
  id: "agents",
  title: "sections.agents",
  draw(root, next) {
    ctx = next;
    const { state, tools, t, accountOf, chosenName } = ctx;
    const [about, rows, more, elsewhere] = parts(root, () => {
      const add = Object.assign(button("btn", openOwn), { id: "own-add" });
      return [el("p", "small"), el("div", "rows"), el("div", "add", add), el("p", "small")];
    });
    put(about, t("agents.signInAbout"));
    put(more.firstChild, t("own.add"));
    const missing = tools.filter((tool) => !tool.installed);
    const others = missing.filter((tool) => !tool.full && !tool.own).map((tool) => tool.name);
    const list = [...tools.filter((tool) => tool.installed), ...missing.filter((tool) => tool.full || tool.own)];
    if (others.length) list.push({ id: "+", name: t("agents.others"), others });
    const create = ({ id, others }) => {
      const meant = (act) => (event) => { if (event.detail < 2 && ctx.isMeant()) act(id); };
      const [login, away] = [button("btn", meant((id) => ctx.signIn(id))), inList("btn", meant((id) => ctx.removeOwn(id)))];
      const node = row(others ? {} : { control: el("div", "pair", login, away) });
      node.found = [el("span"), el("span", "path")];
      node.firstChild.append(el("p", "small", ...node.found));
      if (others) node.querySelector("b").after(node.others = el("p", "small"));
      return node;
    };
    const update = (node, { id, name, installed, path, full, own, login, others }) => {
      node.update({ label: name, hint: t(full ? "agents.full" : "agents.basic") });
      if (others) put(node.others, t("agents.names", ...others));
      node.classList.toggle("absent", !installed);
      const [found, place] = node.found;
      put(found, installed ? `${t("agents.found")} ` : t(others ? "agents.missingOne" : "agents.missing"));
      put(place, shortPath(path ?? "", state.home));
      if (place.title !== (path ?? "")) place.title = path ?? "";
      if (others) return;
      const [enter, away] = node.control.children;
      const has = [Boolean(installed && login), own];
      for (const [part, shown] of [[enter, has[0]], [away, has[1]], [node.control, has[0] || has[1]]]) if (part.hidden === shown) part.hidden = !shown;
      // For which account that is, where there is more than one.
      putCut(enter, t("agents.signIn"), t("agents.signInTo", login + accountOf({ tool: id, account: chosenName(id) })));
      put(away, t("remove"));
      for (const [part, words] of [[enter, t("agents.signInName", name)], [away, t("own.removeName", name)]]) if (part.getAttribute("aria-label") !== words) part.setAttribute("aria-label", words);
    };
    keepPlace(rows, () => more.firstChild, () => sync(rows, list, (one) => one.id, create, update));
    put(elsewhere, t("agents.elsewhere"));
  },
});

// ---- the dialog

const FIELDS = ["name", "program", "login"];
/** Beside which field a refusal stands. What is not here is about none of them. */
const BESIDE = { badName: "name", badCommand: "program", runsOthers: "program", isKnown: "program", notInstalled: "program", badLogin: "login" };

let saving = false; // the app has not answered yet

function openOwn() {
  if ($("own").open || saving) return;
  for (const field of FIELDS) $(`own-${field}`).value = "";
  refuse(null);
  $("own").showModal();
  $("own-name").focus();
}

/** Says why it was refused, or nothing any more. Answers the field that it is about. */
function refuse(code) {
  const at = BESIDE[code];
  for (const field of FIELDS) {
    put($(`own-${field}-error`), at === field ? ctx.ownReason(code) : "");
    $(`own-${field}`).setAttribute("aria-invalid", String(at === field));
  }
  put($("own-error"), code && !at ? ctx.ownReason(code) : "");
  return at;
}

async function save() {
  if (saving) return;
  $("own-save").disabled = saving = true;
  const own = Object.fromEntries(FIELDS.map((field) => [field, $(`own-${field}`).value.trim()]));
  const code = await ctx.addOwn(own).then(() => null, String);
  $("own-save").disabled = saving = false;
  if (!$("own").open) return code === null ? undefined : ctx.ownFailed(own.name || own.program, code);
  if (code === null) return $("own").close();
  $(`own-${refuse(code) ?? "name"}`).focus();
}

for (const field of FIELDS) $(`own-${field}`).addEventListener("input", () => refuse(null));
$("own-cancel").addEventListener("click", () => $("own").close());
$("own-form").addEventListener("submit", (event) => {
  event.preventDefault();
  save();
});
