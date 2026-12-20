export interface Rect {
  w: number;
  h: number;
}

export function grow(r: Rect, by: number): [Rect, number] {
  const out = { w: r.w + by, h: r.h + by };
  return [out, out.w * out.h];
}

export function initial(name: string): string {
  if (name.length === 0) throw new Error("empty");
  return [...name][0].toUpperCase();
}

export function fill(xs: number[], v: number): void {
  for (let i = 0; i < xs.length; i++) xs[i] = v;
}
