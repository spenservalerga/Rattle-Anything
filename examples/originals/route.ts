export type Dir = "up" | "down" | "up-left";

export enum Speed {
  Slow,
  Fast = 10,
}

export function turn(d: Dir, s: Speed): [Dir, number] {
  if (d === "up") return ["down", s];
  if (d === "down") return ["up-left", s * 2];
  return ["up", 0];
}
