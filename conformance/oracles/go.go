// What Go's own type checker says about the cases: go run go.go PROJECT, a
// module of which every folder is a case.
package main

import (
	"encoding/json"
	"fmt"
	"go/ast"
	"go/importer"
	"go/parser"
	"go/token"
	"go/types"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

type listed struct {
	ImportPath, Dir, Export, ForTest, Name                    string
	Standard                                                  bool
	GoFiles, CgoFiles, TestGoFiles, XTestGoFiles              []string
	Imports, TestImports, XTestImports                        []string
}

var fset = token.NewFileSet()
var root string
var failed bool

func rel(p string) string { r, _ := filepath.Rel(root, p); return r }

func main() {
	root = os.Args[1]
	os.Unsetenv("GOFLAGS")
	for _, m := range modules() {
		read(m, nil)
		// Files for another system, or behind a tag, are read as that asks.
		if some := conditional(m); len(some) > 0 {
			for _, os := range []string{"linux", "windows"} { read(m, append([]string{"GOOS=" + os}, some...)) }
			read(m, append([]string{"GOFLAGS=-tags=special"}, some...))
		}
	}
	// What other modules can use is asked of a program that only knows the rules.
	c := exec.Command("go", "run", os.Args[2], root); c.Stderr = os.Stderr
	b, err := c.Output(); if err != nil { failed = true }
	for _, l := range strings.Split(strings.TrimSpace(string(b)), "\n") { if v := strings.Split(l, "\t"); len(v) == 3 { put(v[0], "public", v[0]+":"+v[1]+":"+v[2], v[2], "yes") } }
	d, _ := os.ReadDir(root)
	for _, e := range d { if e.IsDir() { put(e.Name(), "offers", e.Name(), "-", "all") } }
	if failed { os.Exit(1) }
}

// The folders with a go.work, or else a go.mod.
func modules() []string {
	var work, mod []string
	filepath.Walk(root, func(p string, i os.FileInfo, err error) error {
		if filepath.Base(p) == "go.work" { work = append(work, filepath.Dir(p)) }
		if filepath.Base(p) == "go.mod" { mod = append(mod, filepath.Dir(p)) }
		return nil
	})
	for _, m := range mod {
		in := false
		for _, w := range work { if _, err := os.Stat(filepath.Join(w, "go.work")); err == nil { in = in || strings.HasPrefix(m, w) } }
		if !in { work = append(work, m) }
	}
	return work
}

// Folders with files that are only read under a condition.
func conditional(dir string) (out []string) {
	seen := map[string]bool{}
	filepath.Walk(dir, func(p string, i os.FileInfo, err error) error {
		if !strings.HasSuffix(p, ".go") { return nil }
		b, _ := os.ReadFile(p)
		d, _ := filepath.Rel(dir, filepath.Dir(p))
		if !seen[d] && (strings.Contains(string(b), "//go:build") || strings.Contains(p, "_windows.") || strings.Contains(p, "_linux.")) { seen[d] = true; out = append(out, "./"+d) }
		return nil
	})
	return
}

// With `under`, a variable of the environment and the folders to read.
func read(dir string, under []string) {
	pkgs, order := map[string]*listed{}, []*listed{}
	args := []string{"list", "-export", "-json", "-deps", "-test"}
	if _, err := os.Stat(filepath.Join(dir, "go.work")); err == nil {
		b, _ := exec.Command("sh", "-c", "cd '"+dir+"' && go list -m -f '{{.Path}}/...'").Output()
		args = append(args, strings.Fields(string(b))...)
	} else if under != nil { args = append(args, under[1:]...) } else { args = append(args, "./...") }
	c := exec.Command("go", args...)
	if under != nil { c.Env = append(os.Environ(), under[0]) }
	c.Dir, c.Stderr = dir, os.Stderr
	b, err := c.Output()
	if err != nil { failed = true }
	for d := json.NewDecoder(strings.NewReader(string(b))); ; {
		p := &listed{}
		if d.Decode(p) == io.EOF { break }
		if p.ForTest != "" || strings.HasSuffix(p.ImportPath, ".test") { continue }
		pkgs[p.ImportPath] = p; order = append(order, p)
	}
	std := importer.ForCompiler(fset, "gc", func(path string) (io.ReadCloser, error) { return os.Open(pkgs[path].Export) })
	done := map[string]*types.Package{}
	var imp imports = func(path string) (*types.Package, error) { if p := done[path]; p != nil { return p, nil }; return std.Import(path) }
	var named []*types.Named
	where := map[string]string{}
	for _, p := range order { if !p.Standard { where[p.ImportPath] = p.Dir } }
	one := func(path string, names []string, dir string) *types.Package {
		var files []*ast.File
		for _, n := range names { f, err := parser.ParseFile(fset, filepath.Join(dir, n), nil, 0); if err != nil { fmt.Fprintln(os.Stderr, err); failed = true }; files = append(files, f) }
		info := &types.Info{Uses: map[*ast.Ident]types.Object{}, Defs: map[*ast.Ident]types.Object{}, Implicits: map[ast.Node]types.Object{}}
		conf := types.Config{Importer: imp, Error: func(err error) { fmt.Fprintln(os.Stderr, err); failed = true }}
		pkg, _ := conf.Check(path, fset, files, info)
		for _, f := range files { say(f, info, where) }
		for _, o := range info.Defs { if t, ok := o.(*types.TypeName); ok && !t.IsAlias() { if n, ok := t.Type().(*types.Named); ok { named = append(named, n) } } }
		return pkg
	}
	for _, p := range order { if !p.Standard { done[p.ImportPath] = one(p.ImportPath, p.GoFiles, p.Dir) } }
	for _, p := range order {
		if p.Standard { continue }
		if len(p.TestGoFiles) > 0 { say2 := append(append([]string{}, p.GoFiles...), p.TestGoFiles...); one(p.ImportPath, say2, p.Dir) }
		if len(p.XTestGoFiles) > 0 { one(p.ImportPath+"_test", p.XTestGoFiles, p.Dir) }
	}
	for _, p := range order {
		if p.Standard { continue }
		for i, names := range [][]string{p.GoFiles, p.TestGoFiles, p.XTestGoFiles} {
			for _, n := range names { r := rel(filepath.Join(p.Dir, n)); put(r, "test", r, "-", []string{"no", "yes", "yes"}[i]) }
		}
	}
	runs(named)
}

type imports func(string) (*types.Package, error)
func (f imports) Import(p string) (*types.Package, error) { return f(p) }

// The definitions around each place of a file, for facts `in`.
type span struct { from, to token.Pos; line string }
func around(f *ast.File, file string) func(token.Pos, *ast.Ident) []string {
	var all []span
	members := map[*ast.Ident]bool{}
	put := func(n ast.Node, name *ast.Ident, fn string) { all = append(all, span{n.Pos(), n.End(), fmt.Sprintf("%s%s:%d", fn, file, fset.Position(name.Pos()).Line)}) }
	ast.Inspect(f, func(n ast.Node) bool {
		switch x := n.(type) {
		case *ast.FuncDecl: put(x, x.Name, "fn="); if x.Recv != nil { members[x.Name] = true }
		case *ast.TypeSpec: put(x, x.Name, "")
		case *ast.InterfaceType: for _, l := range x.Methods.List { for _, i := range l.Names { members[i] = true } }
		case *ast.StructType: for _, l := range x.Fields.List { for _, i := range l.Names { members[i] = true } }
		}
		return true
	})
	return func(p token.Pos, id *ast.Ident) []string {
		var out []string
		for _, s := range all { if s.from <= p && p < s.to { out = append(out, s.line) } }
		if members[id] { out = append(out, "member") }
		return out
	}
}

var printed = map[string]bool{}
func put(file, facet, place, name string, answers ...string) {
	sort.Strings(answers)
	l := strings.Join([]string{strings.SplitN(file, "/", 2)[0], facet, place, name, strings.Join(answers, " ")}, "\t")
	if !printed[l] { printed[l] = true; fmt.Println(l) }
}
func at(o types.Object) string {
	p := fset.Position(o.Pos())
	if o.Pkg() == nil || !strings.HasPrefix(p.Filename, root+"/") { return "outside" }
	return fmt.Sprintf("%s:%d", rel(p.Filename), p.Line)
}
func local(o types.Object) bool {
	switch v := o.(type) {
	case *types.Var: return !v.IsField() && (o.Pkg() == nil || o.Parent() != o.Pkg().Scope())
	case *types.TypeName: _, ok := v.Type().(*types.TypeParam); return ok
	case *types.Const, *types.Label: return o.Pkg() != nil && o.Parent() != o.Pkg().Scope()
	}
	return false
}
func family(o types.Object) string {
	switch v := o.(type) {
	case *types.Func: return "function"
	case *types.Const: return "variable"
	case *types.Var: if v.IsField() { return "field" }; return "variable"
	case *types.TypeName:
		if v.IsAlias() { return "type_alias" }
		switch v.Type().Underlying().(type) { case *types.Struct: return "class"; case *types.Interface: return "interface" }
		return "type_alias"
	}
	return "?"
}

func say(f *ast.File, info *types.Info, where map[string]string) {
	file := rel(fset.Position(f.Pos()).Filename)
	for _, i := range f.Imports {
		path := strings.Trim(i.Path.Value, "\"")
		to := "outside"
		if d, ok := where[path]; ok { to = rel(d) + "/" }
		put(file, "import", fmt.Sprintf("%s:%d", file, fset.Position(i.Path.Pos()).Line), path, to)
	}
	in := around(f, file)
	for id := range info.Uses { if p := fset.Position(id.Pos()); p.Filename == filepath.Join(root, file) { put(file, "in", fmt.Sprintf("%s:%d:%d", file, p.Line, p.Column-1), id.Name, in(id.Pos(), id)...) } }
	for id := range info.Defs { if p := fset.Position(id.Pos()); p.Filename == filepath.Join(root, file) { put(file, "in", fmt.Sprintf("%s:%d:%s", file, p.Line, id.Name), id.Name, in(id.Pos(), id)...) } }
	calls := map[*ast.Ident]bool{}
	ast.Inspect(f, func(n ast.Node) bool {
		if x, ok := n.(*ast.CallExpr); ok {
			fun := ast.Unparen(x.Fun)
			if y, ok := fun.(*ast.IndexExpr); ok { fun = y.X } else if y, ok := fun.(*ast.IndexListExpr); ok { fun = y.X }
			switch g := fun.(type) { case *ast.Ident: calls[g] = true; case *ast.SelectorExpr: calls[g.Sel] = true }
		}
		return true
	})
	// A variable that is given a function by name stands for it.
	stands := map[types.Object]types.Object{}
	ast.Inspect(f, func(n ast.Node) bool {
		if a, ok := n.(*ast.AssignStmt); ok && a.Tok == token.DEFINE && len(a.Lhs) == len(a.Rhs) {
			for i, l := range a.Lhs {
				var id *ast.Ident
				switch x := ast.Unparen(a.Rhs[i]).(type) { case *ast.Ident: id = x; case *ast.SelectorExpr: id = x.Sel }
				if v, ok := l.(*ast.Ident); ok && id != nil { if g, ok := info.Uses[id].(*types.Func); ok { stands[info.Defs[v]] = g } }
			}
		}
		return true
	})
	for id, o := range info.Uses {
		if fset.Position(id.Pos()).Filename != filepath.Join(root, file) { continue }
		if g, ok := o.(*types.PkgName); ok {
			// A package is all of its files, from where they name it.
			var all []string
			if d, ok := where[g.Imported().Path()]; ok {
				names, _ := filepath.Glob(filepath.Join(d, "*.go"))
				for _, n := range names { b, _ := os.ReadFile(n); for i, l := range strings.Split(string(b), "\n") { if strings.HasPrefix(l, "package ") { all = append(all, fmt.Sprintf("maybe=%s:%d", rel(n), i+1)); break } } }
			} else { all = []string{"outside"} }
			p := fset.Position(id.Pos())
			put(file, "use", fmt.Sprintf("%s:%d:%d", file, p.Line, p.Column-1), id.Name, all...)
			continue
		}
		if _, ok := o.(*types.Builtin); ok { continue }
		if o == types.Universe.Lookup(id.Name) { continue }
		p := fset.Position(id.Pos())
		facet, to := "use", at(origin(o))
		if _, ok := o.(*types.Func); ok && calls[id] { facet = "call" }
		if local(o) { to = "local=" + to }
		if g := stands[o]; g != nil { put(file, facet, fmt.Sprintf("%s:%d:%d", file, p.Line, p.Column-1), id.Name, to, at(origin(g))); continue }
		put(file, facet, fmt.Sprintf("%s:%d:%d", file, p.Line, p.Column-1), id.Name, to)
	}
	// A type as it is written: `type a b` is no struct, whatever `b` is. And
	// a type in a struct without a name is a field with that type's name.
	written := map[*ast.Ident]string{}
	ast.Inspect(f, func(n ast.Node) bool {
		switch x := n.(type) {
		case *ast.TypeSpec: switch x.Type.(type) { case *ast.StructType: written[x.Name] = "class"; case *ast.InterfaceType: written[x.Name] = "interface"; default: written[x.Name] = "type_alias" }
		case *ast.StructType:
			for _, l := range x.Fields.List {
				if len(l.Names) > 0 { continue }
				t := l.Type
				for { if s, ok := t.(*ast.StarExpr); ok { t = s.X; continue }; if i, ok := t.(*ast.IndexExpr); ok { t = i.X; continue }; break }
				id, ok := t.(*ast.Ident)
				if s, sel := t.(*ast.SelectorExpr); sel { id, ok = s.Sel, true }
				if ok { put(file, "def", fmt.Sprintf("%s:%d:%s", file, fset.Position(id.Pos()).Line, id.Name), id.Name, "field") }
			}
		}
		return true
	})
	for id, o := range info.Defs {
		if _, ok := o.(*types.PkgName); ok { continue }
		if o != nil && id.Name == "_" && o.Parent() == nil && fset.Position(id.Pos()).Filename == filepath.Join(root, file) { put(file, "def", fmt.Sprintf("%s:%d:_", file, fset.Position(id.Pos()).Line), "_", "maybe="+family(o)) }
		// A new variable is no use of what had the name before.
		if o != nil && local(o) && id.Name != "_" && fset.Position(id.Pos()).Filename == filepath.Join(root, file) { p := fset.Position(id.Pos()); put(file, "use", fmt.Sprintf("%s:%d:%d", file, p.Line, p.Column-1), id.Name, "local="+at(o)) }
		if o == nil || local(o) || fset.Position(id.Pos()).Filename != filepath.Join(root, file) { continue }
		if v, ok := o.(*types.Var); ok && v.Embedded() { continue }
		place := fmt.Sprintf("%s:%d:%s", file, fset.Position(id.Pos()).Line, id.Name)
		kind := family(o)
		if written[id] != "" && kind != "type_alias" { kind = written[id] }
		put(file, "def", place, id.Name, kind)
		if o.Parent() == o.Pkg().Scope() { yes := "no"; if o.Exported() { yes = "yes" }; put(file, "export", place, id.Name, yes) }
	}
}
func origin(o types.Object) types.Object {
	switch v := o.(type) { case *types.Func: return v.Origin(); case *types.Var: return v.Origin() }
	return o
}

func runs(all []*types.Named) {
	// Which interfaces of its case a type fits, also by what it embeds.
	for _, t := range all {
		if types.IsInterface(t) || t.TypeParams().Len() > 0 || at(t.Obj()) == "outside" || t.Obj().Parent() != t.Obj().Pkg().Scope() { continue }
		here := at(t.Obj()); var l []string
		for _, i := range all {
			face, ok := i.Underlying().(*types.Interface)
			if !ok || i.TypeParams().Len() > 0 || face.NumMethods() == 0 || !face.IsMethodSet() || at(i.Obj()) == "outside" || strings.SplitN(at(i.Obj()), "/", 2)[0] != strings.SplitN(here, "/", 2)[0] { continue }
			if types.Implements(types.NewPointer(t), face) { l = append(l, at(i.Obj())) }
		}
		if len(l) > 0 { put(here, "implements", here+":"+t.Obj().Name(), t.Obj().Name(), l...) }
	}
	got := map[string]map[string]bool{}
	name := map[string]string{}
	for _, i := range all {
		face, ok := i.Underlying().(*types.Interface)
		if !ok || i.TypeParams().Len() > 0 { continue }
		for _, t := range all {
			if types.IsInterface(t) || t.TypeParams().Len() > 0 { continue }
			p := types.NewPointer(t)
			if !types.Implements(p, face) { continue }
			for k := 0; k < face.NumMethods(); k++ {
				m := face.Method(k)
				o, _, _ := types.LookupFieldOrMethod(p, true, m.Pkg(), m.Name())
				f, ok := o.(*types.Func)
				if !ok || types.IsInterface(f.Type().(*types.Signature).Recv().Type()) { continue }
				a, b := at(m), at(f.Origin())
				if a == "outside" || b == "outside" || strings.SplitN(a, "/", 2)[0] != strings.SplitN(b, "/", 2)[0] { continue }
				if got[a] == nil { got[a] = map[string]bool{} }
				got[a][b] = true; name[a] = m.Name()
			}
		}
	}
	for a, bs := range got { var l []string; for b := range bs { l = append(l, b) }; put(a, "runs", a, name[a], l...) }
}
