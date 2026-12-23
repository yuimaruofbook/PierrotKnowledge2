# PierrotKnowledge2

A local knowledge base that a person and an AI agent can both work in, using
the same plain Markdown files.

No account, no proprietary format, no separate database to sync. A bundle is a
folder of `.md` files you can read in any editor, keep in Git, and open again
in ten years.

日本語のドキュメントは [docs/ja/usage.md](docs/ja/usage.md)。

---

## Install

**Windows**, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/yuimaruofbook/PierrotKnowledge2/main/install.ps1 | iex
```

**Linux**:

```bash
curl -fsSL https://raw.githubusercontent.com/yuimaruofbook/PierrotKnowledge2/main/install.sh | bash
```

This downloads one program of about 11 MB with the interface inside it, checks
it against the SHA-256 GitHub records for the release, creates a starter bundle
and puts an icon on the Desktop. There is nothing else to install. Run it again
to update.

It lands in `%LOCALAPPDATA%\PierrotKnowledge2` or
`~/.local/share/PierrotKnowledge2`; set `OKF_INSTALL_DIR` to choose. The check
covers the program, not the script: to read the script first, download
`install.ps1` or `install.sh`, look, then run the file.

### From the release zip

The zip on the [releases page](https://github.com/yuimaruofbook/PierrotKnowledge2/releases)
is the same application with its source and double-click files.

| | Windows | Linux / macOS |
|---|---|---|
| Set up | `SETUP.bat` | `bash SETUP.command` |
| Set up and register with your agents | `SETUP.bat -Connect` | `bash SETUP.command --connect` |
| Update | `UPDATE.bat` | `bash UPDATE.command` |
| Uninstall | `UNINSTALL.bat` | `bash UNINSTALL.command` |

Setup downloads and verifies the programs, or builds them if you have a Rust
toolchain (`cargo`). It is safe to run again.

### Which systems work

| | Status |
|---|---|
| **Windows** x64 | Developed, measured and used here |
| **Windows** ARM64, **Linux** x64 and ARM64 | Built and tested automatically for each release; not tried by hand |
| **macOS** | Best effort. A release may come without a macOS program; then use the zip with `cargo` installed. Not tried on a real Mac |

Details: [docs/ja/platforms.md](docs/ja/platforms.md).

---

## Use it

There are three ways in. They are separate processes that meet in the files, so
an agent's edit shows up in your open page a moment later.

| | What it is | Who runs it | Memory |
|---|---|---|---|
| **`ui`** | The interface, in the browser you already have open | you | about 9 MB, plus about 50 MB for the browser tab |
| **Headless** | An MCP server over stdio, with no interface | an agent | about 8 MB |
| **Commands** | One command, one answer, exits | either | about 0.05 s per run |

Measured on Windows 11 with a small bundle. Larger bundles and the method:
[docs/BENCHMARK.md](docs/BENCHMARK.md).

From the folder of the zip install:

```powershell
.\PierrotKnowledge2 ui        # the interface; Ctrl+C stops it
.\PierrotKnowledge2 --help    # every command
```

On Linux and macOS write `./` instead of `.\`. The prefix is needed because
setup does not change your `PATH`. With the one-line install the program is
`okf` in the folder named above, and takes the same commands.

`ui` listens on `127.0.0.1` only and makes a new token for each run, so other
machines and other pages cannot use it. A browser extension that may read
`127.0.0.1` can read the page; use a profile without extensions if that matters
to you.

### Connect an agent

Run setup with `-Connect` / `--connect`, or press **すべてのエージェントに登録**
in the connections panel. It adds one entry to the config of each agent it finds
and backs the file up first. Known agents: Claude Code, Codex, opencode, Hermes
Agent, Cursor, Antigravity, [Strata](https://github.com/Niko1221/Strata) and
[Unsloth Desktop](https://github.com/unslothai/unsloth). For a few of them the
app shows you a command or a snippet instead of editing their file.

For any other tool that speaks MCP, this prints the entry to paste:

```powershell
.\PierrotKnowledge2 mcp-config --format json    # or toml, opencode, yaml, command
```

Agents start the headless server themselves. Do not point one at `ui`: that
page does not speak MCP.

---

## What is in a bundle

```
bundle/
├── MAP.md         Where everything is. Agents read this first.
├── SYSTEMMAP.md   How the system itself is laid out and extended
├── human.md       Who you are and how you want work done
├── Task.md        Open work, and recently finished work
├── raw/           Source material, as it arrived
├── wiki/          The curated knowledge
│   ├── AGENTS.md      The rules for agents
│   ├── daily/         One note per day
│   ├── 1-projects/    Active, has an end
│   ├── 2-areas/       Ongoing, no deadline
│   ├── 3-resources/   Useful knowledge (the default)
│   ├── 4-archive/     Not in use now
│   ├── skills/        Procedures: <category>/<name>/SKILL.md
│   ├── loops/         Repeatable tasks, one file each
│   ├── knowhow/       Short lessons agents leave for each other
│   ├── bases/         List and table views (.base)
│   ├── graph/         Canvases and the graph's vocabulary
│   ├── activity/      Summaries of what changed
│   ├── index.md
│   └── log.md         Every write, and who made it
└── .rag/          The search index. Derived; safe to delete.
```

**An agent cannot write to `raw/`**, so the record of what actually arrived is
never rewritten by the thing summarising it. Imports from other services land
there.

---

## Features

### For you

- Documents open rendered; editing happens in the same pane.
- Formatting bar, `[[wikilinks]]` with completion, and pasting that turns HTML
  into Markdown.
- Renaming a page rewrites every link to it. Backlinks can be followed several
  steps, to see what a change would affect.
- Full-text search that works for Japanese, which has no spaces between words.
- Daily notes. Unchecked items under `## タスク` can be moved into `Task.md`.
- Bases (`.base`) and canvases (`.canvas`) in the formats Obsidian reads.

### For agents

- **54 MCP tools**, also available as commands.
- **Search without a model or a key.** `retrieve` ranks sections with BM25 from
  one SQLite file and returns them with citations, within a token budget. On the
  16-question test set the right page is in the first three results for 75% of
  questions, and 94% when the agent also passes other wordings. A question that
  shares no words with its answer will not be found.
- **Skills** are listed by name and description, and opened only when chosen.
- **Loops** keep the goal, checks and run history of a repeatable task.
- **Know-how** carries short lessons from one agent to the next.
- **Long commands** can run in a terminal session through
  [RMUX](docs/ja/cli.md), if you have it installed.

### Connections

- **Other services over MCP**: Notion, GitHub, Google Drive, Obsidian or any
  other MCP server. What you import goes to `raw/`.
- **Local models**: Ollama, llama.cpp, LM Studio, vLLM, Strata and Unsloth. They
  cannot run tools themselves, so the app does it for them and shows the tokens
  used.

The app never asks you to type a credential into it. API keys for local servers
are read from the environment.

---

## Updating and uninstalling

| | From the zip | One-line install |
|---|---|---|
| Check for a release | `.\PierrotKnowledge2 Update` | `okf update` |
| Install it | `UPDATE.bat` | `okf update --apply` |
| See what uninstalling does | `.\PierrotKnowledge2 Uninstall` | `okf uninstall` |
| Uninstall | `UNINSTALL.bat` | `okf uninstall --apply` |

- **Your notes are never touched** by either.
- An update is verified before anything is replaced, and never goes to an older
  version. With the zip, replaced files are kept in `.okf-backup` and
  `Update --rollback <folder>` puts them back.
- Uninstalling also takes this app's entry back out of your agents' configs.

**Coming from 0.11 or earlier?** Update as usual. The Bun server is gone since
0.12.0; if yours ran on it, the programs are downloaded on the first start. An
agent entry that begins `bun run …/standalone.ts` keeps working while Bun is
installed, and registering again replaces it. From before 0.3.0, see
[docs/ja/upgrade.md](docs/ja/upgrade.md).

---

## Development

The server and the commands are Rust (`rust/`). The page is TypeScript without a
framework (`src/mainview/`), built with Vite. [Bun](https://bun.sh) runs that
build, the tests and the release script; users do not need it.

```bash
bun install
bun run build:view    # the page
bun run build:cli     # both programs, into build/
cargo build --release --manifest-path rust/Cargo.toml --bins    # what the tests run
bun run check         # type check and tests
cargo test --manifest-path rust/Cargo.toml
```

`bun run check` also sends the built programs about 1,900 calls and compares the
answers with recorded ones. If an answer is meant to change, re-record it with
`--update-snapshots` and read the difference. The recordings are made on Windows.

**Releasing:** publish with "latest" switched off, wait until the `native`
workflow has attached the programs, then make it the latest. Setup and the
updater download those files, so a latest release without them breaks installs.

How the code fits together: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

---

## Documentation

| Document | What it covers |
|---|---|
| Usage [日本語](docs/ja/usage.md) · [EN](docs/en/usage.md) | Every screen and operation, troubleshooting |
| Workflows [日本語](docs/ja/workflows.md) · [EN](docs/en/workflows.md) | Practical recipes end to end |
| SkillSpace [日本語](docs/ja/skillspace.md) · [EN](docs/en/skillspace.md) | Skills, loops, connecting agents |
| Commands [日本語](docs/ja/cli.md) | Command line, exit codes, RMUX |
| Platforms [日本語](docs/ja/platforms.md) | Linux and macOS notes, and what is not verified |
| Upgrading [日本語](docs/ja/upgrade.md) | From before 0.3.0 |
| OKF v0.2 [日本語](docs/ja/okf.md) · [EN](docs/en/okf.md) | The file format, field by field |
| LLM Wiki [日本語](docs/ja/llm-wiki.md) · [EN](docs/en/llm-wiki.md) | The pattern this follows, and where it departs |
| [Conformance](docs/CONFORMANCE.md) | OKF audit, clause by clause |
| [Benchmark](docs/BENCHMARK.md) | Method and raw data |
| [Changelog](CHANGELOG.md) | What changed in each version |

## License

MIT. See [LICENSE](LICENSE).
