import '@testing-library/jest-dom/vitest';

// jsdom kann nicht zeichnen und meldet getContext laut als „nicht implementiert“; der Graph prüft auf null.
if (typeof HTMLCanvasElement !== 'undefined')
  HTMLCanvasElement.prototype.getContext = (() => null) as unknown as HTMLCanvasElement['getContext'];
