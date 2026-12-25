// Which functions the TypeScript language service calls implementations of a
// member of an interface or a class, and those of every class and object that
// the type checker says can be assigned to an interface or object type. Arguments: the folder of `typescript`,
// the project, then folders in it. Prints the same as truth_dispatch.go.
const [, , tsdir, root, ...dirs] = process.argv
const ts = require(tsdir), path = require('path'), fs = require('fs')
const files = [], names = {}
const walk = d => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { if (['node_modules', 'dist', '.aperture', '.git'].includes(e.name)) continue; const p = path.join(d, e.name); if (e.isDirectory()) walk(p); else if (/\.(ts|tsx)$/.test(e.name) && !e.name.endsWith('.d.ts')) files.push(path.resolve(p)); else if (e.name === 'package.json') { try { const j = JSON.parse(fs.readFileSync(p)); const m = typeof j.exports === 'string' ? j.exports : j.exports?.['.']?.default ?? j.exports?.['.'] ?? j.main; if (j.name && typeof m === 'string') names[j.name] = [path.join(d, m)] } catch {} } } }
for (const d of dirs) walk(path.join(root, d))
const opts = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, allowImportingTsExtensions: true, jsx: ts.JsxEmit.ReactJSX, strict: true, noEmit: true, skipLibCheck: true, paths: names, baseUrl: root }
const host = { getScriptFileNames: () => files, getScriptVersion: () => '1', getScriptSnapshot: f => fs.existsSync(f) ? ts.ScriptSnapshot.fromString(fs.readFileSync(f, 'utf8')) : undefined, getCurrentDirectory: () => root, getCompilationSettings: () => opts, getDefaultLibFileName: o => ts.getDefaultLibFilePath(o), fileExists: ts.sys.fileExists, readFile: ts.sys.readFile, directoryExists: ts.sys.directoryExists, getDirectories: ts.sys.getDirectories, readDirectory: ts.sys.readDirectory }
const ls = ts.createLanguageService(host), prog = ls.getProgram(), ch = prog.getTypeChecker(), set = new Set(files), out = new Set()
const line = (f, i) => f.getLineAndCharacterOfPosition(i).line + 1, rel = f => path.relative(path.resolve(root), path.resolve(f))
for (const n of files) console.log('#' + rel(n))
for (const n of files) {
  const f = prog.getSourceFile(n)
  const go = x => {
    ts.forEachChild(x, go)
    if (!(ts.isMethodSignature(x) || ts.isPropertySignature(x) || ts.isMethodDeclaration(x) && ts.isClassLike(x.parent)) || !x.name || !ts.isIdentifier(x.name)) return
    if (!(ts.isInterfaceDeclaration(x.parent) || ts.isClassLike(x.parent) || ts.isTypeLiteralNode(x.parent) && ts.isTypeAliasDeclaration(x.parent.parent))) return
    if (!ch.getNonNullableType(ch.getTypeAtLocation(x)).getCallSignatures().length) return
    for (const i of ls.getImplementationAtPosition(n, x.name.getStart(f)) ?? []) {
      const g = prog.getSourceFile(i.fileName)
      if (!set.has(path.resolve(i.fileName))) continue
      let t = ts.getTokenAtPosition(g, i.textSpan.start)
      while (t && !ts.isFunctionLike(t) && !ts.isPropertyAssignment(t) && !ts.isShorthandPropertyAssignment(t) && !ts.isPropertyDeclaration(t) && !ts.isSourceFile(t) && !ts.isBlock(t)) t = t.parent
      // Only code that runs: a function written there.
      const body = t && (ts.isFunctionLike(t) && t.body || t.initializer && ts.isFunctionLike(t.initializer))
      if (!body || t === x) continue
      out.add([rel(n), line(f, x.name.getStart(f)), rel(i.fileName), line(g, i.textSpan.start)].join('\t'))
    }
  }
  go(f)
}
const contracts = [], values = []
const at = (n, x) => [rel(n.getSourceFile().fileName), line(n.getSourceFile(), x.getStart(n.getSourceFile()))]
for (const n of files) {
  const go = x => {
    ts.forEachChild(x, go)
    if (ts.isInterfaceDeclaration(x) || ts.isTypeAliasDeclaration(x) && ts.isTypeLiteralNode(x.type)) contracts.push([x, ch.getTypeAtLocation(x), x.members ?? x.type.members])
    if (ts.isClassLike(x) || ts.isObjectLiteralExpression(x)) { const t = ch.getTypeAtLocation(x); if (t.objectFlags) t.objectFlags &= ~ts.ObjectFlags.FreshLiteral; values.push([x, t, new Map((x.members ?? x.properties).filter(m => m.name).map(m => [m.name.getText(), m]))]) }
  }
  go(prog.getSourceFile(n))
}
for (const [c, t, members] of contracts) {
  const fn = m => ch.getNonNullableType(ch.getTypeAtLocation(m)).getCallSignatures().length
  const calls = [...members].filter(m => m.name)
  if (!calls.length) continue
  for (const [v, u, own] of values) {
    if (!calls.some(m => own.has(m.name.getText())) || !ch.isTypeAssignableTo(u, t)) continue
    for (const m of calls) {
      const o = own.get(m.name.getText())
      // Reading a property runs its getter.
      if (!o || !fn(m) && !ts.isGetAccessor(o)) continue
      let d = o
      if (ts.isShorthandPropertyAssignment(o) || o.initializer && ts.isIdentifier(o.initializer)) { let s = ts.isShorthandPropertyAssignment(o) ? ch.getShorthandAssignmentValueSymbol(o) : ch.getSymbolAtLocation(o.initializer); if (s && s.flags & ts.SymbolFlags.Alias) s = ch.getAliasedSymbol(s); d = s?.valueDeclaration }
      if (!d?.name || !set.has(path.resolve(d.getSourceFile().fileName)) || !(ts.isFunctionLike(d) && d.body || d.initializer && ts.isFunctionLike(d.initializer))) continue
      out.add([...at(c, m.name), ...at(d, d.name)].join('\t'))
    }
  }
}
console.log([...out].join('\n'))
