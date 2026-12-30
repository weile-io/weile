import { createMemoryApi } from '../api/memory';
import { bookmarkBlock, fillLink, pageInfo, sameUrl, siteOf, webUrl } from './webLinks';

describe('Webadressen erkennen', () => {
  it('nur eine ganze http(s)-Adresse, ohne Zugangsdaten', () => {
    expect(webUrl(' https://a.example/x?q=1#t \n')).toBe('https://a.example/x?q=1#t');
    for (const no of ['', 'siehe https://a.example', 'https://a.example https://b.example', 'javascript:alert(1)', 'file:///etc/passwd', 'https://', 'https://ich:geheim@a.example', 'a.example'])
      expect(webUrl(no), no).toBeNull();
  });
  it('ohne https:// nur, wo es angeboten wird', () => {
    expect(webUrl('heise.de/news', true)).toBe('https://heise.de/news');
    expect(webUrl('müller.example', true)).toBe('https://müller.example');
    for (const no of ['wort', 'z.B', '3.11.', 'javascript:alert(1)', 'zwei worte.de']) expect(webUrl(no, true), no).toBeNull();
  });
  it('gleiche Adressen, Name der Seite', () => {
    expect(sameUrl('https://A.example', 'https://a.example/')).toBe(true);
    expect(sameUrl('https://a.example/x', 'https://a.example/y')).toBe(false);
    expect(siteOf('https://www.heise.de/news')).toBe('heise.de');
    expect(siteOf('kaputt')).toBe('kaputt');
  });
});

describe('Titel und Beschreibung einer Seite', () => {
  const head = (inner: string) => `<!doctype html><html><head>${inner}`;
  it('og:title vor <title>, sonst der andere; Zeichen und Leerraum aufgeräumt', () => {
    const html = head('<title>Alt</title><meta property="og:title" content="Tom &amp; Jerry\n  &#8211; Folge&#x202e; 1"><meta name="Description" content=" Katze  und Maus ">');
    expect(pageInfo(html, 'https://a.example/x')).toEqual({ title: 'Tom & Jerry – Folge 1', description: 'Katze und Maus' });
    expect(pageInfo(head('<title>Nur der</title>'), 'https://a.example/x')).toEqual({ title: 'Nur der', description: '' });
  });
  it('ein Titel, der nur den Dienst nennt, zählt nicht, außer auf der Startseite', () => {
    const of = (title: string, url: string) => pageInfo(head(`<title>${title}</title><meta name="description" content="Dienst">`), url);
    for (const [title, url] of [
      ['X', 'https://x.com/a/status/1'],
      ['Amazon.de', 'https://www.amazon.de/dp/1'],
      [' - YouTube', 'https://www.youtube.com/watch?v=1'],
    ])
      expect(of(title, url), title).toEqual({ title: '', description: '' });
    expect(of('X', 'https://x.com/').title).toBe('X');
    expect(of('YouTube Musik im Test', 'https://www.youtube.com/watch?v=1').title).toBe('YouTube Musik im Test');
  });
  it('eine Anmeldeseite, zu der umgeleitet wurde, sagt nichts über die Seite', () => {
    const html = head('<title>Bitte anmelden</title>');
    expect(pageInfo(html, 'https://a.example/login?next=x', 'https://a.example/x').title).toBe('');
    expect(pageInfo(html, 'https://a.example/login', 'https://a.example/login').title).toBe('Bitte anmelden');
  });
  it('kürzt sehr lange Angaben und führt nichts aus', () => {
    const { title, description } = pageInfo(head(`<title>${'ä'.repeat(900)}</title><meta name="description" content="${'b'.repeat(900)}"><script>window.__böse = 1</script>`), 'https://a.example/x');
    expect([[...title].length, description.length]).toEqual([300, 500]);
    expect('__böse' in window).toBe(false);
  });
});

describe('Angaben eintragen', () => {
  const URL = 'https://a.example/x';
  const page = (title: string, about = '') => `<title>${title}</title><meta name="description" content="${about}">`;
  async function world() {
    const api = createMemoryApi();
    const { id: documentId } = await api.createTopic('Europe/Berlin', 'T');
    const block = bookmarkBlock(URL);
    await api.appendBlocks(documentId, [block]);
    return { api, at: { documentId, blockId: block.id, url: URL }, link: async () => (await api.listLinks())[0] };
  }
  it('überschreibt nicht, was inzwischen jemand eingetragen hat, „Neu abrufen“ schon; Tags bleiben', async () => {
    const { api, at, link } = await world();
    let give = (_: string) => {};
    api.pages.set(URL, new Promise((r) => (give = r)));
    const fill = fillLink(api, at);
    await api.editLink(at.documentId, at.blockId, { title: 'Meiner', description: 'Selbst', tags: ['verein'] });
    give(page('Von der Seite'));
    await fill;
    expect(await link()).toMatchObject({ title: 'Meiner', description: 'Selbst' });
    await fillLink(api, at, true);
    expect(await link()).toMatchObject({ title: 'Von der Seite', description: 'Selbst', tags: ['verein'] });
  });
  it('ein gelöschter Link kommt nicht zurück, ein Fehler ändert nichts', async () => {
    const { api, at, link } = await world();
    await fillLink(api, at);
    expect((await link()).title).toBe('');
    api.pages.set(URL, page('Da'));
    const fill = fillLink(api, at);
    await api.deleteLink(at.documentId, at.blockId);
    await fill;
    expect(await link()).toBeUndefined();
  });
});
