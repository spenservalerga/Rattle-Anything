// Package tally is a Go original with structs, a pointer parameter and methods, for
// `rattle-anything bridge tally.go --all`.
package tally

import "errors"

// Point is a labelled point.
type Point struct {
	X, Y int
	Tag  string `json:"tag"`
}

// Tally counts in steps.
type Tally struct {
	Count int64
	Step  int64
}

// Bump adds Step to Count, times times, and returns the new Count.
func (t *Tally) Bump(times int64) int64 {
	t.Count += t.Step * times
	return t.Count
}

// Peek returns Count without changing it.
func (t Tally) Peek() int64 {
	return t.Count
}

// Mid is the point halfway between a and b, with both tags.
func Mid(a, b Point) Point {
	return Point{X: (a.X + b.X) / 2, Y: (a.Y + b.Y) / 2, Tag: a.Tag + b.Tag}
}

// Shift moves p right by dx, which must not be negative.
func Shift(p *Point, dx int) error {
	if dx < 0 {
		return errors.New("negative")
	}
	p.X += dx
	return nil
}
