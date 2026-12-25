
type raInteger interface {
	~int | ~int8 | ~int16 | ~int32 | ~int64 | ~uint | ~uint8 | ~uint16 | ~uint32 | ~uint64 | ~uintptr
}

var raNotes []string
var raSeen = map[string]bool{}
var raLock sync.Mutex

// How often each block of the original ran. The rewriter numbers them.
var raHits [1 << 16]uint32

func raHit(n int) {
	atomic.AddUint32(&raHits[n], 1)
}

func raStart() {
	for i := range raHits {
		raHits[i] = 0
	}
}

func raWent() {
	var b strings.Builder
	b.WriteString("reach|")
	for i := range raHits {
		if n := atomic.LoadUint32(&raHits[i]); n > 0 {
			fmt.Fprintf(&b, "%x:%x ", i, n)
		}
	}
	raNotes = append(raNotes, b.String())
}

// Notes what a place did to a number, once for each case. An unsigned one that wraps around, or a
// conversion that cuts a number off, may well be meant.
func raNote(kind, at, format string, args ...any) {
	raLock.Lock()
	defer raLock.Unlock()
	if raSeen[kind+at] {
		return
	}
	raSeen[kind+at] = true
	raNotes = append(raNotes, kind+"|"+at+"|"+fmt.Sprintf(format, args...))
}

func raOp[T raInteger](x T, op string, y any, z T, at string) {
	kind := "wrap"
	if T(0)-1 > 0 {
		kind = "unsigned"
	}
	raNote(kind, at, "%d %s %d gives %d as %T", x, op, y, z, z)
}

func raAdd[T raInteger](x, y T, at string) T {
	z := x + y
	if (y > 0 && z < x) || (y < 0 && z > x) {
		raOp(x, "+", y, z, at)
	}
	return z
}

func raSub[T raInteger](x, y T, at string) T {
	z := x - y
	if (y > 0 && z > x) || (y < 0 && z < x) {
		raOp(x, "-", y, z, at)
	}
	return z
}

func raMul[T raInteger](x, y T, at string) T {
	z := x * y
	if x != 0 && (z/x != y || (x < 0 && x+1 == 0 && y < 0 && z == y)) {
		raOp(x, "*", y, z, at)
	}
	return z
}

func raQuo[T raInteger](x, y T, at string) T {
	z := x / y
	if x < 0 && y < 0 && z < 0 {
		raOp(x, "/", y, z, at)
	}
	return z
}

func raShl[T, S raInteger](x T, y S, at string) T {
	z := x << y
	if z>>y != x {
		raNote("cut", at, "%d << %d gives %d as %T", x, y, z, z)
	}
	return z
}

func raNeg[T raInteger](x T, at string) T {
	z := -x
	if x < 0 && z < 0 {
		raNote("wrap", at, "-(%d) gives %d as %T", x, z, z)
	}
	return z
}

func raConv[T, S raInteger](x S, at string) T {
	z := T(x)
	if S(z) != x || (z < 0) != (x < 0) {
		raNote("cut", at, "%d as %T is %d", x, z, z)
	}
	return z
}

func raTrunc[T raInteger, F ~float32 | ~float64](x F, at string) T {
	z := T(x)
	if d := float64(x) - float64(z); !(d > -1 && d < 1) {
		raNote("wrap", at, "%v as %T is %d", x, z, z)
	}
	return z
}

// The original's line that a panic came from.
func raPlace() {
	pcs := make([]uintptr, 64)
	frames := runtime.CallersFrames(pcs[:runtime.Callers(2, pcs)])
	for {
		f, more := frames.Next()
		harness := strings.HasSuffix(f.File, "/harness_main.go") || strings.HasSuffix(f.File, "/rattle_anything_harness.go") ||
			strings.HasSuffix(f.File, "/overlay/harness.go")
		if !harness && !strings.HasPrefix(f.Function, "runtime.") && f.File != "" {
			raNotes = append(raNotes, fmt.Sprintf("at|%s:%d|", f.File, f.Line))
			return
		}
		if !more {
			return
		}
	}
}
