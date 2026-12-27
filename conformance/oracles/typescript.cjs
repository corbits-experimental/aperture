// What the TypeScript compiler says about the cases: typescript.cjs TYPESCRIPT
// PROJECT. Every folder of the project is a case; one with a tsconfig.json is
// read as that says, and workspaces are linked as a package manager would.
const [, , tsdir, root] = process.argv
const ts = require(tsdir), path = require('path'), fs = require('fs')
const out = new Set(), parsed = new Map(); let failed = false
const rel = f => path.relative(root, path.resolve(f))
const line = (g, i) => g.getLineAndCharacterOfPosition(i).line + 1
const walk = (d, f) => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { if (e.name === 'node_modules' || e.isSymbolicLink()) continue; const p = path.join(d, e.name); e.isDirectory() ? walk(p, f) : f(p) } }
const code = /\.(ts|tsx|js|jsx|mts|mjs|cts|cjs)$/
const family = d => {
  const runs = d.initializer && (ts.isFunctionExpression(d.initializer) || ts.isArrowFunction(d.initializer))
  if (runs || ts.isFunctionLike(d) && !ts.isGetAccessor(d) && !ts.isSetAccessor(d) && !ts.isTypeNode(d)) return 'function'
  if (ts.isGetAccessor(d) || ts.isSetAccessor(d)) return 'function'
  if (ts.isClassLike(d)) return 'class'
  if (ts.isInterfaceDeclaration(d)) return 'interface'
  if (ts.isTypeAliasDeclaration(d)) return 'type_alias'
  if (ts.isEnumDeclaration(d)) return 'enum'
  if (ts.isEnumMember(d)) return 'enum_member'
  if (ts.isModuleDeclaration(d)) return 'module'
  if (ts.isVariableDeclaration(d)) return d.initializer && ts.isClassExpression(d.initializer) ? 'class' : 'variable'
  if (ts.isBindingElement(d)) return 'variable'
  return 'field'
}
// `const a = require('./a')` in JavaScript is an import, not a variable.
const required = d => { while (ts.isBindingElement(d)) d = d.parent.parent; let i = ts.isVariableDeclaration(d) && ts.isInJSFile(d) && d.initializer; while (i && ts.isPropertyAccessExpression(i)) i = i.expression; return !!i && ts.isCallExpression(i) && i.expression.getText() === 'require' }
// What a variable that is given a module, or a part of one, stands for.
const imported = d => { while (ts.isBindingElement(d)) d = d.parent.parent; const t = ts.isParameter(d) && ts.isCallExpression(d.parent.parent) && d.parent.parent.expression; if (t && ts.isPropertyAccessExpression(t) && t.name.text === 'then' && ts.isCallExpression(t.expression) && t.expression.expression.kind === ts.SyntaxKind.ImportKeyword) return true; let i = ts.isVariableDeclaration(d) && d.initializer; if (i && ts.isAwaitExpression(i)) i = i.expression; return !!i && ts.isCallExpression(i) && i.expression.kind === ts.SyntaxKind.ImportKeyword }
// `f.a = …`, `F.prototype.a = …`, `exports.a = …`: the name defines.
const attached = n => { const p = n.parent, a = p.parent; return ts.isPropertyAccessExpression(p) && p.name === n && ts.isBinaryExpression(a) && a.left === p && a.operatorToken.kind === ts.SyntaxKind.EqualsToken && a }
for (const name of fs.readdirSync(root).filter(n => fs.statSync(path.join(root, n)).isDirectory())) {
  const dir = path.join(root, name), files = [], configs = []
  walk(dir, p => { if (code.test(p)) files.push(p); if (/^[tj]sconfig\.json$/.test(path.basename(p))) configs.push(p) })
  const say = (facet, place, what, answers) => out.add([name, facet, place, what, [...new Set(answers)].sort().join(' ')].join('\t'))
  walk(dir, p => {
    if (path.basename(p) !== 'package.json') return
    // pnpm lists them in a file of its own, one after another.
    const y = path.join(path.dirname(p), 'pnpm-workspace.yaml')
    const w = JSON.parse(fs.readFileSync(p)).workspaces ?? (fs.existsSync(y) && [...fs.readFileSync(y, 'utf8').matchAll(/^\s*- *['"]?([^'"#\n]+?)['"]?\s*(?:#.*)?$/gm)].map(m => m[1])); if (!w) return
    for (const g of w.packages ?? w) for (const m of fs.globSync(g, { cwd: path.dirname(p) })) {
      const at = path.join(path.dirname(p), m), j = path.join(at, 'package.json'); if (!fs.existsSync(j)) continue
      const to = path.join(path.dirname(p), 'node_modules', JSON.parse(fs.readFileSync(j)).name)
      fs.mkdirSync(path.dirname(to), { recursive: true }); if (!fs.existsSync(to)) fs.symlinkSync(at, to)
    }
  })
  // What its packages offer.
  if (fs.existsSync(path.join(dir, 'package.json'))) {
    const r = require('child_process').spawnSync(process.execPath, [path.join(__dirname, '../../evals/references/truth_surface.cjs'), tsdir, dir], { encoding: 'utf8' })
    if (r.status) { failed = true; console.error(r.stderr) }
    for (const l of r.stdout.split('\n').filter(Boolean)) { const [p, n, w] = l.split('\t'); say('public', `${name}/${p}:${n}:${w}`, w, ['yes']) }
    // A package that names no entry leaves open what others may use.
    walk(dir, p => { if (path.basename(p) === 'package.json') { const j = JSON.parse(fs.readFileSync(p)); if (j.main || j.exports || j.types || j.module) say('offers', path.relative(root, path.dirname(p)), '-', ['all']) } })
  }
  const always = { noEmit: true, skipLibCheck: true, types: [], noUnusedLocals: false, composite: false, incremental: false }
  const base = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, moduleDetection: ts.ModuleDetectionKind.Force, jsx: ts.JsxEmit.Preserve, strict: true, allowJs: true, checkJs: true, noImplicitAny: false, allowImportingTsExtensions: true, experimentalDecorators: fs.existsSync(path.join(dir, '.legacy')) }
  // Deepest configuration first; each file belongs to one.
  const groups = []; let left = files
  for (const c of configs.sort((a, b) => b.length - a.length)) {
    const r = ts.parseJsonConfigFileContent(ts.readConfigFile(c, ts.sys.readFile).config, ts.sys, path.dirname(c), undefined, c)
    const mine = left.filter(f => f.startsWith(path.dirname(c) + path.sep)); left = left.filter(f => !mine.includes(f))
    const refs = (r.projectReferences ?? []).map(x => ts.resolveProjectReferencePath(x)).map(x => ts.parseJsonConfigFileContent(ts.readConfigFile(x, ts.sys.readFile).config, ts.sys, path.dirname(x), undefined, x))
    if (mine.length) groups.push([mine, { ...base, ...(refs[0]?.options ?? {}), ...r.options, ...always }])
  }
  if (left.length) groups.push([left, { ...base, ...always }])
  for (const [mine, opts] of groups) {
    const host = ts.createCompilerHost(opts), read = host.getSourceFile
    host.getSourceFile = (f, ...a) => { if (!f.includes('/lib/lib.')) return read(f, ...a); if (!parsed.has(f)) parsed.set(f, read(f, ...a)); return parsed.get(f) }
    host.getDefaultLibFileName = o => ts.getDefaultLibFilePath(o)
    const prog = ts.createProgram(mine, opts, host), ch = prog.getTypeChecker(), set = new Set(files)
    for (const d of [...prog.getSyntacticDiagnostics(), ...prog.getSemanticDiagnostics(), ...prog.getOptionsDiagnostics()]) {
      if (fs.existsSync(path.join(dir, '.broken'))) break
      failed = true; console.error(`${d.file ? rel(d.file.fileName) + ':' + line(d.file, d.start) : name}: ${ts.flattenDiagnosticMessageText(d.messageText, ' ')}`)
    }
    const inside = n => { for (let p = n.parent; p; p = p.parent) if (ts.isFunctionLike(p) || ts.isClassStaticBlockDeclaration(p)) return true; return false }
    const block = d => { while (ts.isBindingElement(d)) d = d.parent.parent; return ts.isVariableDeclaration(d) && !(ts.isVariableStatement(d.parent.parent) && (ts.isSourceFile(d.parent.parent.parent) || ts.isModuleBlock(d.parent.parent.parent))) && !(ts.getCombinedNodeFlags(d) & ts.NodeFlags.BlockScoped ? false : !inside(d)) }
    const local = d => block(d) && !inside(d) || ts.isParameter(d) && !ts.isParameterPropertyDeclaration(d, d.parent) || ts.isTypeParameterDeclaration(d) || ts.isBindingElement(d) && inside(d) || ts.isVariableDeclaration(d) && inside(d) && !(d.initializer && (ts.isArrowFunction(d.initializer) || ts.isFunctionExpression(d.initializer)))
    const place = d => { const g = d.getSourceFile(); if (!set.has(path.resolve(g.fileName))) return 'outside'; return `${local(d) ? 'local=' : ''}${rel(g.fileName)}:${ts.isSourceFile(d) ? 1 : line(g, (d.name ?? d).getStart(g))}` }
    const whole = s => s && s.flags & ts.SymbolFlags.Alias ? ch.getAliasedSymbol(s) : s
    for (const f of prog.getSourceFiles()) {
      if (!mine.includes(path.resolve(f.fileName))) continue
      // What `export =` or `module.exports =` gives is what the module offers.
      const me = rel(f.fileName), mod = ch.getSymbolAtLocation(f), shown = new Set(mod ? [...ch.getExportsOfModule(mod), mod.exports?.get('export=')].filter(Boolean).map(whole) : [])
      const leads = (n, s) => {
        const r = ts.resolveModuleName(s.text, f.fileName, opts, ts.sys, undefined, undefined, ts.getModeForUsageLocation(f, s, opts)).resolvedModule
        const to = r && path.resolve(fs.realpathSync(r.resolvedFileName))
        say('import', `${me}:${line(f, n.getStart(f))}`, s.text, [to && set.has(to) ? rel(to) : 'outside'])
        // The statement as a whole may be said to use what the module gives.
        if (to && set.has(to)) {
          const g = prog.getSourceFile(to), m = g && ch.getSymbolAtLocation(g)
          const all = m ? [m, ...ch.getExportsOfModule(m)].map(whole).flatMap(x => x.declarations ?? []) : []
          for (const x of [n, s]) { const at = f.getLineAndCharacterOfPosition(x.getStart(f)); say('use', `${me}:${at.line + 1}:${Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], x.getStart(f)))}`, '*', [`maybe=${rel(to)}:1`, ...all.map(place).map(x => x === 'outside' ? x : 'maybe=' + x)]) }
        }
      }
      const use = (n, ds, call) => {
        if (!ds?.length) return
        const at = f.getLineAndCharacterOfPosition(n.getStart(f)), col = Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], n.getStart(f)))
        const more = ds.filter(d => local(d) && imported(d)).map(d => { const t = ch.getTypeAtLocation(d); return (t.symbol?.declarations ?? [])[0] }).filter(Boolean)
        say(call ? 'call' : 'use', `${me}:${at.line + 1}:${col}`, n.text, [...ds, ...more].map(place))
      }
      // Every other name: what it may be said to be, if anything is said.
      const soft = (n, ds) => {
        const s = whole(ch.getSymbolAtLocation(n)); ds ??= s && s.escapedName !== 'unknown' ? s.declarations : undefined
        const at = f.getLineAndCharacterOfPosition(n.getStart(f)), col = Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], n.getStart(f)))
        say('use', `${me}:${at.line + 1}:${col}`, n.text, ds?.length ? ds.map(place).map(x => /^(local|outside)/.test(x) ? x : 'maybe=' + x) : ['outside'])
      }
      // The definitions around a name, for facts `in`.
      const around = (n, named) => {
        const v = []
        for (let c = n, p = n.parent; p; c = p, p = p.parent) {
          const whose = p.initializer && (ts.isFunctionExpression(p.initializer) || ts.isArrowFunction(p.initializer) || ts.isClassExpression(p.initializer)) && c === p.initializer
          const own = ts.isFunctionLike(p) && p.body && (p.name || ts.isConstructorDeclaration(p)) && !ts.isFunctionExpression(p) || ts.isClassDeclaration(p) || ts.isInterfaceDeclaration(p) || ts.isTypeAliasDeclaration(p) || ts.isEnumDeclaration(p)
          const plain = !p.name && (ts.isExportAssignment(p) && ts.isFunctionLike(p.expression) || ts.isFunctionDeclaration(p))
          if (!(whose || own || plain) || p.name === n || ts.isDecorator(c)) continue
          v.push(`${family(p) === 'function' || plain ? 'fn=' : ''}${me}:${line(f, (p.name ?? p).getStart(f))}`)
        }
        const p = n.parent
        if (named && !ts.isVariableDeclaration(p) && (ts.isClassElement(p) || ts.isTypeElement(p) || ts.isObjectLiteralElement(p) || ts.isEnumMember(p) || ts.isPropertyAccessExpression(p) || ts.isParameter(p))) v.push('member')
        return v
      }
      const whole_module = n => ts.isBinaryExpression(n) && n.operatorToken.kind === ts.SyntaxKind.EqualsToken && ts.isPropertyAccessExpression(n.left) && n.left.name.text === 'exports' && (mod?.exports?.get('export=')?.declarations ?? []).some(d => d === n || d === n.left)
      // In `module.exports = { greet }` it is an alias for what it names.
      const passed_on = p => { const s = mod?.exports?.get(p.name.escapedText); return !!s && !!(s.flags & ts.SymbolFlags.Alias) && s.declarations.includes(p) }
      const def = (n, name, kind) => say('def', `${me}:${line(f, n.getStart(f))}:${name}`, name, [kind])
      const go = n => {
        ts.forEachChild(n, go)
        if (ts.isConstructorDeclaration(n) && n.body) def(n, 'constructor', 'function')
        // `module.exports = function () {}` is where the symbol `export=` is declared.
        if (whole_module(n) && ts.isFunctionLike(n.right) && !n.right.name) def(n.left.name, 'exports', 'function')
        if (ts.isExportAssignment(n) && !n.isExportEquals && (ts.isArrowFunction(n.expression) || ts.isFunctionExpression(n.expression)) || (ts.isFunctionDeclaration(n) || ts.isClassDeclaration(n)) && !n.name) def(n, 'default', n.expression || ts.isFunctionDeclaration(n) ? 'function' : 'class')
        if (ts.isModuleDeclaration(n) && ts.isStringLiteral(n.name)) def(n.name, n.name.getText(f), 'module')
        if ((ts.isImportDeclaration(n) || ts.isExportDeclaration(n)) && n.moduleSpecifier) leads(n, n.moduleSpecifier)
        if (ts.isImportEqualsDeclaration(n) && ts.isExternalModuleReference(n.moduleReference)) leads(n, n.moduleReference.expression)
        if (ts.isImportTypeNode(n)) leads(n, n.argument.literal)
        if (ts.isCallExpression(n) && n.arguments[0] && ts.isStringLiteralLike(n.arguments[0]) && (n.expression.kind === ts.SyntaxKind.ImportKeyword || ts.isIdentifier(n.expression) && n.expression.text === 'require')) leads(n, n.arguments[0])
        if (!ts.isIdentifier(n) && !ts.isPrivateIdentifier(n)) return
        const p = n.parent
        { const at = f.getLineAndCharacterOfPosition(n.getStart(f)); say('in', `${me}:${at.line + 1}:${Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], n.getStart(f)))}`, n.text, around(n, false)); say('in', `${me}:${at.line + 1}:${n.text}`, n.text, around(n, true)) }
        if ((ts.isImportSpecifier(p) || ts.isExportSpecifier(p)) && (p.propertyName ?? p.name) === n) { const s = whole(ch.getSymbolAtLocation(n)) ; s && s.escapedName !== 'unknown' ? use(n, s.declarations, false) : soft(n); return }
        if (ts.isImportSpecifier(p) || ts.isImportClause(p) || ts.isNamespaceImport(p) || ts.isExportSpecifier(p) || ts.isImportEqualsDeclaration(p) && p.name === n || ts.isNamespaceExport(p) || ts.isMetaProperty(p) || ts.isJsxClosingElement(p) || ts.isLabeledStatement(p) || ts.isBreakOrContinueStatement(p)) { soft(n); return }
        if (n.text === 'require' && ts.isInJSFile(n) || n.text === 'undefined' || n.text === 'global' && ts.isModuleDeclaration(p)) return
        if (ts.isInJSFile(n) && (n.text === 'exports' || n.text === 'module')) { soft(n); return }
        const a = attached(n)
        if (a && [n.parent, a].some(x => (ch.getSymbolAtLocation(n)?.declarations ?? []).includes(x))) { def(n, n.text, ts.isFunctionLike(a.right) ? 'function' : 'field'); return }
        // The property that is taken out of an object.
        if (ts.isBindingElement(p) && ts.isObjectBindingPattern(p.parent) && (p.propertyName ?? p.name) === n && !p.dotDotDotToken && !required(p)) use(n, ch.getTypeAtLocation(p.parent).getProperty(n.text)?.declarations, false)
        if (p.name === n && ts.isDeclaration(p) && !ts.isPropertyAccessExpression(p) && !ts.isShorthandPropertyAssignment(p) && !ts.isPropertyAssignment(p) && !ts.isJsxAttribute(p)) {
          if (required(p)) { const t = ch.getTypeAtLocation(n).symbol; soft(n, [...(whole(ch.getSymbolAtLocation(n))?.declarations ?? []), ...(t?.declarations ?? [])]) }
          else if (local(p) && imported(p)) soft(n, [p, ...(ch.getTypeAtLocation(p).symbol?.declarations ?? [])])
          else if (local(p)) soft(n, [p])
          if (required(p) || local(p) || ts.isParameter(p) && !ts.isParameterPropertyDeclaration(p, p.parent) || ts.isBindingElement(p) && inside(p)) return
          say('def', `${me}:${line(f, n.getStart(f))}:${n.text}`, n.text, [family(p)])
          const top = ts.isSourceFile(p.parent) || ts.isVariableDeclaration(p) && ts.isSourceFile(p.parent.parent.parent)
          if (top && mod) say('export', `${me}:${line(f, n.getStart(f))}:${n.text}`, n.text, [shown.has(ch.getSymbolAtLocation(n)) || shown.has(p.symbol) || shown.has(p.localSymbol) ? 'yes' : 'no'])
          return
        }
        if (ts.isBindingElement(p) && p.propertyName === n) return
        const e = ts.isPropertyAccessExpression(p) && p.name === n || ts.isQualifiedName(p) && p.right === n ? p : n
        const call = (ts.isCallExpression(e.parent) || ts.isNewExpression(e.parent)) && e.parent.expression === e || ts.isTaggedTemplateExpression(e.parent) && e.parent.tag === e
        // A property that is given: the one that the expected type has.
        if (ts.isPropertyAssignment(p) && p.name === n) {
          const t = ch.getContextualType(p.parent), s = t && ch.getPropertyOfType(ch.getNonNullableType(t), n.text)
          const other = s?.declarations?.filter(d => d !== p && !ts.isBindingElement(d))
          if (other?.length) use(n, other, false)
          def(n, n.text, (other?.length ? 'maybe=' : '') + family(p))
          return
        }
        if (ts.isJsxAttribute(p)) { const t = ch.getContextualType(p.parent), s = t && ch.getPropertyOfType(t, n.text); if (s) use(n, s.declarations, false); return }
        if (ts.isShorthandPropertyAssignment(p)) { const t = ch.getContextualType(p.parent), s = t && ch.getPropertyOfType(ch.getNonNullableType(t), n.text); def(n, n.text, s || passed_on(p) ? 'maybe=field' : 'field') }
        let s = whole(ts.isShorthandPropertyAssignment(p) ? ch.getShorthandAssignmentValueSymbol(p) : ch.getSymbolAtLocation(n))
        if (s && s.escapedName !== 'unknown') use(n, s.declarations, call)
        // A member of something of type `any`: nobody knows.
        else if (ts.isPropertyAccessExpression(p) && p.name === n) { const at = f.getLineAndCharacterOfPosition(n.getStart(f)); say(call ? 'call' : 'use', `${me}:${at.line + 1}:${Buffer.byteLength(f.text.slice(f.getLineStarts()[at.line], n.getStart(f)))}`, n.text, ['unknown']) }
      }
      go(f)
    }
    // What can run where a method is called.
    const svc = ts.createLanguageService({ getScriptFileNames: () => mine, getScriptVersion: () => '1', getScriptSnapshot: f => fs.existsSync(f) ? ts.ScriptSnapshot.fromString(fs.readFileSync(f, 'utf8')) : undefined, getCurrentDirectory: () => dir, getCompilationSettings: () => opts, getDefaultLibFileName: o => ts.getDefaultLibFilePath(o), fileExists: ts.sys.fileExists, readFile: ts.sys.readFile, directoryExists: ts.sys.directoryExists, getDirectories: ts.sys.getDirectories, readDirectory: ts.sys.readDirectory })
    // Classes and objects that can be assigned to an interface or object type.
    const fits = new Map()
    {
      const wanted = [], had = []
      const go = x => {
        ts.forEachChild(x, go)
        if (ts.isInterfaceDeclaration(x) || ts.isTypeAliasDeclaration(x) && ts.isTypeLiteralNode(x.type)) { if (!x.typeParameters) wanted.push(ch.getTypeAtLocation(x.name)) }
        else if (ts.isClassLike(x) && x.name && !x.typeParameters) had.push(ch.getDeclaredTypeOfSymbol(ch.getSymbolAtLocation(x.name)))
        else if (ts.isObjectLiteralExpression(x)) had.push(ch.getTypeAtLocation(x))
      }
      for (const n of mine) go(prog.getSourceFile(n))
      const body = d => d && (ts.isFunctionLike(d) && d.body || d.initializer && ts.isFunctionLike(d.initializer))
      for (const w of wanted) for (const h of had) if (ch.isTypeAssignableTo(h, w)) for (const m of w.getProperties()) {
        const a = m.declarations?.[0], b = h.getProperty(m.name)?.valueDeclaration
        if (a && a !== b && set.has(path.resolve(a.getSourceFile().fileName)) && body(b)) { const k = place(a) + '\t' + m.name; fits.set(k, [...(fits.get(k) ?? []), place(b)]) }
      }
    }
    if (mine.some(f => /\b(interface|extends|implements|abstract)\b/.test(fs.readFileSync(f, 'utf8')))) for (const n of mine) {
      const f = svc.getProgram().getSourceFile(n), c2 = svc.getProgram().getTypeChecker()
      const go = x => {
        ts.forEachChild(x, go)
        if (!(ts.isMethodSignature(x) || ts.isPropertySignature(x) || ts.isMethodDeclaration(x) && ts.isClassLike(x.parent)) || !x.name || !ts.isIdentifier(x.name)) return
        if (!c2.getNonNullableType(c2.getTypeAtLocation(x)).getCallSignatures().length) return
        const runs = []
        for (const i of svc.getImplementationAtPosition(n, x.name.getStart(f)) ?? []) {
          const g = svc.getProgram().getSourceFile(i.fileName); if (!set.has(path.resolve(i.fileName))) continue
          let t = ts.getTokenAtPosition(g, i.textSpan.start)
          while (t && !ts.isFunctionLike(t) && !ts.isPropertyAssignment(t) && !ts.isPropertyDeclaration(t) && !ts.isSourceFile(t) && !ts.isBlock(t)) t = t.parent
          const body = t && (ts.isFunctionLike(t) && t.body || t.initializer && ts.isFunctionLike(t.initializer))
          if (body && t !== x) runs.push(`${rel(i.fileName)}:${line(g, i.textSpan.start)}`)
        }
        const k = `${rel(n)}:${line(f, x.name.getStart(f))}`
        runs.push(...(fits.get(k + '\t' + x.name.text) ?? [])); fits.delete(k + '\t' + x.name.text)
        if (runs.length) say('runs', k, x.name.text, runs)
      }
      go(f)
    }
    for (const [k, v] of fits) say('runs', ...k.split('\t'), v)
  }
}
if (failed) process.exit(1)
console.log([...out].join('\n'))
