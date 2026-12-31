import assert from "node:assert/strict";
import { test } from "node:test";
import { attachMore, endOf, middleCut, pastedName, pictureKind, sizeOf, typedPaths, withAttached, written } from "../../web/attach.js";

const file = (path, kind = "file") => ({ path, kind });

test("a message without anything attached is the user's own words, to the last space", () => {
  assert.equal(withAttached("fix it \n", []), "fix it \n");
  assert.equal(withAttached("", []), "");
});

test("what is attached stands after the words, each by its whole path, and a folder ends as one", () => {
  assert.equal(withAttached("Why does it fail?\n", [file("/w/shop/shot.png", "picture"), file("/w/shop/src", "folder"), file("/w/shop/notes.txt")]), "Why does it fail? [attached: /w/shop/shot.png, /w/shop/src/, /w/shop/notes.txt]");
  assert.equal(withAttached("", [file("/w/shop/src/", "folder")]), "[attached: /w/shop/src/]", "also without a word");
  assert.equal(withAttached("one\ntwo", [file("C:\\work\\shop", "folder"), file("C:\\work\\a.png", "picture")]), "one\ntwo [attached: C:\\work\\shop\\, C:\\work\\a.png]");
});

test("no path is the last word of a message, whatever kind of file it is", () => {
  // A tool makes a picture of its own from a pasted text that ends with the path of one, and shows other words then.
  for (const path of ["/w/a.png", "/w/my shot.jpeg", "C:\\w\\a.gif", "/w/a.webp"]) {
    const text = withAttached("look", [file(path, "picture")]);
    assert.match(text, /\]$/);
    assert.doesNotMatch(text, /\.(png|jpe?g|gif|webp)$/i);
  }
});

test("a path with a space or a mark that could end it stands in quotes", () => {
  assert.equal(written("/w/shop/src/cart.ts"), "/w/shop/src/cart.ts");
  assert.equal(written("/Users/me/Library/Application Support/Bellboard/pasted/1-shot.png"), '"/Users/me/Library/Application Support/Bellboard/pasted/1-shot.png"');
  assert.equal(written("/w/a,b.txt"), '"/w/a,b.txt"');
  assert.equal(written("/w/a[1].txt"), '"/w/a[1].txt"');
  assert.equal(written("/w/(old)/a.txt"), '"/w/(old)/a.txt"');
  assert.equal(written('/w/say "hi".txt'), '"/w/say \\"hi\\".txt"');
  assert.equal(written("/w/圖片/速度.png"), "/w/圖片/速度.png", "letters of any language need none");
  assert.equal(written("C:\\Program Files\\a.txt"), '"C:\\Program Files\\a.txt"', "a backslash stays as it is");
});

test("the same file is attached only once, and the order stays", () => {
  const [a, b, c] = [file("/w/a"), file("/w/b"), file("/w/c")];
  assert.deepEqual(attachMore([a, b], [b, c, { ...c }, a]), [a, b, c]);
  assert.deepEqual(attachMore([], []), []);
});

test("a size has the unit that fits", () => {
  assert.deepEqual([0, 812, 999, 1000, 1234, 9949, 9950, 34_000, 999_499, 999_500, 1_240_000, 24_000_000, 5_300_000_000].map(sizeOf), ["0 B", "812 B", "999 B", "1.0 KB", "1.2 KB", "9.9 KB", "10 KB", "34 KB", "999 KB", "1.0 MB", "1.2 MB", "24 MB", "5.3 GB"]);
});

test("a long name loses its middle, never its end", () => {
  assert.equal(middleCut("notes.txt"), "notes.txt");
  assert.equal(middleCut("Screenshot 2026-12-31 at 20.52.59.png"), "Screenshot 20….52.59.png");
  assert.equal([...middleCut("圖".repeat(40) + ".png")].length, 24);
  assert.equal(middleCut("abcdefghij", 6), "abc…ij");
});

test("the end of a name says what kind of picture it is", () => {
  assert.deepEqual(["Shot.PNG", "a.b.jpeg", "photo.heic", "notes.txt", "Makefile", ".png", "a.png.exe"].map(endOf), ["png", "jpeg", "heic", "txt", "", "png", "exe"]);
  assert.deepEqual(["Shot.PNG", "a.jpg", "a.tif", "notes.txt", "a.svg", ""].map(pictureKind), ["image/png", "image/jpeg", "image/tiff", "", "", ""]);
});

test("what was pasted gets a name of plain letters, also when it had none", () => {
  assert.equal(pastedName("image.png", "image/png"), "image.png");
  assert.equal(pastedName("", "image/png"), "pasted.png");
  assert.equal(pastedName("", "image/jpeg"), "pasted.jpg");
  assert.equal(pastedName("", "application/pdf"), "pasted");
  assert.equal(pastedName("Screen Shot 圖 1.png", "image/png"), "Screen-Shot-1.png");
  assert.equal(pastedName("a\r\nb: c.txt", ""), "a-b-c.txt", "nothing that could end the line of a request");
  assert.equal(pastedName("x".repeat(200) + ".png", "image/png").length, 80);
  assert.equal(pastedName("圖片", ""), "-");
});

test("a path is typed into a shell as it is where no letter of it means something there, and in quotes otherwise", () => {
  assert.equal(typedPaths(["/w/shop/a.png"], false), "/w/shop/a.png ");
  assert.equal(typedPaths(["/w/my shop/a b.png", "/w/it's.txt"], false), "'/w/my shop/a b.png' '/w/it'\\''s.txt' ");
  assert.equal(typedPaths(["/w/$HOME/`x`.txt", "/w/a\\b", "/w/文件.txt"], false), "'/w/$HOME/`x`.txt' '/w/a\\b' '/w/文件.txt' ");
  // PowerShell, which a plain terminal runs on Windows: a comma makes a list there, and a quote is doubled.
  assert.equal(typedPaths(["C:\\Users\\me\\a.png", "C:\\my files\\it's $x.txt", "C:\\a,b.txt"], true), "C:\\Users\\me\\a.png 'C:\\my files\\it''s $x.txt' 'C:\\a,b.txt' ");
  assert.equal(typedPaths(["/w/a,b.txt"], false), "/w/a,b.txt ");
});

test("a path with a key in it, such as Enter or Escape, is not typed at all", () => {
  assert.equal(typedPaths(["/w/a\nrm -rf x", "/w/b.txt", "/w/\x1b[2J", "/w/c\x9bd"], false), "/w/b.txt ");
  assert.equal(typedPaths(["/w/a\rb"], false), "");
  assert.equal(typedPaths([], true), "");
});
