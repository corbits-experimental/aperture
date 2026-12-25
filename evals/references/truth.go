// What Go's own type checker links each name to. Arguments: the source root of
// packages, then package paths; prints file, line, column, kind of use, and
// the file and line of the definition, or `-` if it is in none of them.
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
	"strings"
)

func main() {
	root, fset := os.Args[1], token.NewFileSet()
	in := map[string]bool{}
	for _, p := range os.Args[2:] { in[p] = true }
	conf := types.Config{Importer: importer.ForCompiler(fset, "source", nil), Error: func(error) {}}
	for _, path := range os.Args[2:] {
		b, err := build.ImportDir(filepath.Join(root, path), 0)
		if err != nil { continue }
		var files []*ast.File
		for _, n := range b.GoFiles { if f, err := parser.ParseFile(fset, filepath.Join(b.Dir, n), nil, 0); err == nil { files = append(files, f) } }
		info := types.Info{Uses: map[*ast.Ident]types.Object{}, Selections: map[*ast.SelectorExpr]*types.Selection{}}
		conf.Check(path, fset, files, &info)
		calls, member := map[*ast.Ident]bool{}, map[*ast.Ident]bool{}
		for _, f := range files {
			ast.Inspect(f, func(n ast.Node) bool {
				switch x := n.(type) {
				case *ast.CallExpr:
					switch g := ast.Unparen(x.Fun).(type) { case *ast.Ident: calls[g] = true; case *ast.SelectorExpr: calls[g.Sel] = true }
				case *ast.SelectorExpr:
					if info.Selections[x] != nil { member[x.Sel] = true }
				}
				return true
			})
		}
		for id, o := range info.Uses {
				if o == nil { continue }
				if _, ok := o.(*types.Label); ok { continue }
				if _, ok := o.(*types.PkgName); ok { continue }
				if v, ok := o.(*types.Var); ok && !v.IsField() && (o.Pkg() == nil || o.Parent() != o.Pkg().Scope()) { continue }
				if t, ok := o.(*types.TypeName); ok { if _, ok := t.Type().(*types.TypeParam); ok { continue } }
				at, def := fset.Position(id.Pos()), fset.Position(o.Pos())
				kind := "name"
				if member[id] { kind = "field" }
				if calls[id] { kind = "call"; if member[id] { kind = "method" } }
				to := "-\t0"
				if o.Pkg() != nil && in[o.Pkg().Path()] {
					rel, _ := filepath.Rel(root, def.Filename)
					if strings.HasPrefix(rel, "..") { rel, _ = filepath.Rel(filepath.Join(build.Default.GOROOT, "src"), def.Filename) }
					to = fmt.Sprintf("%s\t%d", rel, def.Line)
				}
				rel, _ := filepath.Rel(root, at.Filename)
				fmt.Printf("%s\t%d\t%d\t%s\t%s\n", rel, at.Line, at.Column-1, kind, to)
			}
	}
}
