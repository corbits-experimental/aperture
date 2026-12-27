// What the TypeScript compiler knows of a project: facts.cjs TYPESCRIPT ROOT
// [DIR...]. Prints the same JSON as facts.go; `imports` are [file, file, 1 if
// only types are imported]. Works for JavaScript, too. Packages from outside
// need not be there. ROOT is only read.
const [, , tsdir, given, ...dirs] = process.argv
const ts = require(tsdir), path = require('path'), fs = require('fs'), root = fs.realpathSync(given)
const files = [], paths = {}
const code = /\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$/, skip = new Set(['node_modules', 'dist', 'build', '.aperture', '.git', '.next', '.claude', 'fixtures'])
const walk = d => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) { if (!skip.has(e.name)) walk(p) } else if (code.test(e.name) && !/\.min\./.test(e.name)) files.push(p) } }
for (const d of dirs.length ? dirs : ['.']) walk(path.join(root, d))
// Every folder with a tsconfig.json has paths of its own.
const configs = new Map()
const config = d => {
  if (configs.has(d)) return configs.get(d)
  const f = ['tsconfig.json', 'jsconfig.json'].map(n => path.join(d, n)).find(f => fs.existsSync(f))
  const c = f ? ts.parseJsonConfigFileContent(ts.readConfigFile(f, ts.sys.readFile).config ?? {}, { ...ts.sys, readDirectory: () => [] }, d).options : d === root || path.dirname(d) === d ? {} : config(path.dirname(d))
  configs.set(d, c); return c
}
const base = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, allowImportingTsExtensions: true, jsx: ts.JsxEmit.Preserve, strict: true, noEmit: true, skipLibCheck: true, allowJs: true, checkJs: false, maxNodeModuleJsDepth: 0, types: [] }
const host = ts.createCompilerHost(base)
const kept = new Map()
const resolve = (name, from) => {
  const c = config(path.dirname(from)), k = name[0] === '.' ? path.dirname(from) + '\0' + name : (c.configFilePath ?? '') + '\0' + name
  if (!kept.has(k)) kept.set(k, ts.resolveModuleName(name, from, { ...base, paths: c.paths, baseUrl: c.baseUrl, pathsBasePath: c.pathsBasePath }, host).resolvedModule)
  return kept.get(k)
}
host.resolveModuleNameLiterals = (l, from) => l.map(n => ({ resolvedModule: resolve(n.text, from) }))
const prog = ts.createProgram(files, base, host), ch = prog.getTypeChecker(), own = new Set(files)
const rel = f => path.relative(root, f), test = f => /(^|\/)(tests?|__tests__|e2e)\/|\.(test|spec)\./.test(rel(f))
const defs = [], at = new Map(), calls = new Set(), uses = new Set(), imports = new Map()
const fn = n => n && (ts.isFunctionExpression(n) || ts.isArrowFunction(n))
const line = (f, i) => f.getLineAndCharacterOfPosition(i).line + 1
const whose = n => { for (let p = n.parent; p; p = p.parent) if ((ts.isClassLike(p) || ts.isInterfaceDeclaration(p)) && p.name) return p.name.text + '.'; return '' }
const exported = n => { for (let p = n; p && !ts.isSourceFile(p); p = p.parent) if (ts.canHaveModifiers(p) && ts.getModifiers(p)?.some(m => m.kind === ts.SyntaxKind.ExportKeyword)) return true; return false }
const top = n => { for (let p = n.parent; p; p = p.parent) { if (ts.isSourceFile(p)) return true; if (ts.isFunctionLike(p) || ts.isClassLike(p)) return false } return true }
const mark = (f, n, kind, name) => { at.set(n, defs.length); defs.push([rel(f.fileName), line(f, n.name.getStart(f)), line(f, n.end), name, kind, exported(n), test(f.fileName), top(n)]) }
const mine = prog.getSourceFiles().filter(f => own.has(f.fileName))
for (const f of mine) {
  const go = n => {
    if (ts.isFunctionDeclaration(n) && n.name && n.body) mark(f, n, 'function', n.name.text)
    else if (ts.isVariableDeclaration(n) && ts.isIdentifier(n.name) && fn(n.initializer)) mark(f, n, 'function', n.name.text)
    else if (ts.isMethodDeclaration(n) && n.body && ts.isIdentifier(n.name) && ts.isClassLike(n.parent)) mark(f, n, 'method', whose(n) + n.name.text)
    else if (ts.isClassDeclaration(n) && n.name) mark(f, n, 'type', n.name.text)
    else if (ts.isInterfaceDeclaration(n)) mark(f, n, 'interface', n.name.text)
    else if (ts.isTypeAliasDeclaration(n)) mark(f, n, 'type', n.name.text)
    ts.forEachChild(n, go)
  }
  go(f)
}
const home = n => { for (let p = n.parent; p; p = p.parent) { const i = at.get(p); if (i !== undefined && (defs[i][4] === 'function' || defs[i][4] === 'method')) return i } return -1 }
for (const f of mine) {
  const add = (name, types) => { const r = resolve(name, f.fileName); if (r && own.has(r.resolvedFileName)) { const k = rel(f.fileName) + '\0' + rel(r.resolvedFileName); imports.set(k, types && imports.get(k) !== 0 ? 1 : 0) } }
  const go = n => {
    ts.forEachChild(n, go)
    if ((ts.isImportDeclaration(n) || ts.isExportDeclaration(n)) && n.moduleSpecifier && ts.isStringLiteral(n.moduleSpecifier)) {
      const c = n.importClause ?? n.exportClause, parts = ts.isImportDeclaration(n) ? c?.namedBindings?.elements : c?.elements
      add(n.moduleSpecifier.text, !!(n.importClause?.isTypeOnly || n.isTypeOnly || parts?.length && !n.importClause?.name && parts.every(e => e.isTypeOnly)))
    }
    if (ts.isCallExpression(n) && n.arguments.length === 1 && ts.isStringLiteralLike(n.arguments[0]) && (n.expression.kind === ts.SyntaxKind.ImportKeyword || ts.isIdentifier(n.expression) && n.expression.text === 'require')) add(n.arguments[0].text, false)
    if (!ts.isIdentifier(n)) return
    const p = n.parent
    if (ts.isImportSpecifier(p) || ts.isImportClause(p) || ts.isNamespaceImport(p) || ts.isExportSpecifier(p) || p.name === n && ts.isDeclaration(p) && !ts.isPropertyAccessExpression(p) && !ts.isShorthandPropertyAssignment(p)) return
    let s = ts.isShorthandPropertyAssignment(p) ? ch.getShorthandAssignmentValueSymbol(p) : ch.getSymbolAtLocation(n)
    if (s && s.flags & ts.SymbolFlags.Alias) s = ch.getAliasedSymbol(s)
    for (let d of s?.declarations ?? []) {
      if (ts.isShorthandPropertyAssignment(d)) { let v = ch.getShorthandAssignmentValueSymbol(d); if (v && v.flags & ts.SymbolFlags.Alias) v = ch.getAliasedSymbol(v); d = v?.declarations?.[0] ?? d }
      const to = at.get(d); if (to === undefined) continue
      const e = ts.isPropertyAccessExpression(p) && p.name === n ? p : n, k = home(n) + ',' + to + ',' + rel(f.fileName)
      uses.add(k)
      if ((ts.isCallExpression(e.parent) || ts.isNewExpression(e.parent)) && e.parent.expression === e || (ts.isJsxOpeningLikeElement(p) && p.tagName === n)) calls.add(k)
    }
  }
  go(f)
}
const list = s => [...s].map(k => { const [a, b, f] = k.split(','); return [+a, +b, f] })
process.stdout.write(JSON.stringify({ defs, calls: list(calls), uses: list(uses), dispatch: [], implements: [], imports: [...imports].map(([k, t]) => [...k.split('\0'), t]) }))
