import { HIT_END, HIT_START } from '../api/types';

/** Auszug in Teile zerlegen; `hit` = Suchtreffer (zwischen HIT_START und HIT_END). */
export function splitExcerpt(s: string): { text: string; hit: boolean }[] {
  const out: { text: string; hit: boolean }[] = [];
  let hit = false;
  let buf = '';
  const push = () => {
    if (buf) out.push({ text: buf, hit });
    buf = '';
  };
  for (const ch of s) {
    if (ch === HIT_START || ch === HIT_END) {
      push();
      hit = ch === HIT_START;
    } else buf += ch;
  }
  push();
  return out;
}

export function Excerpt({ text }: { text: string }) {
  return (
    <>
      {splitExcerpt(text).map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : <span key={i}>{p.text}</span>))}
    </>
  );
}
