/**
 * What the page itself says, in Japanese. Everything a tool or the server
 * says comes from `rust/src/shared/messages.rs`.
 */

export const messages = {
  binaryNotice: "このファイルはテキストではないため表示できません。",
  binaryHint: ".rag/ の索引ファイルなどはアプリが管理します。編集の必要はありません。",
  binaryFile: (type: string | null) => type ?? "テキストではないファイル",
  fileSize: (bytes: number) => {
    if (bytes < 1024) return bytes + " バイト";
    if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
    return (bytes / 1024 / 1024).toFixed(2) + " MB";
  },
  capturedFiles: (paths: string[]) =>
    paths.length === 1
      ? `raw/ に取り込みました: ${paths[0]}`
      : `${paths.length} 件を raw/ に取り込みました`,
  captureTooLarge: (name: string, limit: number) =>
    `${name} は大きすぎます（上限 ${Math.round(limit / (1024 * 1024))} MB）`,
  captureNotText: (name: string) =>
    `${name} はテキストではないため取り込めません（raw/ に直接置いてください）`,
  captureNothing: "取り込めるテキストファイルがありませんでした",
  pastedAsMarkdown:
    "書式を Markdown に変換して貼り付けました（Ctrl+Shift+V で書式なし / Ctrl+Alt+V で HTML のまま）",
  pastedAsHtml: "HTML のまま貼り付けました（Ctrl+Shift+V で書式なし）",
  promoted: (from: string, to: string) => `${from} を ${to} に引き上げました`,
  promotedCopy: (from: string, to: string) =>
    `${from} を ${to} に複製しました（原本は raw/ に残しています）`,
  nonConceptFile: "予約ファイル / 概念以外",
  unresolvedLinks: (count: number) => `未解決リンク ${count}`,
} as const;
