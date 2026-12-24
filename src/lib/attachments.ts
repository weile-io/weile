// Anhänge (F23): Regeln ohne BlockNote-Abhängigkeit (der Editor wird nachgeladen).
import type { AttachmentState } from '../api/types';

/** Präfix der Block-URL für Anhänge (wie `attachments::URL_PREFIX` in Rust). */
export const ATTACHMENT_PREFIX = 'attachment:';

export type FileKind = 'image' | 'video' | 'audio' | 'pdf' | 'textFile' | 'file';

export const TEXT_EXT = new Set([
  'txt', 'log', 'md', 'markdown', 'csv', 'tsv', 'json', 'xml', 'yaml', 'yml', 'toml', 'ini', 'html', 'htm', 'css',
  'js', 'mjs', 'ts', 'tsx', 'jsx', 'rs', 'py', 'java', 'kt', 'go', 'c', 'h', 'cpp', 'hpp', 'sh', 'sql', 'swift', 'rb', 'php',
]);
const IMAGE_EXT = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'heic', 'heif', 'avif', 'bmp']);
const VIDEO_EXT = new Set(['mp4', 'm4v', 'mov', 'webm']);
const AUDIO_EXT = new Set(['mp3', 'm4a', 'wav', 'ogg', 'oga', 'flac', 'aac']);

const ext = (name: string) => (name.includes('.') ? name.split('.').pop()!.toLowerCase() : '');

/** Welcher Block eine Datei darstellt (gleiche Regeln wie `fileBlockAccept` der Blöcke). */
export function fileKind(mime: string, name: string): FileKind {
  const e = ext(name);
  if (mime.startsWith('image/') || IMAGE_EXT.has(e)) return 'image';
  if (mime.startsWith('video/') || VIDEO_EXT.has(e)) return 'video';
  if (mime.startsWith('audio/') || AUDIO_EXT.has(e)) return 'audio';
  if (mime === 'application/pdf' || e === 'pdf') return 'pdf';
  if (mime.startsWith('text/') || mime === 'application/json' || mime === 'application/xml' || TEXT_EXT.has(e)) return 'textFile';
  return 'file';
}

/** Hat ein Drag-Ereignis Dateien dabei (nicht nur Text oder Blöcke)? */
export const hasFiles = (e: { dataTransfer: DataTransfer | null }) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files');

/** Block für einen gespeicherten Anhang. */
export function attachmentBlock(added: { url: string; attachment: { mime: string } }, name: string) {
  return {
    id: globalThis.crypto?.randomUUID?.() ?? `f-${Date.now()}-${Math.random().toString(16).slice(2)}`,
    type: fileKind(added.attachment.mime, name),
    props: { url: added.url, name, caption: '' },
    children: [],
  };
}

export const hashOf = (url: string) => (url.startsWith(ATTACHMENT_PREFIX) ? url.slice(ATTACHMENT_PREFIX.length) : null);


/** Anzeige und Öffnen von Anhängen; setzt jedes Fenster mit `useAttachmentHost` (Desktop: eigenes Protokoll, Browser: Blob). */
export const attachmentHost = {
  /** `attachment:<hash>` → URL zum Anzeigen; andere URLs unverändert. */
  url: (u: string) => u,
  /** Im zugehörigen Programm öffnen. */
  open: async (_hash: string): Promise<void> => {},
  /** Ist die Datei hier? */
  state: (_hash: string): Promise<AttachmentState> => Promise.reject(new Error('attachmentHost')),
  onArrived: (_handler: (hash: string) => void): (() => void) => () => {},
  onSyncChanged: (_handler: () => void): (() => void) => () => {},
};

/** Zeitpunkt aus EXIF (`2024-07-14T18:22:05` = Ortszeit, oder mit Versatz) in ms; `null` bei Unsinn. */
export function parseTakenAt(s: string | null | undefined): number | null {
  if (!s || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}([+-]\d{2}:\d{2})?$/.test(s)) return null;
  const ms = new Date(s).getTime(); // ohne Versatz: Ortszeit (ECMAScript, Datum mit Uhrzeit)
  return Number.isFinite(ms) ? ms : null;
}

/**
 * Ankerzeit einer Notiz aus Dateien: das früheste Datum – je Datei die Aufnahmezeit (EXIF), sonst
 * das Änderungsdatum, sonst `now`.
 */
export function anchorFromFiles(items: { file: { lastModified: number }; takenAt: string | null }[], now: number): number {
  const times = items.map(({ file, takenAt }) => parseTakenAt(takenAt) ?? (file.lastModified > 0 ? file.lastModified : now));
  return times.length ? Math.min(...times) : now;
}
