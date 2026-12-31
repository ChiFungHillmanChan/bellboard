import assert from "node:assert/strict";
import { test } from "node:test";
import { parse } from "../../web/markdown.js";

/** What was read, in short: S strong, E stressed, D struck out, C code, L a link with where it leads. */
const words = (nodes) => nodes.map((node) => {
  if (typeof node === "string") return node;
  if (node.kind === "code") return `C(${node.text})`;
  if (node.kind === "link") return `L(${words(node.children)} -> ${node.href})`;
  return `${{ strong: "S", em: "E", del: "D" }[node.kind]}(${words(node.children)})`;
}).join("");
const short = (blocks) => blocks.map((block) => {
  switch (block.kind) {
    case "heading": return `h${block.level} ${words(block.spans)}`;
    case "code": return `code:${block.lang} ${block.text}`;
    case "rule": return "rule";
    case "quote": return `quote[${short(block.blocks).join(" / ")}]`;
    case "list": return `${block.ordered ? `ol${block.start}` : "ul"}[${block.items.map((item) => `${{ null: "", true: "x ", false: "o " }[item.checked]}${short(item.blocks).join(" / ")}`).join(" | ")}]`;
    case "table": return `table(${block.align.join(",")})[${[block.head, ...block.rows].map((row) => row.map(words).join(" ; ")).join(" | ")}]`;
    default: return words(block.spans);
  }
});
const read = (text) => short(parse(text));

test("a paragraph keeps its lines, and an empty line begins the next one", () => {
  assert.deepEqual(read("one\ntwo\n\n\nthree"), ["one\ntwo", "three"]);
  assert.deepEqual(read(""), []);
  assert.deepEqual(read("  \n\t\n"), []);
  assert.deepEqual(read("a\r\nb\rc"), ["a\nb\nc"], "the line ends of Windows and of an old Mac");
});

test("headings have a level, and a mark without a space after it is a word", () => {
  assert.deepEqual(read("# One\n## Two ##\n###### Six\n####### seven\n#tag\n#"), ["h1 One", "h2 Two", "h6 Six", "####### seven\n#tag", "h1 "]);
  assert.deepEqual(read("## 四、收錢之前要搞掂\n去 HackerOne"), ["h2 四、收錢之前要搞掂", "去 HackerOne"]);
  assert.deepEqual(read("# C# and F#"), ["h1 C# and F#"], "marks that belong to the last word stay");
});

test("strong, stressed and struck out words, also inside each other", () => {
  assert.deepEqual(read("**方法 C：Keep scanning 長開**，當額外機會"), ["S(方法 C：Keep scanning 長開)，當額外機會"]);
  assert.deepEqual(read("*a* _b_ __c__ ~~d~~ ***e***"), ["E(a) E(b) S(c) D(d) S(E(e))"]);
  assert.deepEqual(read("*one **two** three*"), ["E(one S(two) three)"]);
  assert.deepEqual(read("**a `b*` c**"), ["S(a C(b*) c)"]);
});

test("a mark that holds nothing, or that is part of a name, stays as it was written", () => {
  assert.deepEqual(read("2 * 3 * 4, a ** b, ~one~, ****"), ["2 * 3 * 4, a ** b, ~one~, ****"]);
  assert.deepEqual(read("snake_case_name and __init__.py and a_b_"), ["snake_case_name and S(init).py and a_b_"]);
  assert.deepEqual(read("*.md and *.txt\n\n**/*.js"), ["*.md and *.txt", "**/*.js"]);
  assert.deepEqual(read("\\*not\\* \\# \\[x\\](y) a\\b"), ["*not* # [x](y) a\\b"], "a backslash takes the meaning from a mark only");
});

test("code in a line is not read any further", () => {
  assert.deepEqual(read("run `npm test` and ``a ` b`` and ` x `"), ["run C(npm test) and C(a ` b) and C(x)"]);
  assert.deepEqual(read("`**a**` and `one"), ["C(**a**) and `one"]);
});

test("a link keeps its words and where it leads, and a picture is a link", () => {
  assert.deepEqual(read("[Help Net Security：訪問](https://www.example.com/a_(b)/) and <https://example.com/x>"), ["L(Help Net Security：訪問 -> https://www.example.com/a_(b)/) and L(https://example.com/x -> https://example.com/x)"]);
  assert.deepEqual(read('[**bold** words](http://a.example "a title") ![a cat](cat.png)'), ["L(S(bold) words -> http://a.example) L(a cat -> cat.png)"]);
  assert.deepEqual(read("[x]() [y] (z) [a](b c) list[0](1)"), ["[x]() [y] (z) [a](b c) listL(0 -> 1)"]);
  assert.deepEqual(read("<b>hi</b> <script>"), ["<b>hi</b> <script>"], "what looks like HTML is words");
});

test("lists: bullets, numbers from where they begin, boxes, and lists inside lists", () => {
  assert.deepEqual(read("- A 可唔可以睇到\n- 可唔可以跳過付款？\n\n呢類 bug"), ["ul[A 可唔可以睇到 | 可唔可以跳過付款？]", "呢類 bug"]);
  assert.deepEqual(read("Sources:\n- [a](b)\n* c\n+ d"), ["Sources:", "ul[L(a -> b) | c | d]"]);
  assert.deepEqual(read("3. three\n4) four\n- other"), ["ol3[three | four]", "ul[other]"]);
  assert.deepEqual(read("- [ ] open\n- [x] done\n- [X] too\n- [y] not one"), ["ul[o open | x done | x too | [y] not one]"]);
  assert.deepEqual(read("1. one\n   - inside\n     more of it\n   - again\n2. two\n  - under two"), ["ol1[one / ul[inside\nmore of it | again] | two / ul[under two]]"]);
  assert.deepEqual(read("- one\n\n  still one\n\n- two\n\nafter"), ["ul[one / still one | two]", "after"]);
  assert.deepEqual(read("-5 and -x\n1.5 times"), ["-5 and -x\n1.5 times"], "a number is not a list");
});

test("a table has a head, rows as wide as the head, and the sides that its second row names", () => {
  const table = "| 結果 | 聲譽分 |\n|---|---|\n| 有效 | +7 |\n| Not Applicable | −5 |\n| Spam | −10 |";
  assert.deepEqual(read(table), ["table(,)[結果 ; 聲譽分 | 有效 ; +7 | Not Applicable ; −5 | Spam ; −10]"]);
  assert.deepEqual(read("a | b | c\n:-- | :-: | --:\n1 | 2\n1 | 2 | 3 | 4\n\nend"), ["table(,center,right)[a ; b ; c | 1 ; 2 ;  | 1 ; 2 ; 3]", "end"]);
  assert.deepEqual(read("| a | b |\n|---|---|\n| `x | y` | 1 \\| 2 |\n| **s** | [l](u) |"), ["table(,)[a ; b | C(x | y) ; 1 | 2 | S(s) ; L(l -> u)]"]);
  assert.deepEqual(read("before\n| a |\n|---|\n| 1 |"), ["before", "table()[a | 1]"], "it needs no empty line before it");
});

test("what only looks like a table is a paragraph", () => {
  assert.deepEqual(read("a | b\nc | d"), ["a | b\nc | d"]);
  assert.deepEqual(read("a | b\n---"), ["a | b", "rule"], "one column under two is a line");
  assert.deepEqual(read("| a | b |\n| - | x |"), ["| a | b |\n| - | x |"]);
});

test("a block of code is kept as it was written, to its end or to the end of the text", () => {
  assert.deepEqual(read("```js\nconst a = **1**;\n\n  # not a heading\n```\nafter"), ["code:js const a = **1**;\n\n  # not a heading", "after"]);
  assert.deepEqual(read("~~~\n```\n~~~\n````md\n```\nstill code\n````"), ["code: ```", "code:md ```\nstill code"]);
  assert.deepEqual(read("```sh title\nls\n"), ["code:sh ls\n"], "one that nobody closed");
});

test("quotes and lines", () => {
  assert.deepEqual(read("> one\n> - two\n>\n> three\nfour"), ["quote[one / ul[two] / three]", "four"]);
  assert.deepEqual(read("a\n---\n***\n_ _ _\n--"), ["a", "rule", "rule", "rule", "--"]);
});

test("a text that was written to cost much is read in time, and shown as it was written", () => {
  const started = Date.now();
  const many = "*a ".repeat(7000);
  assert.deepEqual(read(many), [many]);
  const deep = ">".repeat(5000) + " x";
  assert.equal(JSON.stringify(parse(deep)).includes(">".repeat(100)), true, "what stands too deep is words");
  assert.equal(parse("- ".repeat(5000) + "x").length, 1);
  assert.equal(parse("[".repeat(10000) + "](x)").length, 1);
  assert.equal(parse("`".repeat(9999) + " " + "``` `` ` ".repeat(1500)).length, 1);
  assert.equal(parse(`# ${" ".repeat(20000)}x\n|${" |".repeat(5000)}\n|${"-|".repeat(5000)}`).length, 2);
  assert.ok(Date.now() - started < 3000, `it took ${Date.now() - started} ms`);
});
