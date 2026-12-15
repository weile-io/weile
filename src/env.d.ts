/** Versionsnummer aus package.json, eingesetzt von Vite (`define` in vite.config.ts). */
declare const __APP_VERSION__: string;

/** Dateiinhalt als Text (Vite-Suffix `?raw`). */
declare module '*?raw' {
  const content: string;
  export default content;
}
