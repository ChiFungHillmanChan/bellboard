/** One element per item, matched by key and updated in place, so scrolling, focus, text
 *  selection and open lists survive a refresh every second. */
export function sync(box, items, key, create, update) {
  const has = box.ownerDocument?.activeElement;
  const wanted = new Set(items.map(key));
  const old = new Map();
  // Remove first: otherwise every row below a removed one would be moved, and lose focus.
  for (const node of [...box.children]) {
    const k = node.dataset.key;
    if (wanted.has(k) && !old.has(k)) old.set(k, node);
    else node.remove();
  }
  let previous = null;
  for (const item of items) {
    const k = key(item);
    let node = old.get(k);
    if (node) old.delete(k);
    else {
      node = create(item);
      node.dataset.key = k;
    }
    update(node, item);
    const place = previous ? previous.nextElementSibling : box.firstElementChild;
    if (node !== place) box.insertBefore(node, place);
    previous = node;
  }
  // A browser takes the focus from what is moved.
  if (has && has !== box.ownerDocument.activeElement && box.contains(has)) has.focus({ preventScroll: true });
}
