// Which methods Go's own type checker lets run where a method of an interface
// is called. Arguments: package paths of the standard library; prints file and
// line of the interface's method, then of the method that can run. Lines that
// begin with `#` name the files that were read.
package main

import (
	"fmt"
	"go/build"
	"go/importer"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
)

func main() {
	fset, src := token.NewFileSet(), filepath.Join(build.Default.GOROOT, "src")
	imp := importer.ForCompiler(fset, "source", nil)
	at := func(o types.Object) string { p := fset.Position(o.Pos()); r, _ := filepath.Rel(src, p.Filename); return fmt.Sprintf("%s\t%d", r, p.Line) }
	in, all := map[string]bool{}, []*types.Named{}
	for _, path := range os.Args[1:] {
		p, err := imp.Import(path)
		if err != nil { continue }
		in[path] = true
		b, _ := build.Import(path, "", 0)
		for _, f := range b.GoFiles { fmt.Printf("#%s/%s\n", path, f) }
		for _, n := range p.Scope().Names() { if t, ok := p.Scope().Lookup(n).(*types.TypeName); ok && !t.IsAlias() { if x, ok := t.Type().(*types.Named); ok && x.TypeParams().Len() == 0 { all = append(all, x) } } }
	}
	for _, i := range all {
		face, ok := i.Underlying().(*types.Interface)
		if !ok || face.NumMethods() == 0 { continue }
		for _, t := range all {
			if types.IsInterface(t) { continue }
			p := types.NewPointer(t)
			if !types.Implements(p, face) { continue }
			for k := 0; k < face.NumMethods(); k++ {
				m := face.Method(k)
				o, _, _ := types.LookupFieldOrMethod(p, true, m.Pkg(), m.Name())
				if o == nil || o.Pkg() == nil || !in[o.Pkg().Path()] || m.Pkg() == nil || !in[m.Pkg().Path()] { continue }
				if f, ok := o.(*types.Func); ok { if s := f.Type().(*types.Signature); s.Recv() != nil && !types.IsInterface(s.Recv().Type()) { fmt.Printf("%s\t%s\n", at(m), at(o)) } }
			}
		}
	}
}
