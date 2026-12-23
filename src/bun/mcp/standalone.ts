/**
 * Not a server: a forwarder to the Rust one.
 *
 * Until 0.11, connecting an agent on an install without the binary wrote
 * `bun run …/src/bun/mcp/standalone.ts` into that agent's own config. Such an
 * entry outlives the update that removed the TypeScript server, so this path
 * still has to start something. Connecting again replaces the entry; delete
 * this file once installs from before 0.12 no longer matter.
 */

import { existsSync } from "fs";
import { join, resolve } from "path";
import { installBinaries } from "../../../scripts/binaries";

const root = resolve(import.meta.dir, "..", "..", "..");
const binary = join(root, "build", "headless", process.platform === "win32" ? "okf-mcp.exe" : "okf-mcp");

if (!existsSync(binary) && !installBinaries()) {
  console.error(`okf-mcp がありません: ${binary}\nSETUP を実行してください。`);
  process.exit(1);
}
process.exit(await Bun.spawn([binary, ...process.argv.slice(2)], { stdin: "inherit", stdout: "inherit", stderr: "inherit" }).exited);
