// What Go lets other modules use: truth_surface.go ROOT. Prints what
// truth_surface.py does, for each exported name outside `internal`.
package main

import (
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

func base(e ast.Expr) string {
	switch x := e.(type) {
	case *ast.StarExpr:
		return base(x.X)
	case *ast.IndexExpr:
		return base(x.X)
	case *ast.IndexListExpr:
		return base(x.X)
	case *ast.SelectorExpr:
		return x.Sel.Name
	case *ast.Ident:
		return x.Name
	}
	return ""
}

func main() {
	root := os.Args[1]
	set := token.NewFileSet()
	say := func(p token.Pos, name string) {
		if at := set.Position(p); ast.IsExported(name) {
			r, _ := filepath.Rel(root, at.Filename)
			fmt.Printf("%s\t%d\t%s\n", r, at.Line, name)
		}
	}
	filepath.WalkDir(root, func(p string, d fs.DirEntry, _ error) error {
		if d.IsDir() {
			if n := d.Name(); p != root && (n == "internal" || n == "testdata" || n == "vendor" || strings.HasPrefix(n, "_") || strings.HasPrefix(n, ".")) {
				return filepath.SkipDir
			}
			return nil
		}
		if !strings.HasSuffix(p, ".go") || strings.HasSuffix(p, "_test.go") {
			return nil
		}
		f, err := parser.ParseFile(set, p, nil, 0)
		if err != nil || f.Name.Name == "main" {
			return nil
		}
		for _, d := range f.Decls {
			switch d := d.(type) {
			case *ast.FuncDecl:
				if d.Recv == nil || ast.IsExported(base(d.Recv.List[0].Type)) {
					say(d.Name.Pos(), d.Name.Name)
				}
			case *ast.GenDecl:
				for _, s := range d.Specs {
					switch s := s.(type) {
					case *ast.ValueSpec:
						for _, n := range s.Names {
							say(n.Pos(), n.Name)
						}
					case *ast.TypeSpec:
						say(s.Name.Pos(), s.Name.Name)
						if !ast.IsExported(s.Name.Name) {
							continue
						}
						var l *ast.FieldList
						switch t := s.Type.(type) {
						case *ast.StructType:
							l = t.Fields
						case *ast.InterfaceType:
							l = t.Methods
						}
						if l == nil {
							continue
						}
						for _, m := range l.List {
							for _, n := range m.Names {
								say(n.Pos(), n.Name)
							}
							if len(m.Names) == 0 {
								if _, ok := s.Type.(*ast.StructType); ok {
									say(m.Pos(), base(m.Type))
								}
							}
						}
					}
				}
			}
		}
		return nil
	})
}
