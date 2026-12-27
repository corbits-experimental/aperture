// What Go's own type checker knows of a project: facts.go ROOT. Prints JSON:
// `defs` [file, line, end, name, kind, exported, test, built here], `calls` and `uses`
// [def, def] by their place in `defs`, or [-1, def, file] outside of all, `dispatch` the calls that an interface
// lets happen, `unknown` the names of members that it cannot tell, `implements` [type, interface], `imports` [file, directory].
// What is imported from outside need not be there. ROOT is only read.
package main

import (
	"encoding/json"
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

var (
	root, mod string
	fset      = token.NewFileSet()
	std       = importer.ForCompiler(fset, "source", nil)
	done      = map[string]*types.Package{}
	files     = map[string][]*ast.File{}
	infos     []*types.Info
	checked   [][]*ast.File
)

type world struct{}

func (world) Import(p string) (*types.Package, error) {
	if q, ok := done[p]; ok && q != nil {
		return q, nil
	}
	if p == mod || strings.HasPrefix(p, mod+"/") {
		return check(p, files[strings.TrimPrefix(strings.TrimPrefix(p, mod), "/")], true), nil
	}
	if q, err := std.Import(p); err == nil {
		done[p] = q
		return q, nil
	}
	q := types.NewPackage(p, filepath.Base(p))
	q.MarkComplete()
	return q, nil
}

func isTest(f *ast.File) bool { return strings.HasSuffix(fset.Position(f.Pos()).Filename, "_test.go") }

func check(p string, all []*ast.File, keep bool) *types.Package {
	var fs []*ast.File
	for _, f := range all {
		if !keep || !isTest(f) {
			fs = append(fs, f)
		}
	}
	info := &types.Info{Defs: map[*ast.Ident]types.Object{}, Uses: map[*ast.Ident]types.Object{}, Selections: map[*ast.SelectorExpr]*types.Selection{}}
	c := types.Config{Importer: world{}, Error: func(error) {}, FakeImportC: true}
	q, _ := c.Check(p, fset, fs, info)
	infos, checked = append(infos, info), append(checked, fs)
	if keep {
		done[p] = q
	}
	return q
}

// Something of `t` comes from a package that is not here: it would fit all.
func unknown(t types.Type, depth int) bool {
	switch x := types.Unalias(t).(type) {
	case *types.Basic:
		return x.Kind() == types.Invalid
	case *types.Pointer:
		return unknown(x.Elem(), depth)
	case *types.Slice:
		return unknown(x.Elem(), depth)
	case *types.Map:
		return unknown(x.Key(), depth) || unknown(x.Elem(), depth)
	case *types.Chan:
		return unknown(x.Elem(), depth)
	case *types.Signature:
		for _, v := range []*types.Tuple{x.Params(), x.Results()} {
			for i := 0; i < v.Len(); i++ {
				if unknown(v.At(i).Type(), depth) {
					return true
				}
			}
		}
	case *types.Named:
		if depth > 0 {
			return embeds(x, depth-1)
		}
	}
	return false
}

func embeds(t *types.Named, depth int) bool {
	switch x := t.Underlying().(type) {
	case *types.Basic:
		return x.Kind() == types.Invalid
	case *types.Struct:
		for i := 0; i < x.NumFields(); i++ {
			if x.Field(i).Embedded() && unknown(x.Field(i).Type(), 9) {
				return true
			}
		}
	}
	return false
}

type def struct {
	file      string
	line, end int
	name      string
	kind      string
	exported  bool
	test      bool
	here      bool
}

func rel(p token.Pos) (string, int) {
	at := fset.Position(p)
	r, err := filepath.Rel(root, at.Filename)
	if err != nil || strings.HasPrefix(r, "..") {
		return "", 0
	}
	return r, at.Line
}

// Belongs to the build for this machine.
func built(file string) bool {
	ok, _ := build.Default.MatchFile(filepath.Join(root, filepath.Dir(file)), filepath.Base(file))
	return ok
}

func main() {
	root, _ = filepath.Abs(os.Args[1])
	m, _ := os.ReadFile(filepath.Join(root, "go.mod"))
	for _, l := range strings.Split(string(m), "\n") {
		if strings.HasPrefix(l, "module ") {
			mod = strings.TrimSpace(l[7:])
		}
	}
	var imports [][2]string
	filepath.Walk(root, func(p string, i os.FileInfo, err error) error {
		if err != nil {
			return nil
		}
		if i.IsDir() {
			if n := i.Name(); p != root && (strings.HasPrefix(n, ".") || n == "testdata" || n == "vendor" || n == "node_modules") {
				return filepath.SkipDir
			}
			return nil
		}
		if !strings.HasSuffix(p, ".go") {
			return nil
		}
		if f, _ := parser.ParseFile(fset, p, nil, parser.SkipObjectResolution); f != nil {
			d, _ := filepath.Rel(root, filepath.Dir(p))
			if d == "." {
				d = ""
			}
			files[d] = append(files[d], f)
			r, _ := filepath.Rel(root, p)
			for _, i := range f.Imports {
				if q := strings.Trim(i.Path.Value, `"`); q == mod || strings.HasPrefix(q, mod+"/") {
					imports = append(imports, [2]string{r, strings.TrimPrefix(strings.TrimPrefix(q, mod), "/")})
				}
			}
		}
		return nil
	})
	var dirs []string
	for d := range files {
		dirs = append(dirs, d)
	}
	sort.Strings(dirs)
	for _, d := range dirs {
		p := strings.TrimSuffix(mod+"/"+d, "/")
		names, tests := map[string][]*ast.File{}, false
		for _, f := range files[d] {
			names[f.Name.Name] = append(names[f.Name.Name], f)
			tests = tests || isTest(f)
		}
		world{}.Import(p)
		if tests || len(names) > 1 {
			for _, fs := range names {
				check(p, fs, false)
			}
		}
	}
	at, defs := map[[2]any]int{}, []def{}
	var bodies []*ast.FuncDecl
	for _, d := range dirs {
		for _, f := range files[d] {
			for _, x := range f.Decls {
				switch x := x.(type) {
				case *ast.FuncDecl:
					r, l := rel(x.Name.Pos())
					n, k := x.Name.Name, "function"
					if x.Recv != nil && len(x.Recv.List) > 0 {
						t := x.Recv.List[0].Type
						for {
							if s, ok := t.(*ast.StarExpr); ok {
								t = s.X
							} else if s, ok := t.(*ast.IndexExpr); ok {
								t = s.X
							} else if s, ok := t.(*ast.IndexListExpr); ok {
								t = s.X
							} else {
								break
							}
						}
						if i, ok := t.(*ast.Ident); ok {
							n, k = i.Name+"."+n, "method"
						}
					}
					at[[2]any{r, l}] = len(defs)
					defs = append(defs, def{r, l, fset.Position(x.End()).Line, n, k, x.Name.IsExported(), isTest(f), built(r)})
					bodies = append(bodies, x)
				case *ast.GenDecl:
					for _, s := range x.Specs {
						if t, ok := s.(*ast.TypeSpec); ok {
							r, l := rel(t.Name.Pos())
							k := "type"
							if i, ok := t.Type.(*ast.InterfaceType); ok {
								k = "interface"
								for _, m := range i.Methods.List {
									for _, n := range m.Names {
										r, l := rel(n.Pos())
										at[[2]any{r, l}] = len(defs)
										defs = append(defs, def{r, l, l, t.Name.Name + "." + n.Name, "signature", n.IsExported(), isTest(f), built(r)})
										bodies = append(bodies, nil)
									}
								}
							}
							at[[2]any{r, l}] = len(defs)
							defs = append(defs, def{r, l, fset.Position(t.End()).Line, t.Name.Name, k, t.Name.IsExported(), isTest(f), built(r)})
							bodies = append(bodies, nil)
						}
					}
				}
			}
		}
	}
	find := func(p token.Pos) int {
		if !p.IsValid() {
			return -1
		}
		r, l := rel(p)
		if i, ok := at[[2]any{r, l}]; ok {
			return i
		}
		return -1
	}
	calls, uses := map[[2]int]bool{}, map[[2]int]bool{}
	// Members of a value whose type comes from a package that is not here, by
	// name: what they are is not known.
	unknowns := map[string]bool{}
	loose := map[[2]any]bool{}
	for i, info := range infos {
		for _, f := range checked[i] {
			for _, d := range f.Decls {
				from := -1
				if x, ok := d.(*ast.FuncDecl); ok {
					from = find(x.Name.Pos())
				}
				called := map[*ast.Ident]bool{}
				ast.Inspect(d, func(n ast.Node) bool {
					if c, ok := n.(*ast.CallExpr); ok {
						f := ast.Unparen(c.Fun)
						if x, ok := f.(*ast.IndexExpr); ok {
							f = x.X
						}
						if x, ok := f.(*ast.IndexListExpr); ok {
							f = x.X
						}
						switch x := f.(type) {
						case *ast.Ident:
							called[x] = true
						case *ast.SelectorExpr:
							called[x.Sel] = true
						}
					}
					if x, ok := n.(*ast.SelectorExpr); ok && info.Uses[x.Sel] == nil {
						q, ok := x.X.(*ast.Ident)
						if ok {
							_, ok = info.Uses[q].(*types.PkgName)
						}
						if !ok {
							unknowns[x.Sel.Name] = true
						}
					}
					if x, ok := n.(*ast.Ident); ok {
						if o := info.Uses[x]; o != nil {
							if _, ok := o.(*types.Var); ok {
								return true
							}
							if to := find(o.Pos()); to >= 0 {
								if from < 0 {
									// Used where the file itself runs.
									r, _ := rel(f.Pos())
									loose[[2]any{to, r}] = true
									return true
								}
								uses[[2]int{from, to}] = true
								if called[x] && defs[to].kind != "type" && defs[to].kind != "interface" {
									calls[[2]int{from, to}] = true
								}
							}
						}
					}
					return true
				})
			}
		}
	}
	// What fits which interface, by the packages as others import them.
	type named struct {
		i int
		t *types.Named
	}
	var ts, is []named
	seen := map[int]bool{}
	for _, d := range dirs {
		q := done[strings.TrimSuffix(mod+"/"+d, "/")]
		if q == nil {
			continue
		}
		for _, n := range q.Scope().Names() {
			o, ok := q.Scope().Lookup(n).(*types.TypeName)
			if !ok || o.IsAlias() {
				continue
			}
			t, ok := o.Type().(*types.Named)
			i := find(o.Pos())
			if !ok || i < 0 || seen[i] || t.TypeParams().Len() > 0 {
				continue
			}
			seen[i] = true
			if x, ok := t.Underlying().(*types.Interface); ok {
				odd := x.NumMethods() == 0 || !x.IsMethodSet()
				for k := 0; !odd && k < x.NumMethods(); k++ {
					odd = unknown(x.Method(k).Type(), 0)
				}
				if !odd {
					is = append(is, named{i, t})
				}
			} else {
				ts = append(ts, named{i, t})
			}
		}
	}
	implements, dispatch := [][2]int{}, [][2]int{}
	for _, i := range is {
		x := i.t.Underlying().(*types.Interface)
		for _, t := range ts {
			p := types.NewPointer(t.t)
			if !types.Implements(p, x) {
				continue
			}
			// What a package gives that is not here would fit everything, so
			// count only what has each method from the project itself.
			own := true
			for k := 0; k < x.NumMethods(); k++ {
				o, _, _ := types.LookupFieldOrMethod(p, true, x.Method(k).Pkg(), x.Method(k).Name())
				if f, ok := o.(*types.Func); !ok {
					own = false
				} else if at, _ := rel(f.Pos()); at == "" {
					own = false
				}
			}
			if own {
				implements = append(implements, [2]int{t.i, i.i})
			} else if embeds(t.t, 9) {
				continue
			}
			for k := 0; k < x.NumMethods(); k++ {
				o, _, _ := types.LookupFieldOrMethod(p, true, x.Method(k).Pkg(), x.Method(k).Name())
				if a, b := find(x.Method(k).Pos()), -1; o != nil && a >= 0 {
					if b = find(o.Pos()); b >= 0 {
						dispatch = append(dispatch, [2]int{a, b})
					}
				}
			}
		}
	}
	list := func(m map[[2]int]bool) [][2]int {
		out := [][2]int{}
		for k := range m {
			out = append(out, k)
		}
		sort.Slice(out, func(a, b int) bool { return out[a][0] < out[b][0] || out[a][0] == out[b][0] && out[a][1] < out[b][1] })
		return out
	}
	names := []string{}
	for n := range unknowns {
		names = append(names, n)
	}
	sort.Strings(names)
	all := [][]any{}
	for _, u := range list(uses) {
		all = append(all, []any{u[0], u[1]})
	}
	for u := range loose {
		all = append(all, []any{-1, u[0], u[1]})
	}
	rows := [][]any{}
	for _, d := range defs {
		rows = append(rows, []any{d.file, d.line, d.end, d.name, d.kind, d.exported, d.test, d.here})
	}
	json.NewEncoder(os.Stdout).Encode(map[string]any{"defs": rows, "calls": list(calls), "uses": all, "dispatch": dispatch, "unknown": names, "implements": implements, "imports": imports})
}
