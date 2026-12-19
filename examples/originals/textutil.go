// Package textutil has helpers in the shape Go code often has.
package textutil

import (
	"errors"
	"strconv"
	"strings"
)

// Clamp limits x to [lo, hi].
func Clamp(x, lo, hi int) int {
	if x < lo {
		return lo
	}
	if x > hi {
		return hi
	}
	return x
}

// ParsePort reads a TCP port number.
func ParsePort(s string) (int, error) {
	n, err := strconv.Atoi(strings.TrimSpace(s))
	if err != nil {
		return 0, errors.New("not a number")
	}
	if n < 1 || n > 65535 {
		return 0, errors.New("out of range")
	}
	return n, nil
}

// FirstRune is the first character of s; it panics on an empty string.
func FirstRune(s string) rune {
	return []rune(s)[0]
}

// MinMax returns the smallest and largest of xs, and false when xs is empty.
func MinMax(xs []int64) (int64, int64, bool) {
	if len(xs) == 0 {
		return 0, 0, false
	}
	lo, hi := xs[0], xs[0]
	for _, x := range xs[1:] {
		if x < lo {
			lo = x
		}
		if x > hi {
			hi = x
		}
	}
	return lo, hi, true
}
