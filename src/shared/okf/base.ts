/**
 * What a base view looks like to the page: `.base` files are run by the server
 * (`rust/src/shared/okf/base.rs`), which sends rows, groups and summaries.
 */

export function isBasePath(path: string): boolean {
  return path.toLowerCase().endsWith(".base");
}

export interface BaseColumn {
  id: string;
  name: string;
}
export interface BaseResultRow {
  path: string;
  cells: unknown[];
}
export interface BaseSummary {
  column: string;
  summary: string;
  value: unknown;
}
export interface BaseGroup {
  key: unknown;
  label: string;
  /** Every row of the group, whether or not the row cap let them all be listed. */
  count: number;
  /** Set when the row cap cut this group's `rows` short of `count`. */
  truncated?: true;
  rows: BaseResultRow[];
  summaries: BaseSummary[];
}
export interface BaseResult {
  view: string;
  type: string;
  columns: BaseColumn[];
  /** Rows that matched the filters, before any limit. */
  total: number;
  shown: number;
  rows?: BaseResultRow[];
  groups?: BaseGroup[];
  summaries: BaseSummary[];
  warnings?: string[];
}

/** What the interface asks for: the views on offer, and the one that ran (or why it did not). */
export interface BaseViewResponse {
  views: Array<{ name: string; type: string }>;
  result?: BaseResult;
  error?: string;
}
