/** Ein Stück eines Wort-Diffs: unverändert, neu oder weggefallen. */
export interface DiffPart {
  kind: 'same' | 'added' | 'removed';
  text: string;
}

/** Ab dieser Größe (Wörter alt × neu) kein Wortvergleich mehr, sondern alt raus, neu rein. */
const MAX_CELLS = 250_000;

/** Wörter und Leerraum als eigene Stücke: So zählt „Preise“ am Satzende gleich „Preise “ davor. */
const tokens = (s: string) => s.match(/\s+|\S+/g) ?? [];

/**
 * Wort-Diff von `before` nach `after` über die längste gemeinsame Teilfolge. Benachbarte Stücke
 * derselben Art werden zusammengefasst.
 */
export function wordDiff(before: string, after: string): DiffPart[] {
  const a = tokens(before);
  const b = tokens(after);
  const out: DiffPart[] = [];
  const push = (kind: DiffPart['kind'], text: string) => {
    const last = out[out.length - 1];
    if (last && last.kind === kind) last.text += text;
    else if (text) out.push({ kind, text });
  };
  if (a.length * b.length > MAX_CELLS) {
    push('removed', before);
    push('added', after);
    return out;
  }
  // lcs[i][j] = Länge der gemeinsamen Teilfolge von a[i..] und b[j..]
  const lcs = Array.from({ length: a.length + 1 }, () => new Uint32Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      lcs[i][j] = a[i] === b[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      push('same', a[i]);
      i++;
      j++;
    } else if (lcs[i + 1][j] >= lcs[i][j + 1]) push('removed', a[i++]);
    else push('added', b[j++]);
  }
  while (i < a.length) push('removed', a[i++]);
  while (j < b.length) push('added', b[j++]);
  return out;
}
