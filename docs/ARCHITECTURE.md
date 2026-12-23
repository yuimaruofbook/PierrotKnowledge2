# Architecture

## Process model

```
┌──────────────────────────────────────────────────────┐
│ okf: `okf ui`, or `okf-mcp` / `okf serve` headless   │
│                                                      │
│   Workspace ──┬── Bundle    (okf/)  concepts + graph │
│               ├── FtsIndex  (rag/)  SQLite FTS5      │
│               └── Watcher   (watch) external edits   │
│         ▲                                            │
│         │ same object, two front ends                │
│    ┌────┴─────┬──────────────┐                       │
│  RPC handlers │  MCP stdio server                    │
└────┬──────────┴──────────────┬───────────────────────┘
     │ typed RPC over a         │ JSON-RPC 2.0 (NDJSON)
     │ loopback WebSocket       │
     ▼                          ▼
 Your own browser           External agents
 (vanilla TS UI)            (Claude Code, …)
```

`Workspace` is the single place that opens a bundle, enforces the layer
contract, writes files, appends to `log.md` and updates the index. The GUI and
the MCP server are both thin adapters over it — which is what makes a human
edit and an agent edit genuinely symmetric rather than merely similar.

The webview owns no filesystem capability. Every path it knows came from the
server side over RPC.

## Layer contract

| Layer | Path | Mutability | Enforced by |
|-------|------|------------|-------------|
| 1 Raw | `raw/` | Immutable | `BundlePaths.assertWritable` |
| 2 Wiki | `wiki/` (or the bundle root) | Read/write by human + agent | — |
| 3 RAG | `.rag/` | Rebuild only | `BundlePaths.assertWritable` |

Layer checks run on the *resolved* absolute path, not on a string prefix, so
`./raw/x`, `raw\x` and `wiki/../raw/x` are all rejected. The same resolver
rejects traversal out of the bundle, which matters because MCP hands
agent-authored paths straight to the read and write calls.

### Flat bundles

`wiki/` is detected, not required. When it is absent the bundle root *is* the
wiki layer, so an existing folder of Markdown opens as a bundle with no
restructuring. `BundleInfo.wikiDir` tells the UI which layout it got.

## Data flow

1. **Open** — walk the wiki layer → parse concepts → resolve links in a second
   pass (every id must be known first) → invert the graph into backlinks →
   `FtsIndex.sync` reindexes only what changed by mtime.
2. **Edit** — resolve and layer-check the path → write → reparse → update the
   FTS row → append one row to `log.md`. When the page is new, links elsewhere
   that name it are resolved again, so the graph matches what a reload would find.
3. **Search** — text is bigram-normalised, quoted per term into an FTS5 `MATCH`
   expression, then ranked by BM25 over chunks with the title weighted 12× and
   the heading 4× the body.
4. **External change** — the watcher debounces, skips the app's own writes,
   refreshes just those paths, and pushes `fileChanged` to the UI. A clean
   buffer reloads silently; a dirty one is flagged, never overwritten.

## Why these choices

**The browser you already run, over shipping one** — until 0.5.0 this was a
packaged desktop app built on the system WebView instead of a bundled Chromium.
The premise did not survive measurement. Windows starts six renderer processes
for one window (360 MB), and the packaged build carried a second Bun runtime,
for 633 MB resident against 135 MB serving the identical interface to an open
browser.

The window was removed once its last exclusive capability — the native folder
dialog — was replaced by asking the OS directly (`rust/src/platform.rs`). What
it cost to keep was 5× the memory and a patched pin of a young framework; what
it bought was a page unreachable by browser extensions, which is real but
addressable with an extension-free browser profile.

**Vanilla TS over a framework** — the UI is a tree, a textarea and a result
list. The whole view bundle is ~80 kB, most of it the Markdown parser; a
framework would cost more than the feature set it would serve.

**No UI framework and now no UI runtime** — with the desktop shell gone the
page's dependency list is `marked`, `turndown` (+ its GFM plugin) and Vite.
`node_modules` went from 504 MB to 145 MB, and the patched-dependency
maintenance — a fork-pin re-checked on every upgrade — went with it. It also
unblocked `exactOptionalPropertyTypes`, which had been held off only because
that package shipped raw `.ts` that `skipLibCheck` could not hide.

**FTS5 over embeddings** — keyword search over a curated OKF corpus is enough
for agent retrieval, and it costs one file: no model, no API key, no vector
store. `.rag/` is disposable by design. The honest limit is paraphrase: a
question sharing no vocabulary with the answer will not be found, which is why
retrieval returns the best lexical matches with citations for the agent to
judge rather than claiming semantic understanding.

**Bigrams over a stock tokenizer** — `unicode61` cannot segment Japanese, so
`軽量` mid-sentence is unfindable; `trigram` cannot match anything under three
characters, which excludes most Japanese words. Expanding CJK runs to
overlapping bigrams at both index and query time makes both ends agree, and
`unicode61` preserves a space-separated bigram even across a script boundary.

**Chunks over documents** — retrieving a whole page returns mostly irrelevant
text and crowds the context window. Headings are the author's own structure, so
sections make honest chunks, each carrying a heading path that is both context
for a model and a citable anchor for a person.

**Sanitised DOM over `innerHTML`** — note content is untrusted: it comes from
disk, from imports, and from agents. The webview holds an RPC bridge to a
process with full filesystem authority, so the preview renders through an
element/attribute allowlist and a URL-scheme check, behind a restrictive CSP.

## Module map

| Path | Responsibility |
|------|----------------|
| `rust/src/shared/okf/text.rs` | Bigram normalisation, query building, snippets. The reason Japanese search works. |
| `rust/src/shared/okf/chunk.rs` | Heading-based chunking and citation anchors. |
| `rust/src/shared/okf/links.rs` | Link extraction, resolution, and code masking. |
| `rust/src/shared/okf/rename.rs` | Link rewriting, so a move cannot break the graph. |
| `rust/src/shared/okf/` (rest) | Frontmatter framing, ids, conformance, reserved-file rendering. No I/O. |
| `src/shared/fuzzy.ts` | Subsequence ranking for the switcher and autocomplete. |
| `src/shared/types.ts` | Data types only, as the page sees them. |
| `src/shared/rpc-schema.ts` | The typed RPC contract: what each side handles and receives. |
| `rust/src/okf/paths.rs` | Path containment and the layer contract. The only way to build an absolute path. |
| `rust/src/okf/bundle.rs` | Filesystem read model: walk, read, write, move, delete, index/log, graph. |
| `rust/src/okf/parser.rs` | The only YAML parsing; concept (de)serialisation. |
| `rust/src/okf/scaffold.rs` | Idempotent creation of a new three-layer bundle. |
| `rust/src/rag/fts.rs` | Chunk-level FTS5 index with incremental sync and filters. |
| `rust/src/rag/retrieve.rs` | Budgeted, cited context assembly for agents. |
| `rust/src/watch.rs` | Debounced recursive watching. |
| `rust/src/workspace.rs` | Lifecycle and orchestration — the app core. |
| `rust/src/mcp/` | Tool definitions (`tools.json`), dispatch, and the stdio JSON-RPC loop. |
| `rust/src/rpc.rs` | What the page may ask for. |
| `rust/src/cli/` | The `okf` command line. |
| `src/mainview/ui/keymap.ts` | Editor text transforms as pure functions. |
| `src/mainview/` (rest) | Webview: RPC client, sanitising renderer, UI panels. |

## Retrieval index

```
docs(id, path, title, type, tags, mtime, context)
chunks(chunk_id, doc_id, ord, heading_path, text, char_start)   ← original text
chunks_fts(chunk_id, title_n, heading_n, text_n, context_n)     ← normalised only
```

`chunks` holds readable text; `chunks_fts` holds the bigram-expanded projection
that only SQLite reads. Keeping them apart is what allows snippets to be built
from prose rather than from a stream of bigrams — SQLite's own `snippet()` can
only see the indexed form.

Two query modes share one index. `search` uses **phrase** matching, where a
multi-bigram term must appear contiguously, so `知識ベース` cannot match a page
that merely contains `知識` and `識ベ` in unrelated places. `retrieve` uses
**loose** matching — every token ORed, BM25 ranking — because a question is a
paraphrase, not a term.

`context` is the page's own `description` and tags, indexed with every one of
its chunks (weight 2, between heading and body): a section rarely names the
subject of the page it is in, and the author already wrote that down once.

Loose matching alone would let a passage qualify on one incidental bigram, so
retrieval additionally requires a passage to share *content* tokens with the
query: half of the query's, up to two. Content excludes any bigram with
hiragana in it, which is grammar or the seam between a word and its particle
(はど, てい, 引と): counting those would make a long question look mostly
unmatched against the very page that answers it.

Three things happen on top of BM25, none of which needs a model:

- **Links.** A page's passages are lifted 5% per inbound link, up to eight.
  The bundle supplies the counts; the index only ranks.
- **Phrasings.** `retrieve` accepts other wordings of the question and fuses
  the rankings by reciprocal rank (k = 60). The agent calling it is already a
  model, so it writes the paraphrases; the app does not need one to.
- **Budget.** In characters by default, or in estimated tokens
  (`budget_tokens`), which is the unit a context window is actually spent in.

`rust/src/rag_eval_tests.rs` holds a small wiki and questions with a known
right page, and fails when recall@3 or MRR drops below where the ranking was
last tuned. Change a weight, run it.

## MCP transport

Newline-delimited JSON-RPC 2.0 over stdio — one object per line, never
LSP-style `Content-Length` framing, which no MCP client parses. Notifications
(no `id`) draw no response at all, not even an error. The protocol version is
negotiated against `2025-06-18`, `2025-03-26` and `2024-11-05`.

Diagnostics from the standalone server go to stderr only: stdout carries the
protocol, and one stray log line there corrupts the stream.

## Build

Vite builds the page to `src/mainview/dist`; `cargo build --release` then
compiles `okf` and `okf-mcp`, with the page and the icon inside `okf`
(`rust/src/build.rs`). Bun runs Vite, the page's tests and the release script;
nothing a user runs needs it.

`test/*-answers.test.ts` sends the built programs about 1,900 calls (MCP tools,
commands, page RPC) and compares every answer with the recorded one. The first
recording came from the TypeScript server that was removed in 0.12.0. When an
answer is meant to change, re-record with `--update-snapshots` and read the
difference.

The scaffold templates in `templates/` are compiled in, so they stay browsable Markdown on disk while needing no
runtime asset-path resolution.

`tsconfig.json` covers `src/shared`, scripts and tests with no DOM lib;
`tsconfig.view.json` covers the webview with DOM and no Bun types. Neither side
can accidentally type-check against capabilities it does not have.
