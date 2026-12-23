/**
 * Test-only filesystem helpers.
 */

import { existsSync } from "fs";
import { rm } from "fs/promises";
import { resolve } from "path";

const exe = process.platform === "win32" ? ".exe" : "";
/** The release binaries under test. A debug build overflows its stack on the deliberately deep inputs. */
export const OKF_BINARY = process.env.OKF_CLI ?? resolve("rust", "target", "release", `okf${exe}`);
export const MCP_BINARY = process.env.OKF_MCP ?? resolve("rust", "target", "release", `okf-mcp${exe}`);

/** Whether a recorded-answer test can run here: the binaries are built, and this is Windows, where they were recorded. */
export function answersReady(what: string): boolean {
  const ready = process.platform === "win32" && existsSync(OKF_BINARY) && existsSync(MCP_BINARY);
  if (!ready) console.log(`  (${what} skipped: needs Windows and the release binaries beside ${OKF_BINARY})`);
  return ready;
}

/** Create a starter bundle, the way setup does. */
export function initBundle(root: string): void {
  const made = Bun.spawnSync([OKF_BINARY, "init-bundle", root], { stdout: "ignore", stderr: "pipe" });
  if (made.exitCode !== 0) throw new Error(`init-bundle failed: ${made.stderr.toString()}`);
}

/**
 * Remove a temporary directory, retrying briefly.
 *
 * On Windows a file can stay locked for a moment after the owning handle is
 * released — by the OS itself, an indexer, or antivirus. Retrying keeps that
 * from being reported as a test failure, while still surfacing a directory
 * that is genuinely still held open.
 */
export async function removeTempDir(path: string, attempts = 10): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt++) {
    try {
      await rm(path, { recursive: true, force: true });
      return;
    } catch (error) {
      if (attempt === attempts - 1) throw error;
      await Bun.sleep(20 * (attempt + 1));
    }
  }
}

/** Keep a long answer's opening and the hash of all of it: a change still shows, without megabytes of record. */
export function brief(text: string, limit = 4_000): string {
  if (text.length <= limit) return text;
  return `${text.slice(0, limit)}\n… ${text.length} characters, sha256 ${new Bun.CryptoHasher("sha256").update(text).digest("hex")}`;
}
