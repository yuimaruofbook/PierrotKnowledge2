/**
 * YAML frontmatter framing.
 *
 * Splitting and re-joining are kept separate from YAML *parsing* so the webview
 * never has to pull in a YAML library: it only ever needs the body.
 */

const FRONTMATTER_RE = /^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/;

export type Eol = "\n" | "\r\n";

export interface SplitDocument {
  /** Frontmatter source, without the `---` fences. `null` when absent. */
  yaml: string | null;
  /** Document body with the frontmatter block removed. */
  body: string;
  /** Line ending detected in the source, used to round-trip faithfully. */
  eol: Eol;
}

export function detectEol(raw: string): Eol {
  return raw.includes("\r\n") ? "\r\n" : "\n";
}

/**
 * Split a raw file into frontmatter and body.
 *
 * A leading UTF-8 BOM is tolerated: editors add one silently and it would
 * otherwise make the `---` fence unmatchable.
 */
export function splitFrontmatter(raw: string): SplitDocument {
  const eol = detectEol(raw);
  const text = raw.charCodeAt(0) === 0xfeff ? raw.slice(1) : raw;
  const m = text.match(FRONTMATTER_RE);
  if (!m) return { yaml: null, body: text, eol };
  return { yaml: m[1] ?? "", body: text.slice(m[0].length), eol };
}
