/**
 * What the page gets from `okf ui`, held to recorded answers.
 *
 * The process behind the page can read and write every file in the bundle and
 * answers HTTP, so the first half is about who may reach it: a regression there
 * is not a broken feature, it is an open door. The second half drives every
 * method in `RpcSchema` that has no effect outside the sandbox, over the same
 * WebSocket the page uses. The answers were first recorded from the TypeScript
 * server this one replaced; `--update-snapshots` re-records a deliberate change.
 */

import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { copyFile, mkdir, mkdtemp, readFile, readdir, writeFile } from "fs/promises";
import { tmpdir } from "os";
import { basename, join } from "path";
import { MCP_BINARY, OKF_BINARY, answersReady, brief, initBundle, removeTempDir } from "./helpers";

const ready = answersReady("page test");

/** Where the "Unsloth" target expects its model server. */
const MODEL_PORT = 8888;

const assistant = (content: string, toolCalls?: unknown[]) => ({
  choices: [{ message: { role: "assistant", content, ...(toolCalls ? { tool_calls: toolCalls } : {}) }, finish_reason: toolCalls ? "tool_calls" : "stop" }],
  usage: { prompt_tokens: 100, completion_tokens: 20 },
});
const toolCall = (name: string, args: string) => ({ id: "c1", type: "function", function: { name, arguments: args } });

describe.skipIf(!ready)("the page's server", () => {
  let root: string;
  let bundle: string;
  let home: string;
  let proc: Bun.Subprocess<"ignore", "pipe", "pipe">;
  let origin: string;
  let token: string;
  let socket: WebSocket;
  let nextId = 1;
  const waiting = new Map<number, (message: { result?: unknown; error?: unknown }) => void>();
  const pushed: Array<{ type: string; payload: unknown }> = [];

  /** Call one method; an error comes back as `{ error }`, as the page sees it. */
  function call(method: string, params: unknown = {}): Promise<unknown> {
    const id = nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`${method} was not answered`)), 20_000);
      waiting.set(id, (message) => {
        clearTimeout(timer);
        resolve(message.error === undefined ? (message.result ?? null) : { error: message.error });
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }

  const days = (): string[] => {
    const now = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    return [now.toISOString().slice(0, 10), `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`];
  };

  /** Object keys in one order: the page reads by name, so the order means nothing. */
  const sorted = (_key: string, value: unknown): unknown =>
    value && typeof value === "object" && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1)))
      : value;

  function normalize(value: unknown): string {
    let text = JSON.stringify(value, sorted, 2);
    for (const [path, name] of [[bundle, "<BUNDLE>"], [home, "<HOME>"], [root, "<ROOT>"], [MCP_BINARY, "<OKF_MCP>"]] as const) {
      for (const form of [JSON.stringify(JSON.stringify(path).slice(1, -1)).slice(1, -1), JSON.stringify(path).slice(1, -1), path.replace(/\\/g, "/"), path]) {
        text = text.replaceAll(form, name);
      }
    }
    text = text
      .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?/g, "<TIME>")
      // A base shows file.mtime with a space; the milliseconds go when they are 0.
      .replace(new RegExp(`(?:${days().join("|")}) \\d{2}:\\d{2}:\\d{2}(\\.\\d+)?`, "g"), "<TIME>")
      // The system's own words for a failure differ by OS and language.
      .replace(/((?:を起動できません|に接続できません)（[^）]*）: )(?:\\.|[^"\\])*/g, "$1<REASON>")
      .replace(/("\w*(?:mtime|Mtime|At|Ms|ms)\w*":\s*)\d+(\.\d+)?/g, "$1<N>");
    for (const day of days()) text = text.replaceAll(day, "<TODAY>");
    return text;
  }

  /** Run a script of calls and hold each answer to its record. */
  async function check(script: ReadonlyArray<readonly [string, unknown?]>): Promise<void> {
    for (const [method, params = {}] of script) {
      const label = brief(normalize({ [method]: params }), 300);
      expect(`${label}\n${brief(normalize(await call(method, params)))}`).toMatchSnapshot();
    }
  }

  beforeAll(async () => {
    root = await mkdtemp(join(tmpdir(), "okf-page-"));
    bundle = join(root, "bundle");
    home = join(root, "home");
    const app = join(root, "app");
    const nothing = join(root, "path");
    const config = process.platform === "win32" ? join(home, "AppData", "Roaming") : home;
    for (const dir of [bundle, home, config, app, nothing]) await mkdir(dir, { recursive: true });
    initBundle(bundle);

    // Alone in a folder: the page it serves is the one compiled into it.
    const binary = join(app, basename(OKF_BINARY));
    await copyFile(OKF_BINARY, binary);

    const env: Record<string, string> = {};
    for (const [key, value] of Object.entries(process.env)) {
      if (value !== undefined && !/^(OKF_|XDG_|PATH$|APPDATA$|LOCALAPPDATA$|HOME$|USERPROFILE$|HOMEDRIVE$|HOMEPATH$|OneDrive|\w+_API_KEY$)/i.test(key)) env[key] = value;
    }
    proc = Bun.spawn([binary, "ui", "--bundle", bundle, "--open", "false"], {
      cwd: app,
      env: {
        ...env,
        PATH: nothing,
        HOME: home,
        USERPROFILE: home,
        APPDATA: config,
        LOCALAPPDATA: join(home, "AppData", "Local"),
        XDG_CONFIG_HOME: join(home, ".config"),
        UNSLOTH_API_KEY: "page-test-key",
      },
      stdin: "ignore",
      stdout: "pipe",
      stderr: "pipe",
    });
    let printed = "";
    const reader = proc.stdout.getReader();
    let url: RegExpExecArray | null = null;
    while (!(url = /(http:\/\/127\.0\.0\.1:\d+)\/\?token=([0-9a-f]+)/.exec(printed))) {
      const { value, done } = await reader.read();
      if (done) throw new Error(`okf ui stopped: ${await new Response(proc.stderr).text()}`);
      printed += new TextDecoder().decode(value);
    }
    [, origin, token] = url as unknown as [string, string, string];

    socket = new WebSocket(`${origin.replace("http", "ws")}/rpc?token=${token}`);
    socket.onmessage = (event) => {
      const message = JSON.parse(String(event.data));
      if (typeof message.type === "string") pushed.push(message);
      else waiting.get(message.id)?.(message);
    };
    await new Promise((resolve, reject) => {
      socket.onopen = resolve;
      socket.onerror = reject;
    });
  }, 60_000);

  afterAll(async () => {
    socket?.close();
    proc?.kill();
    await proc?.exited;
    await removeTempDir(root);
  });

  test("only a request that carries this run's token is answered", async () => {
    const status = async (path: string, cookie?: string) =>
      (await fetch(`${origin}${path}`, cookie ? { headers: { cookie } } : {})).status;

    // 24 random bytes as hex: a short token is a speed bump.
    expect(token).toMatch(/^[a-f0-9]{48}$/);
    expect(await status("/")).toBe(403);
    expect(await status("/?token=deadbeef")).toBe(403);
    expect(await status("/", "okf_token=deadbeef")).toBe(403);
    expect(await status("/", `okf_token=${token}`)).toBe(200);
    // Cookies ignore the port, so every local server shares a jar with this
    // one: the whole bundle is behind /rpc, which demands the token itself.
    expect(await status("/rpc", `okf_token=${token}`)).toBe(403);
    expect(await status(`/nope.js?token=${token}`)).toBe(404);
    for (const attempt of ["/../package.json", "/..%2Fpackage.json", "/assets/../../package.json", "/%2e%2e/bundle/AGENTS.md"]) {
      expect(await status(`${attempt}?token=${token}`), attempt).not.toBe(200);
    }
  });

  test("the page arrives with its cookie, and its assets on that cookie alone", async () => {
    const page = await fetch(`${origin}/?token=${token}`);
    expect(page.status).toBe(200);
    const cookie = page.headers.get("set-cookie") ?? "";
    expect(cookie).toContain("HttpOnly");
    expect(cookie).toContain("SameSite=Strict");
    const asset = /(?:src|href)="\.?(\/assets\/[^"]+)"/.exec(await page.text())?.[1];
    expect(asset).toBeDefined();
    expect((await fetch(`${origin}${asset}`, { headers: { cookie: `okf_token=${token}` } })).status).toBe(200);
  });

  test("files, concepts, search and the index", async () => {
    await check([
      ["getBundleInfo"],
      ["restoreSession"],
      ["listDir"],
      ["listDir", { path: "wiki", recursive: true }],
      ["listDir", { path: "../.." }],
      ["readFile", { path: "wiki/hello.md" }],
      ["readFile", { path: "wiki/nope.md" }],
      ["readFile", { path: "../secret" }],
      ["createConcept", { path: "wiki/alpha.md", type: "Concept", title: "Alpha", description: "最初の概念", tags: ["page"], body: "日本語の検索。[[beta]] と [[nowhere]]。" }],
      ["createConcept", { path: "wiki/alpha.md", type: "Concept" }],
      ["createConcept", { path: "wiki/bare.md", type: "Entity" }],
      ["writeFile", { path: "wiki/beta.md", content: "---\ntype: Concept\ntitle: Beta\ntags: [DEAD]\n---\n\n# Beta\n\n検索できる。\n" }],
      ["writeFile", { path: "raw/mine.md", content: "a person may write here\n", log: false }],
      ["writeFile", { path: ".rag/x", content: "x" }],
      ["readFile", { path: "wiki/alpha.md" }],
      ["search", { query: "検索" }],
      ["search", { query: "検索", limit: 1, type: "Concept", tags: ["page"], pathPrefix: "wiki/" }],
      ["search", { query: "" }],
      ["resolveLink", { from: "wiki/alpha.md", target: "beta" }],
      ["resolveLink", { from: "wiki/alpha.md", target: "nowhere" }],
      ["listConcepts"],
      ["listTags"],
      ["unresolvedLinks"],
      ["createDirectory", { path: "wiki/empty" }],
      ["createDirectory", { path: "../out" }],
      ["movePath", { from: "wiki/beta.md", to: "wiki/topic/beta.md" }],
      ["movePath", { from: "wiki/nope.md", to: "wiki/x.md" }],
      ["readFile", { path: "wiki/alpha.md" }],
      ["promotePath", { from: "raw/mine.md", to: "wiki/mine.md" }],
      ["promotePath", { from: "wiki/bare.md", to: "wiki/y.md" }],
      ["captureFiles", { files: [{ name: "../..\\evil:name?.md", content: "x" }, { name: ".hidden", content: "y" }, { name: "page.html", content: "<p>z</p>" }] }],
      ["captureFiles", { files: [{ name: "page.html", content: "again" }] }],
      ["captureFiles", { files: [{ name: "big.md", content: "a".repeat(9_000_000) }] }],
      ["deletePath", { path: "wiki/topic/beta.md" }],
      ["deletePath", { path: "wiki/nope.md" }],
      ["openDaily"],
      ["openDaily"],
      ["rebuildIndex"],
      ["rebuildRag"],
      ["checkConformance"],
      ["openExternal", { url: "file:///etc/passwd" }],
      ["openExternal", { url: "javascript:alert(1)" }],
      ["noSuchMethod"],
      ["listDir", { path: "", recursive: true }],
      ["readFile", { path: "wiki/log.md" }],
    ]);
  }, 60_000);

  test("bases and canvases", async () => {
    await check([
      ["baseView", { path: "wiki/bases/products-and-dead.base" }],
      ["baseView", { path: "wiki/bases/products-and-dead.base", view: "nope" }],
      ["baseView", { path: "wiki/nope.base" }],
      ["newCanvas"],
      ["newCanvas", { name: "a/b:c.canvas" }],
      ["newCanvas", { name: "a/b:c" }],
      ["canvasFromLinks", { root: "alpha", depth: 1 }],
      ["canvasFromLinks", { root: "alpha", depth: 2, includeDead: true, groupByPara: true }],
      ["canvasFromLinks", { root: "nope", depth: 1 }],
      ["readFile", { path: "wiki/graph/canvases/alpha-relations.canvas" }],
    ]);
  }, 60_000);

  test("skills", async () => {
    await check([
      ["listSkills"],
      ["listSkillCategories"],
      ["findSkill", { task: "資料を取り込みたい" }],
      ["findSkill", { task: "lint", limit: 1 }],
      ["openSkillFile", { name: "okf-ingest" }],
      ["openSkillFile", { name: "nope" }],
      ["createSkill", { name: "weekly-review", description: "週次の振り返り。毎週の終わりに。", when: ["週次"], category: "routine" }],
      ["createSkill", { name: "Bad Name", description: "x" }],
      ["createSkill", { name: "plain", description: "説明" }],
      ["listSkillCategories"],
      ["readFile", { path: "wiki/skills/routine/weekly-review/SKILL.md" }],
      ["listDir", { path: "wiki/skills", recursive: true }],
    ]);
  }, 60_000);

  test("the session survives on disk, clamped to what is usable", async () => {
    await check([
      ["setEditorWidth", { width: 5 }],
      ["restoreSession"],
      ["setEditorWidth", { width: 72.6 }],
      ["readFile", { path: "wiki/alpha.md" }],
      ["readFile", { path: "raw/mine.md" }],
      ["restoreSession"],
      ["closeBundle"],
      ["getBundleInfo"],
      ["listConcepts"],
      ["listDir"],
      // Reopened from the file, at the last note worth returning to.
      ["restoreSession"],
      ["openBundle", { path: join(root, "not-there") }],
      ["openBundle", { path: bundle }],
      ["restoreSession"],
    ]);
  }, 60_000);

  test("another MCP server: connect, list, import into raw/, disconnect", async () => {
    // The "external" server is a second bundle's own, so it needs no package.
    const source = join(root, "source");
    await mkdir(source);
    initBundle(source);
    const registry = (await call("openServerConfig")) as string;
    expect(registry.startsWith(home), "kept outside every bundle").toBe(true);
    await mkdir(join(registry, ".."), { recursive: true });

    await writeFile(registry, "{ not json", "utf8");
    await check([["listConnections"]]);
    await writeFile(
      registry,
      JSON.stringify({
        mcpServers: {
          external: { label: "外部バンドル", command: MCP_BINARY, env: { OKF_BUNDLE: source } },
          missing: { command: "definitely-not-a-real-binary-xyz" },
          broken: {},
        },
      }),
      "utf8"
    );

    await check([
      ["addServerPreset", { preset: "nope" }],
      ["addServerPreset", { preset: "notion" }],
      ["listConnections"],
      ["connectServer", { id: "nope" }],
      ["connectServer", { id: "missing" }],
      // Refused by name before anything is downloaded.
      ["connectServer", { id: "notion" }],
      ["listRemoteTools", { id: "external" }],
      ["connectServer", { id: "external" }],
      ["connectServer", { id: "external" }],
      ["listRemoteTools", { id: "external" }],
      ["importFromServer", { id: "external", tool: "read_agents_md", args: {}, title: "外部の契約" }],
      ["importFromServer", { id: "external", tool: "read_agents_md", args: {}, title: "外部の契約" }],
      ["importFromServer", { id: "external", tool: "read_file", args: { path: "wiki/hello.md" }, title: "<img src=x onerror=alert(1)>" }],
      ["importFromServer", { id: "external", tool: "no_such_tool", args: {} }],
      ["listDir", { path: "raw", recursive: true }],
      ["disconnectServer", { id: "external" }],
      ["listConnections"],
    ]);
    const captured = join(bundle, "raw", "external");
    for (const name of (await readdir(captured)).sort()) {
      expect(`${normalize(name)}\n${brief(normalize(await readFile(join(captured, name), "utf8")), 900)}`).toMatchSnapshot();
    }
  }, 60_000);

  test("connecting agent hosts, each config inside the sandbox", async () => {
    await check([
      ["listConnectTargets"],
      ["previewConnect", { id: "claude-code" }],
      ["previewConnect", { id: "nope" }],
      ["applyConnect", { id: "codex" }],
      ["applyConnect", { id: "codex" }],
      ["applyConnect", { id: "opencode" }],
      ["applyConnect", { id: "ollama" }],
      ["connectAllTargets"],
      ["listConnectTargets"],
    ]);
  }, 60_000);

  test("the built-in agent runs the model's tool calls and stops when told", async () => {
    const received: Array<{ messages: Array<{ role: string }> }> = [];
    let turns: unknown[] = [];
    const keys = new Set<string | null>();
    const model = Bun.serve({
      port: MODEL_PORT,
      hostname: "127.0.0.1",
      async fetch(request) {
        keys.add(request.headers.get("authorization"));
        if (request.url.endsWith("/models")) return Response.json({ data: [{ id: "stub-model" }] });
        received.push((await request.json()) as (typeof received)[number]);
        return Response.json(turns.length > 1 ? turns.shift() : turns[0]);
      },
    });
    const run = async (task: string, script: unknown[], limits: object = {}) => {
      turns = script;
      received.length = 0;
      pushed.length = 0;
      const result = await call("runLocalAgent", { id: "unsloth", model: "stub-model", task, ...limits });
      const steps = pushed.filter((message) => message.type === "agentStep");
      expect(brief(normalize({ task, result, steps, received }), 12_000)).toMatchSnapshot();
    };
    try {
      await check([["listLocalModels", { id: "unsloth" }], ["runLocalAgent", { id: "unsloth", model: "not-installed", task: "x" }]]);
      expect([...keys]).toEqual(["Bearer page-test-key"]);
      const find = [toolCall("skill_find", '{"task":"議事録を取り込む"}')];
      await run("議事録を取り込みたい", [assistant("", find), assistant("okf-ingest を使ってください。")]);
      // No procedure is sent until the model asks for one.
      expect(JSON.stringify(received)).not.toContain("# ");
      await run("開く", [assistant("", [toolCall("skill_open", '{"name":"okf-ingest"}')]), assistant("手順に従います。")]);
      await run("失敗", [assistant("", [toolCall("skill_open", '{"name":"nope"}')]), assistant("ありませんでした。")]);
      await run("壊れた引数", [assistant("", [toolCall("search", "{broken")]), assistant("直しました。")]);
      await run("止まらない", [assistant("", find)], { maxRounds: 3 });
      await run("予算", [assistant("", find)], { tokenBudget: 150 });
    } finally {
      await model.stop(true);
    }
    await check([["listLocalModels", { id: "unsloth" }]]);
  }, 60_000);
});
