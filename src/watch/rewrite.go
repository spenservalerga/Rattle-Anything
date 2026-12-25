// Written by rattle-anything, and run by `rattle-anything bugs`.
//
// Go wraps integers around without a word. This rewrites a copy of an original's files so that each
// integer operation that can lose something goes through a function that notes it (runtime.go) and
// gives the same result. It works on the text, so every line keeps its number.
//
//	go run rewrite.go DIR NAME FILE [NAME FILE]...
//
// Each FILE is rewritten in place. NAME is the original's path, for notes; DIR is its package's folder.
//
// Each piece of code without a branch also counts how often it runs. The file `blocks`, beside where this is
// run, lists them: the number, the first and the last line, and the file and the function.
package main

import (
	"fmt"
	"go/ast"
	"go/build"
	"go/importer"
	"go/parser"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
	"sort"
	"strings"
)

// An edit of the text at one offset: what ends there, what takes the place of an operator, and what
// starts there.
type edit struct {
	ends, starts []string
	instead      string
	skip         int
}

type file struct {
	name, path string
	src        []byte
	tree       *ast.File
	edits      map[int]*edit
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}

// Every block so far.
var blocks []string

const mostBlocks = 1 << 16

func main() {
	dir, args := os.Args[1], os.Args[2:]
	fset := token.NewFileSet()
	var files []*file
	var trees []*ast.File
	for i := 0; i+1 < len(args); i += 2 {
		f := &file{name: args[i], path: args[i+1], edits: map[int]*edit{}}
		if ok, err := build.Default.MatchFile(filepath.Dir(f.name), filepath.Base(f.name)); err == nil && !ok {
			continue
		}
		var err error
		if f.src, err = os.ReadFile(f.path); err != nil {
			fail(err)
		}
		if f.tree, err = parser.ParseFile(fset, f.name, f.src, parser.ParseComments); err != nil {
			fail(err)
		}
		files = append(files, f)
		trees = append(trees, f.tree)
	}
	// What a package outside the standard library exports may stay unknown. Then the operations on it
	// are left as they are.
	info := &types.Info{Types: map[ast.Expr]types.TypeAndValue{}}
	conf := types.Config{Importer: importer.ForCompiler(fset, "source", nil), Error: func(error) {}, FakeImportC: true}
	list, err := filepath.Abs("blocks")
	if err != nil {
		fail(err)
	}
	if err := os.Chdir(dir); err != nil {
		fail(err)
	}
	conf.Check("original", fset, trees, info)
	for _, f := range files {
		rewrite(fset, info, f)
	}
	if err := os.WriteFile(list, []byte(strings.Join(blocks, "")), 0o644); err != nil {
		fail(err)
	}
}

// An integer type that isn't a type parameter: whether it is one, and whether it is signed.
func integer(t types.Type) (ok, signed bool) {
	if t == nil {
		return false, false
	}
	if _, param := t.(*types.TypeParam); param {
		return false, false
	}
	b, basic := t.Underlying().(*types.Basic)
	if !basic || b.Info()&types.IsInteger == 0 || b.Info()&types.IsUntyped != 0 {
		return false, false
	}
	return true, b.Info()&types.IsUnsigned == 0
}

// The last line of a statement that belongs to what comes before it, and whether what follows it may not run
// each time that it does.
func straight(s ast.Stmt, line func(token.Pos) int) (int, bool) {
	switch s := s.(type) {
	case *ast.IfStmt:
		return line(s.Body.Lbrace), true
	case *ast.ForStmt:
		return line(s.Body.Lbrace), true
	case *ast.RangeStmt:
		return line(s.Body.Lbrace), true
	case *ast.SwitchStmt:
		return line(s.Body.Lbrace), true
	case *ast.TypeSwitchStmt:
		return line(s.Body.Lbrace), true
	case *ast.SelectStmt:
		return line(s.Body.Lbrace), true
	case *ast.LabeledStmt:
		last, _ := straight(s.Stmt, line)
		return last, true
	case *ast.BlockStmt:
		return line(s.Lbrace), true
	}
	last := line(s.End())
	// The body of a function that is written out here runs once it is called, if ever.
	ast.Inspect(s, func(n ast.Node) bool {
		if f, ok := n.(*ast.FuncLit); ok && line(f.Body.Lbrace) < last {
			last = line(f.Body.Lbrace)
		}
		return true
	})
	return last, false
}

func rewrite(fset *token.FileSet, info *types.Info, f *file) {
	at := func(p token.Pos) *edit {
		o := fset.Position(p).Offset
		if f.edits[o] == nil {
			f.edits[o] = &edit{}
		}
		return f.edits[o]
	}
	place := func(p token.Pos) string {
		return fmt.Sprintf("%q", fmt.Sprintf("%s:%d", f.name, fset.Position(p).Line))
	}
	text := func(e ast.Node) string {
		return string(f.src[fset.Position(e.Pos()).Offset:fset.Position(e.End()).Offset])
	}
	// The value isn't known when compiling, and its type is.
	typed := func(e ast.Expr) bool {
		tv, ok := info.Types[e]
		if !ok || tv.Type == nil {
			return false
		}
		if tv.Value != nil {
			return true
		}
		ok, _ = integer(tv.Type)
		return ok
	}
	names := map[token.Token]string{
		token.ADD: "raAdd", token.SUB: "raSub", token.MUL: "raMul", token.QUO: "raQuo", token.SHL: "raShl",
		token.ADD_ASSIGN: "raAdd", token.SUB_ASSIGN: "raSub", token.MUL_ASSIGN: "raMul", token.QUO_ASSIGN: "raQuo",
		token.SHL_ASSIGN: "raShl",
	}
	// The function for an operation on such a type, if one can lose something.
	named := func(op token.Token, t types.Type) string {
		ok, signed := integer(t)
		name := names[op]
		if !ok || !signed && (name == "raQuo" || name == "raShl") {
			return ""
		}
		return name
	}
	plain := func(e ast.Expr) bool {
		ok := true
		ast.Inspect(e, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.CallExpr, *ast.FuncLit:
				ok = false
			case *ast.UnaryExpr:
				ok = ok && n.Op != token.ARROW
			}
			return ok
		})
		return ok
	}
	cases := map[*ast.BlockStmt]bool{}
	function := ""
	line := func(p token.Pos) int { return fset.Position(p).Line }
	// Counts each run of statements that no branch parts.
	count := func(list []ast.Stmt) {
		for i := 0; i < len(list); {
			first, last := list[i], line(list[i].Pos())
			for branch := false; i < len(list) && !branch; i++ {
				last, branch = straight(list[i], line)
			}
			if len(blocks) == mostBlocks {
				return
			}
			at(first.Pos()).starts = append(at(first.Pos()).starts, fmt.Sprintf("raHit(%d); ", len(blocks)))
			blocks = append(blocks, fmt.Sprintf("%d %d %d %s|%s\n", len(blocks), line(first.Pos()), last, f.name, function))
		}
	}
	ast.Inspect(f.tree, func(n ast.Node) bool {
		switch n := n.(type) {
		case *ast.FuncDecl:
			function = n.Name.Name
			if n.Recv != nil && len(n.Recv.List) > 0 {
				function = text(n.Recv.List[0].Type) + "." + function
			}
			function = strings.Join(strings.Fields(function), "")
		case *ast.SwitchStmt, *ast.TypeSwitchStmt, *ast.SelectStmt:
			// Their bodies hold cases, not statements.
			var body *ast.BlockStmt
			switch n := n.(type) {
			case *ast.SwitchStmt:
				body = n.Body
			case *ast.TypeSwitchStmt:
				body = n.Body
			case *ast.SelectStmt:
				body = n.Body
			}
			cases[body] = true
		case *ast.BlockStmt:
			if !cases[n] {
				count(n.List)
			}
		case *ast.CaseClause:
			count(n.Body)
		case *ast.CommClause:
			count(n.Body)
		case *ast.BinaryExpr:
			tv := info.Types[n]
			name := named(n.Op, tv.Type)
			if tv.Value != nil || name == "" || !typed(n.X) || !typed(n.Y) {
				return true
			}
			if name == "raShl" && info.Types[n.X].Value != nil {
				return true
			}
			at(n.Pos()).starts = append(at(n.Pos()).starts, name+"(")
			op := at(n.OpPos)
			op.instead, op.skip = ",", len(n.Op.String())
			at(n.End()).ends = append(at(n.End()).ends, ", "+place(n.OpPos)+")")
		case *ast.UnaryExpr:
			tv := info.Types[n]
			if ok, signed := integer(tv.Type); n.Op == token.SUB && ok && signed && tv.Value == nil {
				op := at(n.OpPos)
				op.instead, op.skip = "raNeg(", 1
				at(n.End()).ends = append(at(n.End()).ends, ", "+place(n.OpPos)+")")
			}
		case *ast.AssignStmt:
			if name := names[n.Tok]; name != "" && n.Tok != token.DEFINE && len(n.Lhs) == 1 && plain(n.Lhs[0]) {
				if name = named(n.Tok, info.Types[n.Lhs[0]].Type); name != "" && typed(n.Rhs[0]) {
					op := at(n.TokPos)
					op.instead, op.skip = "= "+name+"("+text(n.Lhs[0])+",", len(n.Tok.String())
					at(n.End()).ends = append(at(n.End()).ends, ", "+place(n.TokPos)+")")
				}
			}
		case *ast.IncDecStmt:
			if ok, _ := integer(info.Types[n.X].Type); ok && plain(n.X) {
				name := "raAdd"
				if n.Tok == token.DEC {
					name = "raSub"
				}
				op := at(n.TokPos)
				op.instead, op.skip = " = "+name+"("+text(n.X)+", 1, "+place(n.TokPos)+")", 2
			}
		case *ast.CallExpr:
			to := info.Types[n.Fun]
			if !to.IsType() || len(n.Args) != 1 || info.Types[n].Value != nil {
				return true
			}
			from := info.Types[n.Args[0]]
			into, _ := integer(to.Type)
			name := ""
			if ok, _ := integer(from.Type); into && ok {
				name = "raConv"
			} else if b, ok := from.Type.(*types.Basic); into && ok && b.Info()&types.IsFloat != 0 && b.Info()&types.IsUntyped == 0 {
				name = "raTrunc"
			}
			if name == "" || from.Value != nil {
				return true
			}
			at(n.Pos()).starts = append(at(n.Pos()).starts, name+"[")
			at(n.Lparen).ends = append(at(n.Lparen).ends, "]")
			at(n.Args[0].End()).ends = append(at(n.Args[0].End()).ends, ", "+place(n.Pos()))
		}
		return true
	})
	var offsets []int
	for o := range f.edits {
		offsets = append(offsets, o)
	}
	sort.Ints(offsets)
	var out strings.Builder
	done := 0
	for _, o := range offsets {
		e := f.edits[o]
		out.Write(f.src[done:o])
		// The outer expression was seen first: it starts first and ends last.
		for i := len(e.ends) - 1; i >= 0; i-- {
			out.WriteString(e.ends[i])
		}
		for _, s := range e.starts {
			out.WriteString(s)
		}
		out.WriteString(e.instead)
		done = o + e.skip
	}
	out.Write(f.src[done:])
	if err := os.WriteFile(f.path, []byte(out.String()), 0o644); err != nil {
		fail(err)
	}
}
