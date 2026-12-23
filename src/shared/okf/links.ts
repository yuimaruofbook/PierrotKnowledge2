/**
 * What the page needs to know about links: `[[id]]` and standard Markdown
 * links. The link graph itself is the server's (`rust/src/shared/okf/links.rs`).
 */

const FENCE_OPEN_RE = /^[ \t]*(`{3,}|~{3,})/;
const INLINE_CODE_RE = /(`+)(?:[^`]|(?!\1)`)*\1/g;
const WIKILINK_RE = /\[\[([^\[\]|#]+)(?:#([^\[\]|]*))?(?:\|([^\[\]]*))?\]\]/g;

/**
 * Blank out code spans and fenced blocks, replacing them with spaces so every
 * character offset and line number in the result still lines up with the
 * source. Callers match against the mask and edit the original by offset.
 *
 * Without this, every fenced example containing `[[foo]]` would pollute the
 * link graph — and a rename would rewrite links inside code samples.
 *
 * Scanned line by line rather than with one multiline regex: fences are a
 * line-oriented construct, and a regex spanning them needs a backreference and
 * a lazy body whose behaviour is hard to predict at the edges (a fence opening
 * on the very first line, or never closing at all).
 */
export function maskCode(body: string): string {
  const blank = (s: string) => s.replace(/[^\n]/g, " ");
  const lines = body.split("\n");
  /** The opening fence marker while inside a block, else null. */
  let fence: string | null = null;

  const masked = lines.map((line) => {
    const marker = line.match(FENCE_OPEN_RE)?.[1];

    if (fence === null) {
      if (marker) {
        fence = marker;
        return blank(line);
      }
      return line.replace(INLINE_CODE_RE, blank);
    }

    // A closing fence must use the same character and be at least as long.
    if (marker && marker[0] === fence[0] && marker.length >= fence.length) {
      fence = null;
    }
    return blank(line);
  });

  return masked.join("\n");
}

/** Internal scheme used to smuggle a wikilink target through the parser. */
export const WIKILINK_SCHEME = "okf-wiki:";

/**
 * Rewrite `[[target|label]]` into a Markdown link carrying the raw target.
 *
 * Done before parsing so wikilinks inherit all of Marked's escaping, and so
 * fenced code is handled by the parser rather than by a second regex pass.
 */
export function expandWikilinks(source: string): string {
  // Matches are found against a copy with code blanked out, then applied to the
  // original by offset. Rewriting `[[x]]` inside backticks would leak the
  // internal scheme into documentation that is *about* wikilink syntax.
  const masked = maskCode(source);
  const edits: Array<{ start: number; end: number; text: string }> = [];

  for (const match of masked.matchAll(WIKILINK_RE)) {
    const target = (match[1] ?? "").trim();
    if (!target) continue;
    const label = (match[3] ?? "").trim();
    const text = label || target;
    edits.push({
      start: match.index!,
      end: match.index! + match[0].length,
      text: `[${text}](${WIKILINK_SCHEME}${encodeURIComponent(target)})`,
    });
  }

  let out = source;
  for (const edit of edits.reverse()) {
    out = out.slice(0, edit.start) + edit.text + out.slice(edit.end);
  }
  return out;
}
