import { describe, expect, it } from 'vitest';
import { anchorFromFiles, attachmentBlock, fileKind, hasFiles, parseTakenAt } from './attachments';

describe('fileKind', () => {
  it('wählt den Block nach Typ, sonst nach Endung', () => {
    expect(fileKind('image/jpeg', 'a.jpg')).toBe('image');
    expect(fileKind('', 'IMG_1234.HEIC')).toBe('image');
    expect(fileKind('video/quicktime', 'clip.mov')).toBe('video');
    expect(fileKind('', 'sprachnotiz.m4a')).toBe('audio');
    expect(fileKind('application/pdf', 'x')).toBe('pdf');
    expect(fileKind('', 'Rechnung.PDF')).toBe('pdf');
    expect(fileKind('text/plain', 'notiz')).toBe('textFile');
    expect(fileKind('', 'main.rs')).toBe('textFile');
    expect(fileKind('application/json', 'a.json')).toBe('textFile');
    expect(fileKind('application/zip', 'archiv.zip')).toBe('file');
    expect(fileKind('', 'ohne-endung')).toBe('file');
  });
});

describe('Aufnahmezeit und Ankerzeit', () => {
  it('liest EXIF-Zeit als Ortszeit oder mit Versatz', () => {
    expect(parseTakenAt('2024-07-14T18:22:05')).toBe(new Date(2024, 6, 14, 18, 22, 5).getTime());
    expect(parseTakenAt('2024-07-14T18:22:05+02:00')).toBe(Date.UTC(2024, 6, 14, 16, 22, 5));
    expect(parseTakenAt('14.07.2024')).toBeNull();
    expect(parseTakenAt(null)).toBeNull();
  });

  it('nimmt das früheste Datum: Aufnahme vor Änderungsdatum, sonst jetzt', () => {
    const now = Date.UTC(2026, 11, 13);
    const july = new Date(2024, 6, 14, 18, 22, 5).getTime();
    expect(
      anchorFromFiles(
        [
          { file: { lastModified: Date.UTC(2025, 0, 1) }, takenAt: '2024-07-14T18:22:05' },
          { file: { lastModified: Date.UTC(2024, 8, 1) }, takenAt: null },
        ],
        now,
      ),
    ).toBe(july);
    expect(anchorFromFiles([{ file: { lastModified: 0 }, takenAt: null }], now)).toBe(now);
    expect(anchorFromFiles([], now)).toBe(now);
  });
});

describe('Blöcke', () => {
  it('erzeugt den passenden Block mit URL und Namen', () => {
    const b = attachmentBlock({ url: 'attachment:abc', attachment: { mime: 'application/pdf' } }, 'Vertrag.pdf');
    expect(b).toMatchObject({ type: 'pdf', props: { url: 'attachment:abc', name: 'Vertrag.pdf', caption: '' }, children: [] });
    expect(b.id).toBeTruthy();
  });

  it('erkennt Dateien beim Ziehen', () => {
    expect(hasFiles({ dataTransfer: { types: ['Files'] } as unknown as DataTransfer })).toBe(true);
    expect(hasFiles({ dataTransfer: { types: ['text/plain'] } as unknown as DataTransfer })).toBe(false);
    expect(hasFiles({ dataTransfer: null })).toBe(false);
  });
});
