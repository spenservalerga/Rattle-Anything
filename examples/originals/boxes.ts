export class Box {
  constructor(public w: number, public h: number) {}

  area(): number {
    return this.w * this.h;
  }

  grow(by: number): void {
    this.w += by;
    this.h += by;
  }

  static square(n: number): number {
    return n * n;
  }
}
