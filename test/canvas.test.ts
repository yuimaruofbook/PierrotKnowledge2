/** The canvas code the page runs: validating what it is about to draw, and the drawing's geometry. */

import { describe, expect, test } from "bun:test";
import {
  MAX_CANVAS_BYTES,
  MAX_CANVAS_NODES,
  describeCanvasErrors,
  groupParents,
  parseCanvas,
  validateCanvas,
} from "../src/shared/okf/canvas";
import {
  anchorPoint,
  arrowHead,
  boundsOf,
  edgeGeometry,
  fitView,
  freshId,
  heldByAny,
  sideFacing,
  stringifyCanvas,
  zoomAt,
} from "../src/shared/okf/canvas-geometry";


/** What one group holds, found the slow way: the reference `heldByAny` must agree with. */
function heldBy(nodes: readonly { id: string }[], parents: readonly number[], group: number): number[] {
  const held: number[] = [];
  nodes.forEach((_, i) => {
    // Walk up the chain of parents; it ends because `groupParents` never forms a cycle.
    for (let at = parents[i] ?? -1, guard = 0; at !== -1 && guard <= nodes.length; at = parents[at] ?? -1, guard++) {
      if (at === group) {
        held.push(i);
        return;
      }
    }
  });
  return held;
}

const node = (id: string, extra: Record<string, unknown> = {}) => ({
  id,
  type: "text",
  text: id,
  x: 0,
  y: 0,
  width: 100,
  height: 50,
  ...extra,
});

describe("JSON Canvas validation", () => {
  test("an empty canvas and a full one are valid; unknown keys are fine", () => {
    expect(validateCanvas({})).toEqual([]);
    expect(validateCanvas({ nodes: [], edges: [], metadata: { a: 1 } })).toEqual([]);
    const full = {
      nodes: [
        node("a", { color: "3", extra: [1, 2] }),
        { id: "f", type: "file", file: "wiki/x.md", subpath: "#H", x: -5, y: 5, width: 10, height: 10, color: "#FF00aa" },
        { id: "l", type: "link", url: "https://example.com", x: 0, y: 0, width: 10, height: 10 },
        { id: "g", type: "group", label: "G", background: "bg.png", backgroundStyle: "ratio", x: 0, y: 0, width: 10, height: 10 },
      ],
      edges: [
        { id: "e", fromNode: "a", toNode: "f", fromSide: "right", toSide: "left", fromEnd: "none", toEnd: "arrow", color: "1", label: "x" },
      ],
    };
    expect(validateCanvas(full)).toEqual([]);
  });

  test("every field is checked, and the message says where", () => {
    expect(validateCanvas([])).toEqual(["the canvas must be a JSON object"]);
    expect(validateCanvas({ nodes: {} })).toEqual(["nodes must be an array"]);
    expect(validateCanvas({ nodes: [5] })).toEqual(["nodes[0] must be an object"]);
    expect(validateCanvas({ nodes: [node("a", { type: "image" })] })).toEqual([
      "nodes[0].type must be text, file, link or group",
    ]);
    expect(validateCanvas({ nodes: [node("a", { x: 1.5 })] })[0]).toBe("nodes[0].x must be an integer from -10000000 to 10000000");
    expect(validateCanvas({ nodes: [node("a", { width: 0 })] })[0]).toBe("nodes[0].width must be an integer from 1 to 10000000");
    expect(validateCanvas({ nodes: [node("a", { color: "7" })] })[0]).toBe('nodes[0].color must be "1" to "6" or a #hex colour');
    expect(validateCanvas({ nodes: [node("a", { color: "#12" })] })).toHaveLength(1);
    expect(validateCanvas({ nodes: [node("a", { text: 5 })] })).toEqual(["nodes[0].text must be a string"]);
    expect(validateCanvas({ nodes: [{ ...node("a"), type: "file", text: undefined }] })).toEqual([
      "nodes[0].file must be a non-empty path",
    ]);
    expect(validateCanvas({ nodes: [{ ...node("a"), type: "file", file: "x.md", subpath: "H" }] })).toEqual([
      "nodes[0].subpath must be a string starting with #",
    ]);
    expect(validateCanvas({ nodes: [{ ...node("a"), type: "link" }] })).toEqual(["nodes[0].url must be a non-empty string"]);
    expect(validateCanvas({ nodes: [{ ...node("a"), type: "group", backgroundStyle: "tile" }] })).toEqual([
      "nodes[0].backgroundStyle must be cover, ratio or repeat",
    ]);
    expect(validateCanvas({ nodes: [node("a"), node("a")] })).toEqual(["nodes[1].id 'a' is used twice"]);
    expect(validateCanvas({ nodes: [node("")] })[0]).toContain("nodes[0].id must be a non-empty string");
  });

  test("edges must join existing nodes and use the spec's sides and ends", () => {
    const nodes = [node("a"), node("b")];
    const edge = (extra: Record<string, unknown>) => ({ edges: [{ id: "e", fromNode: "a", toNode: "b", ...extra }], nodes });
    expect(validateCanvas(edge({}))).toEqual([]);
    expect(validateCanvas(edge({ toNode: "zz" }))).toEqual(["edges[0].toNode 'zz' is not a node"]);
    expect(validateCanvas(edge({ fromNode: 3 }))).toEqual(["edges[0].fromNode must be a node id"]);
    expect(validateCanvas(edge({ fromSide: "middle" }))).toEqual(["edges[0].fromSide must be top, right, bottom or left"]);
    expect(validateCanvas(edge({ toEnd: "dot" }))).toEqual(["edges[0].toEnd must be none or arrow"]);
    expect(validateCanvas(edge({ label: 4 }))).toEqual(["edges[0].label must be a string"]);
    expect(validateCanvas({ nodes, edges: [{ id: "e", fromNode: "a", toNode: "b" }, { id: "e", fromNode: "a", toNode: "b" }] })).toEqual([
      "edges[1].id 'e' is used twice",
    ]);
  });

  test("errors are capped in the message and counted", () => {
    const errors = Array.from({ length: 14 }, (_, i) => `e${i}`);
    expect(describeCanvasErrors(errors)).toBe(`${errors.slice(0, 10).join("; ")}; and 4 more`);
    expect(describeCanvasErrors(["only"])).toBe("only");
  });

  test("parseCanvas separates not-JSON from not-a-canvas", () => {
    expect(parseCanvas("")).toEqual({ ok: false, errors: ["the content is not valid JSON"] });
    expect(parseCanvas("{")).toEqual({ ok: false, errors: ["the content is not valid JSON"] });
    expect(parseCanvas("[]")).toEqual({ ok: false, errors: ["the canvas must be a JSON object"] });
    const ok = parseCanvas('{"nodes":[],"edges":[]}');
    expect(ok.ok).toBe(true);
  });
});

describe("hostile canvases answer with errors, quickly", () => {
  const timed = <T>(fn: () => T): { value: T; ms: number } => {
    const start = performance.now();
    const value = fn();
    return { value, ms: performance.now() - start };
  };

  test("too many nodes or edges", () => {
    const nodes = Array.from({ length: MAX_CANVAS_NODES + 1 }, (_, i) => node(`n${i}`));
    const { value, ms } = timed(() => parseCanvas(JSON.stringify({ nodes })));
    expect(value).toEqual({ ok: false, errors: [`too many nodes: the limit is ${MAX_CANVAS_NODES}`] });
    expect(ms).toBeLessThan(1000);
    const edges = Array.from({ length: 5001 }, (_, i) => ({ id: `e${i}`, fromNode: "a", toNode: "a" }));
    expect(parseCanvas(JSON.stringify({ nodes: [node("a")], edges }))).toEqual({
      ok: false,
      errors: ["too many edges: the limit is 5000"],
    });
  });

  test("a bracket bomb never reaches the parser", () => {
    const { value, ms } = timed(() => parseCanvas("[".repeat(200_000)));
    expect(value).toEqual({ ok: false, errors: ["the canvas is nested deeper than 32 levels"] });
    expect(ms).toBeLessThan(1000);
    const deepKey = `{"nodes":[],"x":${"[".repeat(40)}${"]".repeat(40)}}`;
    expect(parseCanvas(deepKey).ok).toBe(false);
    // Brackets inside strings do not count.
    expect(parseCanvas(`{"nodes":[${JSON.stringify(node("a", { text: "[".repeat(100) }))}]}`).ok).toBe(true);
  });

  test("an oversized file is refused by size first", () => {
    const { value } = timed(() => parseCanvas(`{"x":"${"a".repeat(MAX_CANVAS_BYTES)}"}`));
    expect(value).toEqual({ ok: false, errors: [`the canvas is larger than ${MAX_CANVAS_BYTES} bytes`] });
  });

  test("groups that contain each other cannot loop", () => {
    const same = (id: string) => ({ id, type: "group", label: id, x: 0, y: 0, width: 500, height: 500 });
    const nodes = [same("g1"), same("g2"), same("g3"), node("t", { x: 10, y: 10 })] as never;
    const parents = groupParents(nodes);
    // Earlier-drawn groups hold later ones; nothing is its own ancestor.
    expect(parents).toEqual([-1, 0, 1, 2]);

    const many = [
      ...Array.from({ length: 1000 }, (_, i) => ({ id: `g${i}`, type: "group", x: 0, y: 0, width: 900, height: 900 })),
      ...Array.from({ length: 1000 }, (_, i) => node(`n${i}`, { x: 1, y: 1 })),
    ] as never;
    const { value, ms } = timed(() => groupParents(many));
    expect(value.at(-1)).toBe(999);
    expect(ms).toBeLessThan(5000);
  });
});

describe("canvas geometry", () => {
  const a = { x: 0, y: 0, width: 100, height: 50 };
  const b = { x: 300, y: 0, width: 100, height: 50 };

  test("anchors are the middle of a side, and a missing side faces the other node", () => {
    expect(anchorPoint(a, "right")).toEqual([100, 25]);
    expect(anchorPoint(a, "bottom")).toEqual([50, 50]);
    expect(sideFacing(a, [500, 25])).toBe("right");
    expect(sideFacing(a, [50, -500])).toBe("top");
    const geo = edgeGeometry({}, a, b);
    expect([geo.fromSide, geo.toSide]).toEqual(["right", "left"]);
    expect(geo.mid).toEqual([200, 25]);
    expect(geo.d.startsWith("M 100 25 C ")).toBe(true);
    expect(edgeGeometry({ fromSide: "bottom", toSide: "top" }, a, b).fromSide).toBe("bottom");
  });

  test("an arrowhead's tip is the point it is given", () => {
    expect(arrowHead([100, 25], "left").startsWith("100,25 ")).toBe(true);
  });

  test("fit centres the content and never magnifies; zoom keeps the point under the cursor", () => {
    expect(boundsOf([])).toBeNull();
    const bounds = boundsOf([a, b])!;
    expect(bounds).toEqual({ x: 0, y: 0, width: 400, height: 50 });
    const view = fitView(bounds, 1000, 600);
    expect(view.k).toBe(1);
    expect(view.x + 200 * view.k).toBe(500);
    expect(fitView(bounds, 200, 600).k).toBeLessThan(1);
    const zoomed = zoomAt({ x: 10, y: 20, k: 1 }, 2, 110, 120);
    // The canvas point (100, 100) was at screen (110, 120) and still is.
    expect([zoomed.x + 100 * zoomed.k, zoomed.y + 100 * zoomed.k]).toEqual([110, 120]);
    expect(zoomAt({ x: 0, y: 0, k: 1 }, 1000, 0, 0).k).toBe(4);
  });

  test("a canvas is saved the way Obsidian lays it out, and every other key survives", () => {
    const text = '{\n\t"nodes":[\n\t\t{"id":"a","type":"text","text":"t","x":0,"y":0,"width":1,"height":1}\n\t],\n\t"edges":[],\n\t"extra":{"k":[1,2]}\n}';
    const parsed = parseCanvas(text);
    expect(parsed.ok && stringifyCanvas(parsed.value)).toBe(text);
    expect(stringifyCanvas({})).toBe("{}");
  });

  test("ids are fresh, and a group holds what lies inside it however deep", () => {
    const seen = new Set(["0000000000000000"]);
    // The first draw lands on a taken id, so a second one is made.
    let calls = 0;
    expect(freshId(seen, () => (calls++ < 16 ? 0 : 0.5))).toBe("8888888888888888");
    expect(freshId(new Set(), () => 0.5)).toBe("8888888888888888");
    const nodes = [
      { id: "outer", type: "group", x: 0, y: 0, width: 500, height: 500 },
      { id: "inner", type: "group", x: 10, y: 10, width: 300, height: 300 },
      node("t", { x: 20, y: 20 }),
      node("far", { x: 900, y: 900 }),
    ] as never;
    expect(heldBy(nodes, groupParents(nodes), 0)).toEqual([1, 2]);
    expect(heldBy(nodes, groupParents(nodes), 1)).toEqual([2]);
  });
});

describe("group descendants in one pass", () => {
  test("heldByAny agrees with heldBy for every set of groups", () => {
    const nodes = [
      { id: "outer", type: "group", x: 0, y: 0, width: 500, height: 500 },
      { id: "inner", type: "group", x: 10, y: 10, width: 300, height: 300 },
      { id: "t", type: "text", text: "t", x: 20, y: 20, width: 10, height: 10 },
      { id: "u", type: "text", text: "u", x: 400, y: 400, width: 10, height: 10 },
      { id: "far", type: "text", text: "f", x: 900, y: 900, width: 10, height: 10 },
      { id: "solo", type: "group", x: 800, y: 800, width: 300, height: 300 },
    ] as never as Parameters<typeof groupParents>[0];
    const parents = groupParents(nodes);
    for (const groups of [[0], [1], [5], [0, 1], [1, 5], [0, 1, 5], []]) {
      const expected = [...new Set(groups.flatMap((g) => heldBy(nodes, parents, g)))].sort((a, b) => a - b);
      expect(heldByAny(parents, new Set(groups))).toEqual(expected);
    }
  });
});
