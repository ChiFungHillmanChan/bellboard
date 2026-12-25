import assert from "node:assert/strict";
import { test } from "node:test";
import { sync } from "../../web/sync.js";

/** Just enough of a DOM element for sync(), counting moves. */
class Box {
  children = [];
  moves = 0;
  get firstElementChild() { return this.children[0] ?? null; }
  insertBefore(node, place) {
    this.moves++;
    const old = this.children.indexOf(node);
    if (old >= 0) this.children.splice(old, 1);
    this.children.splice(place ? this.children.indexOf(place) : this.children.length, 0, node);
    node.box = this;
  }
}
class Node {
  dataset = {};
  get nextElementSibling() { return this.box.children[this.box.children.indexOf(this) + 1] ?? null; }
  remove() { this.box.children.splice(this.box.children.indexOf(this), 1); }
}
const show = (box, ids) => {
  box.moves = 0;
  sync(box, ids, (id) => id, () => new Node(), () => {});
  return box.children.map((n) => n.dataset.key).join("");
};

test("adds, removes and reorders, keeping the same elements", () => {
  const box = new Box();
  assert.equal(show(box, [..."abc"]), "abc");
  const b = box.children[1];
  assert.equal(show(box, [..."cbd"]), "cbd");
  assert.equal(box.children[1], b);
  assert.equal(show(box, []), "");
});
test("when a row goes away the others are not touched", () => {
  const box = new Box();
  show(box, [..."abcde"]);
  assert.equal(show(box, [..."bcde"]), "bcde");
  assert.equal(box.moves, 0);
});
test("a repeated key never leaves rows behind", () => {
  const box = new Box();
  for (let i = 0; i < 10; i++) show(box, [..."aab"]);
  assert.equal(box.children.length, 3);
  assert.equal(show(box, [..."ab"]), "ab");
});
