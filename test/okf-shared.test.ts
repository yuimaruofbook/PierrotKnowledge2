import { describe, expect, test } from "bun:test";
import { splitFrontmatter } from "../src/shared/okf/frontmatter";
import { expandWikilinks } from "../src/shared/okf/links";

describe("splitFrontmatter", () => {
  test("splits a normal document", () => {
    const { yaml, body } = splitFrontmatter("---\ntype: Concept\n---\n\n# Title\n");
    expect(yaml).toBe("type: Concept");
    // The body is preserved verbatim, blank line included. Trimming is the
    // parser's job, so a round-trip cannot silently reflow a document.
    expect(body).toBe("\n# Title\n");
  });

  test("returns null yaml when there is no frontmatter", () => {
    expect(splitFrontmatter("# Just a heading").yaml).toBeNull();
  });

  test("tolerates CRLF and reports the line ending", () => {
    const doc = splitFrontmatter("---\r\ntype: Note\r\n---\r\nbody\r\n");
    expect(doc.yaml).toBe("type: Note");
    expect(doc.eol).toBe("\r\n");
  });

  test("tolerates a BOM", () => {
    expect(splitFrontmatter("﻿---\ntype: Note\n---\nbody").yaml).toBe("type: Note");
  });

  test("does not treat a horizontal rule as frontmatter", () => {
    expect(splitFrontmatter("text\n\n---\n\nmore").yaml).toBeNull();
  });
});

describe("wikilink expansion respects code", () => {
  test("expands a real wikilink", () => {
    expect(expandWikilinks("see [[topics/a]]")).toContain("okf-wiki:topics%2Fa");
  });

  test("leaves a wikilink inside inline code alone", () => {
    // Documentation *about* wikilink syntax must render as written.
    const out = expandWikilinks("write `[[hello]]` to link");
    expect(out).toBe("write `[[hello]]` to link");
  });

  test("leaves a wikilink inside a fenced block alone", () => {
    const source = "```\n[[hello]]\n```\n\nreal [[hello]]";
    const out = expandWikilinks(source);
    expect(out).toContain("```\n[[hello]]\n```");
    expect(out).toContain("okf-wiki:hello");
  });

  test("uses the label when one is given", () => {
    expect(expandWikilinks("[[a|表示名]]")).toContain("[表示名](");
  });
});
