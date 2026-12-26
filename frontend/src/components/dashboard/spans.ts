/** A state's changes from the start on: `[t, value]`, `undefined` while unknown */
export type Changes<T> = [number, T | undefined][];

/** The mode's spans (unix seconds), split where the compressor stops or starts */
export interface ModeSpan {
  from: number;
  to: number;
  /** `undefined` while unknown */
  code: string | undefined;
  /** A request (not "NoRequest") while the compressor is known to be off */
  off: boolean;
}

function valueAt<T>(changes: Changes<T>, t: number): T | undefined {
  let found: T | undefined;
  for (const [at, value] of changes) {
    if (at > t) break;
    found = value;
  }
  return found;
}

/** The mode's spans up to `to`; adjacent ones that look the same are merged */
export function modeSpans(modes: Changes<string>, compressor: Changes<boolean>, to: number): ModeSpan[] {
  const times = [...new Set([...modes, ...compressor].map(([t]) => t))].filter((t) => t < to).sort((a, b) => a - b);
  const spans: ModeSpan[] = [];
  times.forEach((from, i) => {
    const code = valueAt(modes, from);
    const span = { from, to: times[i + 1] ?? to, code, off: code !== undefined && code !== "NoRequest" && valueAt(compressor, from) === false };
    const last = spans[spans.length - 1];
    if (last && last.code === span.code && last.off === span.off) last.to = span.to;
    else spans.push(span);
  });
  return spans;
}
