/**
 * `turndown-plugin-gfm` ships no types. It is a Turndown plugin: a function
 * given the service, so this is the whole surface we use.
 */
declare module "turndown-plugin-gfm" {
  import type TurndownService from "turndown";
  type Plugin = (service: TurndownService) => void;
  export const gfm: Plugin;
  export const tables: Plugin;
  export const strikethrough: Plugin;
  export const taskListItems: Plugin;
}
