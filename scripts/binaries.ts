/**
 * `bun run build:cli` / `build:headless`: put the `okf` and `okf-mcp` binaries
 * into `build/`, through the setup script that owns how that is done (cargo
 * when it is here, else this version's verified release build).
 *
 * The two names stay because updaters up to 0.11 run them after an update.
 */

import { join, resolve } from "path";

const root = resolve(import.meta.dir, "..");

/** Runs with its output on stderr: an MCP host reads the caller's stdout. */
export function installBinaries(): boolean {
  const command =
    process.platform === "win32"
      ? ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(root, "scripts", "setup.ps1"), "-BinariesOnly"]
      : ["bash", join(root, "scripts", "setup.sh"), "--binaries-only"];
  const run = Bun.spawnSync(command, { cwd: root, stdin: "ignore", stdout: 2, stderr: 2 });
  return run.exitCode === 0;
}

if (import.meta.main) process.exit(installBinaries() ? 0 : 1);
