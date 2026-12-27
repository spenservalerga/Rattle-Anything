// Byte adapters for the Go standard library. A path may contain invalid UTF-8.
package original

import "path"

func IsAbs(p []byte) bool { return path.IsAbs(string(p)) }
func Split(p []byte) ([]byte, []byte) {
	d, f := path.Split(string(p))
	return []byte(d), []byte(f)
}
func Ext(p []byte) []byte   { return []byte(path.Ext(string(p))) }
func Base(p []byte) []byte  { return []byte(path.Base(string(p))) }
func Clean(p []byte) []byte { return []byte(path.Clean(string(p))) }
func Dir(p []byte) []byte   { return []byte(path.Dir(string(p))) }
func Join(parts [][]byte) []byte {
	names := make([]string, len(parts))
	for i, p := range parts {
		names[i] = string(p)
	}
	return []byte(path.Join(names...))
}

// MatchPath returns (matched, bad pattern). Go exposes one possible error.
func MatchPath(pattern, name []byte) (bool, bool) {
	matched, err := path.Match(string(pattern), string(name))
	return matched, err != nil
}
