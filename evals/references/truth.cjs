// What the TypeScript compiler links each name to. Arguments: the folder of
// `typescript`, the project, then folders in it. Prints the same as truth.go.
const [, , tsdir, root, ...dirs] = process.argv
const ts = require(tsdir), path = require('path'), fs = require('fs')
const files = [], names = {}
const walk = d => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { if (['node_modules', 'dist', '.aperture', '.git'].includes(e.name)) continue; const p = path.join(d, e.name); if (e.isDirectory()) walk(p); else if (/\.(ts|tsx|js|jsx|mts|mjs)$/.test(e.name) && !e.name.endsWith('.d.ts')) files.push(p); else if (e.name === 'package.json') { try { const j = JSON.parse(fs.readFileSync(p)); const m = typeof j.exports === 'string' ? j.exports : j.exports?.['.']?.default ?? j.exports?.['.'] ?? j.main; if (j.name && typeof m === 'string') names[j.name] = [path.join(d, m)]; for (const [k, v] of Object.entries(typeof j.exports === 'object' ? j.exports : {})) if (k !== '.' && typeof v === 'string') names[path.posix.join(j.name, k)] = [path.join(d, v)] } catch {} } } }
for (const d of dirs) walk(path.join(root, d))
const own = {}
const opts = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, allowImportingTsExtensions: true, jsx: ts.JsxEmit.ReactJSX, strict: true, noEmit: true, skipLibCheck: true, allowJs: true, paths: { ...names, ...own }, baseUrl: root }
for (const a of (process.env.ALIAS || '').split(',').filter(Boolean)) { const [k, v] = a.split('='); opts.paths[k] = [path.join(root, v)] }
const prog = ts.createProgram(files, opts), ch = prog.getTypeChecker(), set = new Set(files.map(f => path.resolve(f)))
const inside = n => { for (let p = n.parent; p; p = p.parent) if (ts.isFunctionLike(p) || ts.isClassStaticBlockDeclaration(p)) return true; return false }
const out = new Set()
for (const f of prog.getSourceFiles()) {
  if (!set.has(path.resolve(f.fileName))) continue
  const go = n => {
    ts.forEachChild(n, go)
    if (!ts.isIdentifier(n) && !ts.isPrivateIdentifier(n)) return
    const p = n.parent
    if (ts.isImportSpecifier(p) || ts.isImportClause(p) || ts.isNamespaceImport(p) || ts.isExportSpecifier(p)) return
    if (p.name === n && (ts.isDeclaration(p) && !ts.isPropertyAccessExpression(p) && !ts.isShorthandPropertyAssignment(p))) return
    if (ts.isJsxClosingElement(p)) return
    if (ts.isBindingElement(p) || ts.isPropertyAssignment(p) && p.name === n || ts.isJsxAttribute(p)) return
    let s = ts.isShorthandPropertyAssignment(p) ? ch.getShorthandAssignmentValueSymbol(p) : ch.getSymbolAtLocation(n)
    if (!s) return
    if (s.flags & ts.SymbolFlags.Alias) { s = ch.getAliasedSymbol(s) }
    const decl = s => (s.valueDeclaration ? [s.valueDeclaration, ...(s.declarations ?? [])] : s.declarations ?? [])[0]
    let d = decl(s)
    // `return { stop }`: who calls `x.stop()` runs the function `stop`.
    if (d && ts.isShorthandPropertyAssignment(d)) {
      let v = ch.getShorthandAssignmentValueSymbol(d)
      if (v && v.flags & ts.SymbolFlags.Alias) v = ch.getAliasedSymbol(v)
      const e = v && decl(v)
      if (e && (ts.isFunctionLike(e) || ts.isVariableDeclaration(e) && e.initializer && ts.isFunctionLike(e.initializer))) d = e
    }
    const at = f.getLineAndCharacterOfPosition(n.getStart(f))
    const member = ts.isPropertyAccessExpression(p) && p.name === n && !(ch.getSymbolAtLocation(p.expression)?.flags & ts.SymbolFlags.Module)
    const e = ts.isPropertyAccessExpression(p) && p.name === n ? p : n
    const call = (ts.isCallExpression(e.parent) || ts.isNewExpression(e.parent)) && e.parent.expression === e
    const kind = call ? member ? 'method' : 'call' : member ? 'field' : 'name'
    if (!d) { return }
    if (ts.isParameter(d) && !ts.isParameterPropertyDeclaration(d, d.parent) || ts.isTypeParameterDeclaration(d) || ts.isBindingElement(d) && inside(d) || ts.isVariableDeclaration(d) && inside(d) && !(d.initializer && ts.isFunctionLike(d.initializer))) return
    const g = d.getSourceFile(), abs = path.resolve(g.fileName)
    const col = Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], n.getStart(f)))
    const dl = ts.isSourceFile(d) ? 1 : g.getLineAndCharacterOfPosition((d.name ?? d).getStart(g)).line + 1
    out.add([path.relative(root, path.resolve(f.fileName)), at.line + 1, col, kind, set.has(abs) ? path.relative(root, abs) : '-', set.has(abs) ? dl : 0].join('\t'))
  }
  go(f)
}
console.log([...out].join('\n'))
