import test from "node:test";
import assert from "node:assert/strict";
import type { Editor as EditorClass } from "./editor";
import type { ArrowObject, BoardObject, BoardState, InkObject, NoteObject, Point2, ShapeObject, TextObject } from "./types";

// The engine draws into an SVG tree. This is the smallest document that can hold one.
class FakeNode {
  parent: FakeElement | null = null;
  textContent = "";
  get nextSibling(): FakeNode | null {
    const siblings = this.parent?.childNodes ?? [];
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  get isConnected(): boolean {
    return this.parent !== null;
  }
  remove(): void {
    if (this.parent) this.parent.childNodes = this.parent.childNodes.filter(n => n !== this);
    this.parent = null;
  }
}

class FakeElement extends FakeNode {
  childNodes: FakeNode[] = [];
  attributes = new Map<string, string>();
  dataset: Record<string, string> = {};
  style: Record<string, string> = {};
  clientWidth = 1200;
  clientHeight = 800;
  localName: string;
  namespaceURI: string;
  private readonly classes = new Set<string>();
  classList = {
    add: (name: string) => this.classes.add(name),
    remove: (name: string) => this.classes.delete(name),
    toggle: (name: string, on: boolean) => (on ? this.classes.add(name) : this.classes.delete(name)),
  };
  constructor(localName: string, namespaceURI = "") {
    super();
    this.localName = localName;
    this.namespaceURI = namespaceURI;
  }
  get children(): FakeElement[] {
    return this.childNodes.filter((n): n is FakeElement => n instanceof FakeElement);
  }
  get childElementCount(): number {
    return this.children.length;
  }
  get firstChild(): FakeNode | null {
    return this.childNodes[0] ?? null;
  }
  get firstElementChild(): FakeElement | null {
    return this.children[0] ?? null;
  }
  get lastElementChild(): FakeElement | null {
    return this.children[this.children.length - 1] ?? null;
  }
  get nextElementSibling(): FakeElement | null {
    const siblings = this.parent?.children ?? [];
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value);
    if (name === "data-object") this.dataset.object = value;
  }
  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null;
  }
  hasAttribute(name: string): boolean {
    return this.attributes.has(name);
  }
  removeAttribute(name: string): void {
    this.attributes.delete(name);
  }
  insertBefore(node: FakeNode, before: FakeNode | null): void {
    node.remove();
    this.childNodes.splice(before ? this.childNodes.indexOf(before) : this.childNodes.length, 0, node);
    node.parent = this;
  }
  append(...nodes: (FakeNode | string)[]): void {
    for (const node of nodes) {
      const child = typeof node === "string" ? Object.assign(new FakeNode(), { textContent: node }) : node;
      this.insertBefore(child, null);
    }
  }
  replaceChildren(...nodes: FakeNode[]): void {
    for (const node of [...this.childNodes]) node.remove();
    this.append(...nodes);
  }
  cloneNode(): FakeElement {
    const copy = new FakeElement(this.localName, this.namespaceURI);
    for (const [name, value] of this.attributes) copy.setAttribute(name, value);
    return copy;
  }
  /** Tag names and the tip selector are all the engine asks for here. */
  querySelectorAll(selector: string): FakeElement[] {
    const all = this.children.flatMap(child => [child, ...child.querySelectorAll(selector)]);
    return all.filter(n => (selector === "[data-tip]" ? n.hasAttribute("data-tip") : n.localName === selector));
  }
  querySelector(selector: string): FakeElement | null {
    return this.querySelectorAll(selector)[0] ?? null;
  }
  getContext(): unknown {
    return canvasContext(this);
  }
  get markup(): string {
    const attributes = [...this.attributes].filter(([name]) => name !== "transform" || this.localName !== "root");
    const inner = this.childNodes.map(n => (n instanceof FakeElement ? n.markup : n.textContent)).join("");
    return `<${this.localName} ${[...this.classes].sort()} ${attributes.map(a => a.join("=")).join(" ")}>${this.textContent}${inner}</>`;
  }
}

type Call = { name: string; args: unknown[]; fillStyle: unknown; strokeStyle: unknown; alpha: number; dash: unknown };
let calls: Call[] = [];

/** Records drawing calls, and measures every character as half its font size. */
function canvasContext(canvas: FakeElement): unknown {
  let dash: unknown = [];
  const state: Record<string, unknown> = { font: "10px x", globalAlpha: 1, canvas };
  return new Proxy(state, {
    get(target, name: string) {
      if (name in target) return target[name];
      if (name === "measureText") {
        const size = Number(/([\d.]+)px/.exec(String(target.font))?.[1]);
        return (text: string) => ({ width: text.length * size * 0.5, fontBoundingBoxAscent: size * 0.9 });
      }
      if (name === "getTransform") return () => ({ a: 1, b: 0 });
      if (name === "createPattern") return () => ({ pattern: true, setTransform() {} });
      return (...args: unknown[]) => {
        if (name === "setLineDash") dash = args[0];
        calls.push({
          name,
          args,
          fillStyle: target.fillStyle,
          strokeStyle: target.strokeStyle,
          alpha: Number(target.globalAlpha),
          dash,
        });
      };
    },
  });
}

let frames: (() => void)[] = [];
Object.assign(globalThis, {
  window: globalThis,
  document: {
    documentElement: { lang: "en" },
    body: new FakeElement("body"),
    createElementNS: (ns: string, name: string) => new FakeElement(name, ns),
    createElement: (name: string) => new FakeElement(name),
  },
  requestAnimationFrame: (run: () => void) => frames.push(run),
  cancelAnimationFrame: (id: number) => void (frames[id - 1] = () => {}),
  matchMedia: () => ({ matches: true, addEventListener() {} }),
  Path2D: class {},
  DOMMatrix: class {},
});

const { Editor } = await import("./editor");
const { fitScale, renderToCanvas } = await import("./drawing");
const { route } = await import("./geometry");
const { NarrationSession } = await import("./narration");
const { colorName } = await import("./contrast");
const { messages } = await import("../../i18n/messages");
const { transform } = await import("./selection");

const paper = { color: "#ffffff", pattern: "plain" as const };
const shape = (id: string, x: number, y: number, more: Partial<ShapeObject> = {}): ShapeObject => ({
  id, createdSeq: 1, type: "shape", shape: "rect", x, y, w: 120, h: 80, angle: 0,
  color: "#222523", fill: "#222523", width: 2, filled: true, fillOpacity: 0.1, radius: 9, dash: "solid", ...more,
});
const words = (id: string, x: number, y: number, text: string, more: Partial<TextObject> = {}): TextObject => ({
  id, createdSeq: 1, type: "text", x, y, w: 200, h: 36, angle: 0, text, size: 20, textColor: "#272923", fill: "none", ...more,
});
const connector = (id: string, from: string, to: string, more: Partial<ArrowObject> = {}): ArrowObject => ({
  id, createdSeq: 1, type: "arrow", path: "straight", points: [[220, 140], [500, 140]], color: "#222523", width: 2,
  headStart: "none", headEnd: "open", radius: 9, dash: "solid",
  start: { id: from, edge: 1, t: 0.5 }, end: { id: to, edge: 3, t: 0.5 }, ...more,
});
const tape = (id: string): InkObject => ({
  id, createdSeq: 1, type: "tape", points: [[300, 300], [500, 300]], color: "#fa5967", width: 26, straight: true,
});

function board(objects: BoardObject[] = [], hooks: Partial<ConstructorParameters<typeof EditorClass>[1]> = {}) {
  const saved = { mutations: 0, viewports: 0 };
  const editor = new Editor(new FakeElement("root") as unknown as SVGSVGElement, {
    changed() {},
    write() {},
    onMutated: () => saved.mutations++,
    onViewportChanged: () => saved.viewports++,
    ...hooks,
  });
  editor.reset({ objects, paper });
  editor.paint();
  return { editor, saved };
}
const draw = (e: EditorClass, points: Point2[]) => {
  e.down(points[0]);
  for (const p of points.slice(1)) e.move(p);
  e.up();
};
const steps = (e: EditorClass) => {
  let count = 0;
  for (; e.log.undoable; count++) e.undo();
  return count;
};
const near = (a: readonly number[], b: readonly number[]) =>
  assert.ok(Math.hypot(a[0] - b[0], a[1] - b[1]) < 0.01, `${a} is not ${b}`);

test("text grows with its letters and never shrinks below its lines", () => {
  const { editor: e } = board([words("t", 300, 300, "Hello world")]);
  e.select([e.objects[0]]);
  e.patch({ size: 64 });
  const big = e.objects[0] as TextObject;
  assert.equal(big.h, 2 * 64 * 1.25 + 10);
  assert.equal(big.y, 300);

  // The right handle narrows the box until the words need more lines.
  const { editor: narrow } = board([words("t", 300, 300, "one two three four five six", { w: 400 })]);
  narrow.tool = "select";
  narrow.select([narrow.objects[0]]);
  narrow.down([700, 318], "right");
  narrow.move([420, 318]);
  narrow.up();
  const box = narrow.objects[0] as TextObject;
  assert.equal(box.w, 120);
  assert.equal(box.h, 3 * 25 + 10);

  // Dragging a top corner down keeps the bottom edge, as with any other object.
  const { editor: corner } = board([words("t", 300, 300, "Hello", { h: 100 })]);
  corner.tool = "select";
  corner.select([corner.objects[0]]);
  corner.down([300, 300], "corner0");
  corner.move([300, 395]);
  corner.up();
  const small = corner.objects[0] as TextObject;
  assert.equal(small.h, 35);
  assert.equal(small.y + small.h, 400);
});

test("a copied connector keeps its course when its shapes moved and stay behind", () => {
  const { editor: e } = board([shape("a", 100, 100), shape("b", 500, 100), connector("r", "a", "b")]);
  e.commit(e.objects.map(o => (o.id === "a" ? { ...o, y: 500 } as BoardObject : o)));
  const shown = route(e.objects[2] as ArrowObject, e.objects);
  e.select([e.objects[2]]);
  e.paste(e.copied(), 22);
  const copy = e.objects[3] as ArrowObject;
  assert.equal(copy.start, null);
  route(copy, e.objects).forEach((p, i) => near(p, [shown[i][0] + 22, shown[i][1] + 22]));
});

test("connectors hold their place when their shape changes kind and when it is deleted", () => {
  const { editor: e } = board([shape("a", 100, 100), shape("b", 500, 100), connector("r", "a", "b")]);
  e.commit(e.objects.map(o => (o.id === "a" ? { ...o, x: 300 } as BoardObject : o)));
  e.select([e.objects[0]]);
  e.patch({ shape: "ellipse" });
  near(route(e.objects[2] as ArrowObject, e.objects)[0], [420, 140]);
  assert.equal((e.objects[2] as ArrowObject).start?.id, "a");

  const note: NoteObject = { ...words("n", 100, 100, "hi", { w: 196, h: 196 }), type: "note", fill: "#ffea83" };
  const { editor: f } = board([note, connector("r", "n", "n", { start: { id: "n", edge: 4, t: 0.5 }, end: null })]);
  const before = route(f.objects[1] as ArrowObject, f.objects)[0];
  f.commit(f.objects.map(o => (o.id === "n" ? { ...o, type: "text", fill: "none" } as TextObject : o)));
  near(route(f.objects[1] as ArrowObject, f.objects)[0], before);

  const shown = route(e.objects[2] as ArrowObject, e.objects);
  e.remove(["a", "b"]);
  assert.deepEqual((e.objects[0] as ArrowObject).start, null);
  route(e.objects[0] as ArrowObject, e.objects).forEach((p, i) => near(p, shown[i]));
});

test("holding an arrow key is one undo step and cannot push older work out of the history", () => {
  const { editor: e } = board([shape("a", 300, 300)]);
  e.insert([shape("important", 600, 300)]);
  e.select([e.objects[0]]);
  const nudge = (key?: string) =>
    e.commit(e.objects.map(o => (o.id === "a" ? { ...o, x: (o as ShapeObject).x + 1 } as BoardObject : o)), undefined, key);
  for (let i = 0; i < 200; i++) nudge("nudge a");
  assert.equal((e.objects[0] as ShapeObject).x, 500);
  e.undo();
  assert.equal((e.objects[0] as ShapeObject).x, 300);
  e.undo(true);
  nudge("nudge a");
  assert.equal(steps(e), 3, "a press after undo and redo starts its own step");
  assert.equal(e.objects.length, 1);
});

test("a stroke that returns to its start on a tape is drawn, and a tap still reveals", () => {
  const loop = Array.from({ length: 41 }, (_, i): Point2 => {
    const a = (i / 40) * Math.PI * 2;
    return [400 + 80 * Math.sin(a), 300 + 80 * (1 - Math.cos(a))];
  });
  const { editor: e } = board([tape("t")]);
  draw(e, loop);
  assert.deepEqual(e.objects.map(o => o.type), ["tape", "pen"]);
  assert.ok(!(e.objects[0] as InkObject).revealed);
  draw(e, [[340, 300], [341, 300]]);
  assert.equal((e.objects[0] as InkObject).revealed, true);
  assert.equal(e.objects.length, 2);
});

test("commands that change nothing leave undo and redo alone", () => {
  const { editor: e, saved } = board([shape("a", 100, 100, { locked: true })]);
  e.insert([shape("b", 400, 100)]);
  e.undo();
  const { mutations } = saved;
  e.select([e.objects[0]]);
  e.remove();
  e.patch({ color: "#ffffff" });
  e.patch({ locked: true }, true);
  e.commit([...e.objects], { ...paper });
  assert.equal(e.log.undoable, false);
  assert.equal(e.log.redoable, true);
  assert.equal(saved.mutations, mutations);
});

test("moving the view never counts as a document change", () => {
  const { editor: e, saved } = board([shape("a", 100, 100)]);
  const node = e.layer.firstChild;
  const { state } = e.log;
  e.panBy(40, 20);
  e.zoom(1.2);
  e.flushViewport();
  e.flushPaint();
  assert.equal(e.layer.firstChild, node, "an unchanged object keeps its node");
  assert.equal(e.log.state, state);
  assert.equal(saved.mutations, 0);
  assert.equal(saved.viewports, 1);
});

test("a drag paints once per frame and keeps every sample of the stroke", () => {
  const { editor: e } = board();
  let painted = 0;
  const render = e.render.bind(e);
  e.render = (...args) => (painted++, render(...args));
  e.down([100, 100]);
  for (let i = 1; i <= 50; i++) e.move([100 + i * 2, 100 + i], false, 0, performance.now() + i);
  assert.equal(painted, 0);
  e.flushPaint();
  assert.equal(painted, 1);
  e.up();
  assert.equal((e.objects[0] as InkObject).points.length, 51);
});

test("stroke samples are stored compactly and older absolute samples still draw the same", () => {
  const { editor: e } = board([], {});
  e.down([100.123456, 100]);
  e.move([140.98765, 120.555555], false, 0.654321, performance.now() + 16.0001);
  e.up();
  const { points } = e.objects[0] as InkObject;
  assert.equal(points[0][3], 0);
  assert.deepEqual(points[1].slice(0, 3), [140.99, 120.56, 0.65]);
  assert.ok(points[1][3]! < 100);

  const [relative, absolute] = [0, 9_000_000].map(start => ({
    ...tape("p"), type: "pen" as const, points: points.map(([x, y, p, t]) => [x, y, p, t! + start]) as InkObject["points"],
  }));
  const markup = (o: InkObject) => (e.render(o) as unknown as FakeElement).markup;
  assert.equal(markup(relative), markup(absolute));
  const [moved] = transform([relative], { x: 0, y: 0, w: 3, h: 3 }, { x: 1 / 3, y: 0, w: 3, h: 3 });
  assert.ok(JSON.stringify(moved).length < JSON.stringify(relative).length + 12);
});

test("exported text carries underline, strikethrough and border, and pencil keeps its grain", async () => {
  const pencil: InkObject = { ...tape("p"), type: "pencil", color: "#41413e", points: [[0, 0], [50, 0], [90, 10]], width: 4 };
  const run = async (o: BoardObject) => {
    calls = [];
    await renderToCanvas({ objects: [o], paper }, { x: 0, y: 0, w: 400, h: 200 }, 1, { includePaper: false });
    return calls;
  };
  const style = { textColor: "#112233" };
  const bars = (list: Call[]) => list.filter(c => c.name === "fillRect" && c.fillStyle === "#112233").map(c => c.args as number[]);
  assert.equal(bars(await run(words("t", 10, 10, "Hi", style))).length, 0);
  const [under] = bars(await run(words("t", 10, 10, "Hi", { ...style, underline: true })));
  const [strike] = bars(await run(words("t", 10, 10, "Hi", { ...style, strike: true, align: "right" })));
  const baseline = 10 + 5 + 12.5 + 20 * 0.33;
  assert.deepEqual(under.slice(0, 1).concat(under[2]), [15, 20]);
  assert.ok(under[1] > baseline && under[1] < baseline + 5);
  assert.deepEqual(strike.slice(0, 1).concat(strike[2]), [185, 20]);
  assert.ok(strike[1] < baseline && strike[1] > baseline - 12);

  const framed = await run(words("t", 10, 10, "Hi", { borderWidth: 4, borderColor: "#d52e36", borderDash: "dash" }));
  const border = framed.find(c => c.name === "stroke" && c.strokeStyle === "#d52e36");
  assert.ok((border?.dash as number[]).length);
  assert.deepEqual(framed.find(c => c.name === "roundRect")?.args, [12, 12, 196, 32, 0]);

  const ink = (await run(pencil)).filter(c => c.name === "fill").pop();
  assert.equal(typeof ink?.fillStyle, "object", "pencil is filled with a pattern");
  assert.equal(ink?.alpha, 0.9);
});

test("large regions export at the largest scale that fits, and turned paper reaches its corners", async () => {
  for (const [w, h] of [[2100, 2100], [4200, 500], [30000, 3], [9000.3, 8000.7]]) {
    const scale = fitScale({ x: 0, y: 0, w, h }, 2);
    assert.ok(scale < 2 && scale > 0);
    await renderToCanvas({ objects: [], paper }, { x: 0, y: 0, w, h }, scale);
  }
  assert.equal(fitScale({ x: 0, y: 0, w: 500, h: 300 }, 2), 2);

  calls = [];
  const page = { ...paper, pattern: "dots" as const };
  await renderToCanvas({ objects: [], paper: page }, { x: 0, y: 0, w: 600, h: 200, angle: 45 }, 1);
  const dots = calls.filter(c => c.name === "arc").map(c => c.args as number[]);
  const at = (corner: Point2): Point2 => {
    const [x, y] = [corner[0] - 300, corner[1] - 100];
    return [300 + (x + y) * Math.SQRT1_2, 100 + (y - x) * Math.SQRT1_2];
  };
  for (const corner of [[0, 0], [600, 0], [0, 200], [600, 200]] as Point2[]) {
    const [x, y] = at(corner);
    assert.ok(dots.some(d => Math.hypot(d[0] - x, d[1] - y) < 20), `no pattern near ${corner}`);
  }
});

test("colors have a spoken name", () => {
  const names = ["#d52e36", "#ffdf35", "#1674ce", "#ffffff", "#222523", "#f9f8ed", "#a88be9", "#0dbe80"].map(c => messages.en[colorName(c)]);
  assert.deepEqual(names, ["Red", "Yellow", "Blue", "White", "Black", "Cream", "Purple", "Green"]);
});

test("incremental painting matches a full repaint through random edits", () => {
  let seed = 7;
  const random = (n: number) => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 12) % n;
  const point = (): Point2 => [60 + random(1300), 60 + random(850)];
  const narration = new NarrationSession();
  const projectScene = (objects: BoardObject[]) => narration.project(objects);
  const { editor: e } = board([], {
    projectScene,
    onMutated: () => narration.snapshot().active && narration.reconcile(e.objects, []),
  });
  const { editor: fresh } = board([], { projectScene });
  // Ids of patterns and masks count up globally.
  const markup = (editor: EditorClass) =>
    (editor.layer as unknown as FakeElement).markup.replace(/(wb-graphite|narration-mask)-\d+/g, "$1");
  let checks = 0;
  const compare = (what: string, scene?: BoardObject[]) => {
    e.flushPaint();
    fresh.log = { ...fresh.log, state: structuredClone(e.log.state) as BoardState };
    Object.assign(fresh, { v: e.v, tool: e.tool, contentHidden: e.contentHidden, ids: e.ids, editing: e.editing });
    fresh.paint(scene ? structuredClone(scene) : fresh.objects, Boolean(scene));
    assert.equal(markup(e), markup(fresh), `${what} (check ${checks})`);
    checks++;
  };
  const pick = () => {
    const picked = Array.from({ length: 1 + random(4) }, () => e.visibleObjects[random(e.visibleObjects.length)]);
    e.use("select");
    e.select(picked.filter(Boolean));
    e.paint();
  };
  const reorder = (toFront: boolean) => {
    const move = e.objects.filter(o => e.ids.includes(o.id));
    const rest = e.objects.filter(o => !move.includes(o));
    e.commit(toFront ? [...rest, ...move] : [...move, ...rest]);
  };
  const edits: Record<string, () => void> = {
    ink() {
      e.use((["pen", "pencil", "highlight", "tape"] as const)[random(4)]);
      draw(e, Array.from({ length: 6 }, point));
    },
    figure() {
      e.use(random(2) ? "shape" : "arrow");
      if (e.tool === "arrow") e.styles.arrow.path = (["straight", "curve", "elbow", "free"] as const)[random(4)];
      draw(e, [point(), point(), point()]);
    },
    write() {
      e.insert([words(crypto.randomUUID(), ...point(), "some words here", { createdSeq: 0, underline: !random(2) })]);
    },
    connect() {
      const targets = e.objects.filter(o => o.type === "shape");
      if (targets.length < 2) return;
      const ends = [random(targets.length), random(targets.length)].map(i => targets[i].id);
      e.insert([connector(crypto.randomUUID(), ends[0], ends[1], { createdSeq: 0, path: random(2) ? "elbow" : "curve" })]);
    },
    erase() {
      e.use("eraser");
      e.styles.eraser.partial = Boolean(random(2));
      e.down(point());
      e.move(point());
      if (e.drag?.scene) compare("erasing", e.drag.scene);
      e.up();
    },
    drag() {
      pick();
      const handles = (e.handles as unknown as FakeElement).children.filter(n => n.hasAttribute("data-handle"));
      const handle = handles[random(handles.length + 1)];
      const b = e.selectionFrame;
      if (!b) return;
      const from: Point2 = handle
        ? [Number(handle.getAttribute("cx")), Number(handle.getAttribute("cy"))]
        : [(b.x + b.w / 2) * e.v.zoom + e.v.x, (b.y + b.h / 2) * e.v.zoom + e.v.y];
      e.down(from, handle?.getAttribute("data-handle"));
      for (let i = 0; i < 2; i++) {
        e.move([from[0] + random(160) - 80, from[1] + random(160) - 80]);
        if (e.drag?.scene) compare("dragging", e.drag.scene);
      }
      if (random(5)) e.up();
      else {
        e.cancel();
        e.paint();
      }
    },
    edit() {
      const label = e.objects.find(o => o.type === "text") as TextObject | undefined;
      if (!label) return;
      e.editing = label.id;
      e.paint();
      compare("editing");
      const draft = { ...label, text: "new words" };
      const scene = [...e.objects.filter(o => o !== label), draft];
      e.paint(scene, true);
      compare("typing", scene);
      e.editing = null;
      if (random(2)) e.commit(e.objects.map(o => (o === label ? draft : o)));
      else e.paint();
    },
    front: () => (pick(), reorder(true)),
    back: () => (pick(), reorder(false)),
    step() {
      const next = e.objects.slice();
      const i = random(next.length);
      if (i) [next[i - 1], next[i]] = [next[i], next[i - 1]];
      e.commit(next);
    },
    group: () => (pick(), e.group("group")),
    ungroup: () => (pick(), e.group("ungroup")),
    copy: () => (pick(), e.objects.length < 60 && e.paste(e.copied(), 22)),
    remove: () => (pick(), e.objects.length > 12 && e.remove()),
    lock: () => (pick(), e.patch({ locked: !e.selected.some(o => o.locked) }, true)),
    restyle: () => (pick(), e.patch({ color: ["#d52e36", "#222523"][random(2)], shape: (["star", "round", "rect"] as const)[random(3)] })),
    tape() {
      const strip = e.objects.find(o => o.type === "tape" && !o.locked) as InkObject | undefined;
      if (strip) e.commit(e.objects.map(o => (o === strip ? { ...strip, revealed: !strip.revealed } : o)));
    },
    undo() {
      for (let i = random(4); i >= 0; i--) e.undo();
    },
    redo: () => e.undo(true),
    page: () => e.commit(e.objects, { ...paper, color: ["#ffffff", "#3b3b3b", "#f9f8ed"][random(3)] }),
    view: () => (random(2) ? e.panBy(random(400) - 200, random(300) - 150) : e.zoom([0.5, 1, 2][random(3)])),
    hide() {
      e.contentHidden = !e.contentHidden;
      e.select();
      e.paint();
    },
    narrate() {
      if (narration.snapshot().active) narration.exit();
      else if (e.objects.length) narration.enter(e.objects, []);
      e.paint();
    },
    play() {
      if (!narration.snapshot().active) return;
      narration.setPlaying(true);
      narration.tick(100 + random(1500));
      e.paint(e.objects, true);
    },
  };
  const names = Object.keys(edits);
  const used = new Set<string>();
  for (let i = 0; i < 900; i++) {
    const name = i < 12 ? ["ink", "figure", "write"][i % 3] : names[random(names.length)];
    if (e.contentHidden && name !== "hide" && random(3)) continue;
    edits[name]();
    used.add(name);
    compare(name);
  }
  assert.equal(used.size, names.length);
  assert.ok(checks > 700);
});
