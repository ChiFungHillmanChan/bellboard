// Markdown as agents write it: headings, lists, tables, code, and the marks inside a line. `parse` reads a text into
// plain parts, and `draw` builds elements from them. No text becomes HTML on the way: every word goes into a text node,
// like all other text of a session, and the address of a link is shown, never followed.
import { el } from "./dom.js";

/** How deep lists and quotes may stand in each other, and how often the marks of one text may look for their other
 *  half. A session can hold a text that was written to cost much. Past these it is shown as it was written. */
const DEEPEST = 8;
const LOOKS = 20000;

const FENCE = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*))?$/;
const QUOTE = /^ {0,3}> ?/;
const ITEM = /^( *)([-*+]|\d{1,9}[.)])(?: +(.*))?$/;
const TASK = /^\[([ xX])\](?: +|$)/;
const WORD = /[\p{L}\p{N}]/u;
const MARKS = "\\`*_{}[]()#+-.!|<>~";

const isBlank = (line) => line.trim() === "";
/** `---`, `***` or `___`, with spaces between if the writer liked. */
const isRule = (line) => /^ {0,3}[-*_]/.test(line) && /^(-{3,}|\*{3,}|_{3,})$/.test(line.replace(/[ \t]/g, ""));

/** The cells of one row of a table. A `|` inside code, or after a backslash, belongs to its cell. */
function cells(line) {
  const out = [];
  let cell = "", ticks = false;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (c === "\\" && line[i + 1] === "|") cell += line[++i];
    else if (c === "|" && !ticks) { out.push(cell); cell = ""; }
    else { if (c === "`") ticks = !ticks; cell += c; }
  }
  out.push(cell);
  if (out.length > 1 && isBlank(out[0])) out.shift();
  if (out.length > 1 && isBlank(out[out.length - 1])) out.pop();
  return out.map((text) => text.trim());
}

/** The row under the head of a table says how each column is aligned, or null if this is no such row. */
function aligned(line) {
  if (!line || !line.includes("-") || !(line.includes("|") || /^ *:?-+:? *$/.test(line))) return null;
  const marks = cells(line);
  if (!marks.every((mark) => /^:?-+:?$/.test(mark))) return null;
  return marks.map((mark) => (mark.endsWith(":") ? (mark.startsWith(":") ? "center" : "right") : ""));
}

const startsTable = (lines, i) => lines[i].includes("|") && aligned(lines[i + 1])?.length === cells(lines[i]).length;

/** Whether a paragraph ends before this line, without an empty line between. */
const startsBlock = (lines, i, depth) =>
  FENCE.test(lines[i]) || HEADING.test(lines[i]) || isRule(lines[i]) || startsTable(lines, i) || (depth < DEEPEST && (QUOTE.test(lines[i]) || ITEM.test(lines[i])));

export function parse(text) {
  return blocks(String(text).replace(/\r\n?/g, "\n").split("\n"), 0, { left: LOOKS });
}

function blocks(lines, depth, cost) {
  const out = [];
  for (let i = 0; i < lines.length; ) {
    const line = lines[i];
    if (isBlank(line)) { i++; continue; }
    const fence = FENCE.exec(line);
    if (fence) {
      // It ends with as many marks as it began with, or more; without an end it goes on to the end of the text.
      const [mark, size] = [fence[1][0], fence[1].length];
      const closes = (other) => { const end = FENCE.exec(other); return Boolean(end) && end[1][0] === mark && end[1].length >= size && isBlank(end[2]); };
      let end = i + 1;
      while (end < lines.length && !closes(lines[end])) end++;
      out.push({ kind: "code", lang: fence[2].trim().split(/\s+/)[0], text: lines.slice(i + 1, end).join("\n") });
      i = end + 1;
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      let words = (heading[2] ?? "").trimEnd();
      // Marks at the end close it, if a space stands before them.
      let last = words.length;
      while (words[last - 1] === "#") last--;
      if (last < words.length && (last === 0 || words[last - 1] === " ")) words = words.slice(0, last).trimEnd();
      out.push({ kind: "heading", level: heading[1].length, spans: spans(words, cost) });
      i++;
      continue;
    }
    if (isRule(line)) { out.push({ kind: "rule" }); i++; continue; }
    if (startsTable(lines, i)) {
      const head = cells(line);
      const align = aligned(lines[i + 1]);
      const rows = [];
      for (i += 2; i < lines.length && !isBlank(lines[i]) && lines[i].includes("|"); i++) {
        // A row that is too short has empty cells, and what is too much in one is left out, as everywhere.
        const row = cells(lines[i]).slice(0, head.length);
        while (row.length < head.length) row.push("");
        rows.push(row.map((cell) => spans(cell, cost)));
      }
      out.push({ kind: "table", align, head: head.map((cell) => spans(cell, cost)), rows });
      continue;
    }
    if (depth < DEEPEST && QUOTE.test(line)) {
      const inside = [];
      for (; i < lines.length && QUOTE.test(lines[i]); i++) inside.push(lines[i].replace(QUOTE, ""));
      out.push({ kind: "quote", blocks: blocks(inside, depth + 1, cost) });
      continue;
    }
    if (depth < DEEPEST && ITEM.test(line)) {
      const [list, next] = listAt(lines, i, depth, cost);
      out.push(list);
      i = next;
      continue;
    }
    const start = i++;
    while (i < lines.length && !isBlank(lines[i]) && !startsBlock(lines, i, depth)) i++;
    out.push({ kind: "para", spans: spans(lines.slice(start, i).join("\n"), cost) });
  }
  return out;
}

/** A list from its first line on: the list, and the line after it. What stands further in than the mark of an item
 *  belongs to that item, and can be a list again. */
function listAt(lines, from, depth, cost) {
  const first = ITEM.exec(lines[from]);
  const [indent, ordered] = [first[1].length, /\d/.test(first[2])];
  const mine = (line) => { const item = ITEM.exec(line); return item && item[1].length - indent >= 0 && item[1].length - indent < 2 && /\d/.test(item[2]) === ordered ? item : null; };
  const inner = (line) => !isBlank(line) && line.length - line.trimStart().length >= indent + 2;
  const items = [];
  let i = from;
  while (i < lines.length) {
    const item = mine(lines[i]);
    if (!item) break;
    const column = indent + item[2].length + 1;
    const own = [item[3] ?? ""];
    for (i++; i < lines.length; i++) {
      if (isBlank(lines[i])) {
        // An empty line stays inside while something of this list follows it.
        let next = i + 1;
        while (next < lines.length && isBlank(lines[next])) next++;
        if (next < lines.length && inner(lines[next])) { own.push(""); continue; }
        if (next < lines.length && mine(lines[next])) i = next;
        break;
      }
      if (!inner(lines[i])) break;
      own.push(lines[i].slice(Math.min(column, lines[i].length - lines[i].trimStart().length)));
    }
    const task = TASK.exec(own[0]);
    if (task) own[0] = own[0].slice(task[0].length);
    items.push({ checked: task ? task[1] !== " " : null, blocks: blocks(own, depth + 1, cost) });
  }
  return [{ kind: "list", ordered, start: ordered ? Number.parseInt(first[2], 10) : 1, items }, i];
}

/** The marks inside a line: code, links, strong and stressed words, and what was struck out. Words are strings; the
 *  rest is `{ kind, children }`, code `{ kind, text }`, and a link has its address as `href`. */
function spans(text, cost, depth = 0) {
  const out = [];
  let plain = "";
  const add = (node) => { if (plain) out.push(plain); plain = ""; out.push(node); };
  for (let i = 0; i < text.length; ) {
    const c = text[i];
    if (c === "\\" && i + 1 < text.length && MARKS.includes(text[i + 1])) { plain += text[i + 1]; i += 2; continue; }
    if (c === "`") {
      let size = 1;
      while (text[i + size] === "`") size++;
      const end = ticksAt(text, i + size, size);
      if (end < 0) { plain += text.slice(i, i + size); i += size; continue; }
      let code = text.slice(i + size, end);
      if (code.startsWith(" ") && code.endsWith(" ") && code.trim()) code = code.slice(1, -1);
      add({ kind: "code", text: code });
      i = end + size;
      continue;
    }
    // A picture is shown as a link to it: this page loads nothing that a session names.
    const picture = c === "!" && text[i + 1] === "[" ? 1 : 0;
    if ((c === "[" || picture) && depth < 4) {
      const link = linkAt(text, i + picture, cost, depth);
      if (link) { add(link.node); i = link.end; continue; }
    }
    if (c === "<") {
      const address = /^<(https?:\/\/[^\s<>]{1,2000})>/.exec(text.slice(i, i + 2010));
      if (address) { add({ kind: "link", href: address[1], children: [address[1]] }); i += address[0].length; continue; }
    }
    if (c === "*" || c === "_" || c === "~") {
      let size = 1;
      while (text[i + size] === c) size++;
      const mark = depth < DEEPEST ? markAt(text, i, size, cost, depth) : null;
      if (mark) { add(mark.node); i = mark.end; continue; }
      plain += text.slice(i, i + size);
      i += size;
      continue;
    }
    plain += c;
    i++;
  }
  if (plain) out.push(plain);
  return out;
}

/** Where code that began with so many marks ends: at exactly as many, or nowhere. */
function ticksAt(text, from, size) {
  for (let at = text.indexOf("`", from); at >= 0; ) {
    let end = at;
    while (text[end] === "`") end++;
    if (end - at === size) return at;
    at = text.indexOf("`", end);
  }
  return -1;
}

/** Strong (`**`, `__`), stressed (`*`, `_`) or struck out (`~~`), from a run of `size` marks at `i`. The mark must
 *  touch the words that it holds, and a `_` inside a word is a letter of a name. */
function markAt(text, i, size, cost, depth) {
  const c = text[i];
  const width = size >= 2 ? 2 : 1;
  const [start, before] = [i + width, text[i - 1]];
  if ((c === "~" && width < 2) || text[start] === undefined || /\s/.test(text[start])) return null;
  if (c === "_" && before !== undefined && WORD.test(before)) return null;
  const half = c.repeat(width);
  for (let from = start; cost.left-- > 0; ) {
    const at = text.indexOf(half, from);
    if (at < 0) return null;
    let end = at + width;
    while (text[end] === c) end++;
    from = end;
    // Two marks inside a stressed part belong to strong words there.
    if (width === 1 && end - at === 2) continue;
    const close = end - width;
    if (close <= start || /\s/.test(text[close - 1])) continue;
    if (c === "_" && text[end] !== undefined && WORD.test(text[end])) continue;
    const kind = c === "~" ? "del" : width === 2 ? "strong" : "em";
    return { node: { kind, children: spans(text.slice(start, close), cost, depth + 1) }, end };
  }
  return null;
}

/** `[words](address)` from the `[` at `i`, with a title after the address if there is one. */
function linkAt(text, i, cost, depth) {
  const far = Math.min(text.length, i + 2000);
  let [close, open] = [i + 1, 1];
  for (; close < far; close++) {
    const c = text[close];
    if (c === "\\") close++;
    else if (c === "[") open++;
    else if (c === "]" && --open === 0) break;
    else if (c === "\n" && text[close + 1] === "\n") return null;
  }
  if (close >= far || text[close + 1] !== "(") return null;
  const from = close + 2;
  let [end, inside] = [from, 0];
  for (const last = Math.min(text.length, from + 2000); end < last; end++) {
    const c = text[end];
    if (c === "\\") end++;
    else if (c === "(") inside++;
    else if (c === ")" && inside-- === 0) break;
    else if (/\s/.test(c)) break;
  }
  const href = text.slice(from, end).replace(/^<|>$/g, "");
  if (text[end] !== ")") {
    const title = /^[ \t]+(?:"[^"\n]{0,500}"|'[^'\n]{0,500}')[ \t]*\)/.exec(text.slice(end, end + 520));
    if (!title) return null;
    end += title[0].length - 1;
  }
  if (!href) return null;
  return { node: { kind: "link", href, children: spans(text.slice(i + 1, close), cost, depth + 1) }, end: end + 1 };
}

const TAGS = { strong: "strong", em: "em", del: "del" };

function drawSpans(nodes) {
  return nodes.flatMap((node) => {
    if (typeof node === "string") return [node];
    if (node.kind === "code") return [el("code", "", node.text)];
    if (node.kind !== "link") return [el(TAGS[node.kind], "", ...drawSpans(node.children))];
    // Not a link to click: where it leads stands beside its words, for the user to read and to copy.
    const words = el("span", "link", ...drawSpans(node.children));
    return words.textContent === node.href ? [words] : [words, " ", el("span", "url", `(${node.href})`)];
  });
}

function drawItem({ checked, blocks: [first, ...rest] }) {
  const lead = first?.kind === "para" ? drawSpans(first.spans) : draw(first ? [first] : []);
  const item = el("li", checked === null ? "" : "task", ...lead, ...draw(rest));
  if (checked !== null) {
    const box = el("input");
    Object.assign(box, { type: "checkbox", checked, disabled: true });
    item.prepend(box);
  }
  return item;
}

function drawCell(tag, cell, align) {
  const node = el(tag, "", ...drawSpans(cell));
  if (align) node.style.textAlign = align;
  return node;
}

/** The elements for what `parse` has read. */
export function draw(blocks) {
  return blocks.map((block) => {
    switch (block.kind) {
      case "heading": return el(`h${Math.min(6, block.level + 2)}`, "", ...drawSpans(block.spans));
      case "code": {
        const box = el("div", "code", el("pre", "", block.text));
        if (block.lang) box.dataset.lang = block.lang;
        return box;
      }
      case "rule": return el("hr");
      case "quote": return el("blockquote", "", ...draw(block.blocks));
      case "list": {
        const list = el(block.ordered ? "ol" : "ul", "", ...block.items.map(drawItem));
        if (block.ordered && block.start !== 1) list.start = block.start;
        return list;
      }
      case "table": {
        const head = el("tr", "", ...block.head.map((cell, i) => drawCell("th", cell, block.align[i])));
        const rows = block.rows.map((row) => el("tr", "", ...row.map((cell, i) => drawCell("td", cell, block.align[i]))));
        return el("div", "table", el("table", "", el("thead", "", head), el("tbody", "", ...rows)));
      }
      default: return el("p", "", ...drawSpans(block.spans));
    }
  });
}
