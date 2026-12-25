// Asks the project's own TypeScript compiler, 4.x to 7.x, one question.
// Request on stdin: {root, command, params}. Answer on stdout: {answer} or {error}.
import { createRequire } from 'node:module'
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

const { root, command, params, files } = JSON.parse(readFileSync(0, 'utf8'))
const fail = m => { throw new Error(m) }
const inside = p => {
  const f = path.resolve(root, p)
  if (!existsSync(f)) fail(`no file ${path.isAbsolute(p) ? rel(p) : p}`)
  const r = path.relative(realpathSync(root), realpathSync(f))
  if (r.startsWith('..') || path.isAbsolute(r)) fail(`${p} is outside the project`)
  return f
}
const rel = f => path.relative(root, f).split(path.sep).join('/')

/** The `typescript` package that a file would import. */
const packages = new Map()
function packageOf(file) {
  const dir = path.dirname(file)
  if (!packages.has(dir)) {
    const req = createRequire(file)
    let at
    try { at = req.resolve('typescript/package.json') } catch {}
    packages.set(dir, at && { at, req, ...JSON.parse(readFileSync(at, 'utf8')) })
  }
  return packages.get(dir) ?? fail('typescript is not installed in this project')
}
const groupBy = (all, key) => { const m = new Map(); for (const x of all) { const k = key(x), had = m.get(k); if (had) had.push(x); else m.set(k, [x]) } return m }
const nearest = file => { for (let d = path.dirname(file); ; d = path.dirname(d)) { const f = path.join(d, 'tsconfig.json'); if (existsSync(f)) return f; if (d === path.dirname(d)) return } }

/**
 * Calls `work` with a view of every file, the same for both generations of
 * the compiler. Each project is loaded once, and let go of before the next.
 * What cannot be answered for one file is not in the way of others.
 */
async function each(files, work) {
  const skipped = [], versions = new Set()
  const all = files.map(f => path.resolve(root, f)).filter(f => { try { inside(f); packageOf(f); return true } catch (e) { skipped.push({ path: rel(f), why: e.message }); return false } })
  for (const [, some] of groupBy(all, f => packageOf(f).at)) {
    const p = packageOf(some[0])
    versions.add(p.version)
    const go = async (f, view) => { try { await work(view(f)) } catch (e) { skipped.push({ path: rel(f), why: (e?.message ?? String(e)).split('\n', 1)[0] }) } }
    await (parseInt(p.version) < 7 ? older : newer)(p, some, go)
  }
  if (skipped.length === files.length) fail(skipped[0].why)
  return { ...(skipped.length && { skipped }), compiler: [...versions].sort().join(', ') }
}

async function older({ req, version }, files, go) {
  const ts = req('typescript'), parsed = new Map(), F = ts.TypeFlags, S = ts.SymbolFlags
  const parse = cfg => {
    if (!parsed.has(cfg)) { const p = ts.parseJsonConfigFileContent(ts.readConfigFile(cfg, ts.sys.readFile).config, ts.sys, path.dirname(cfg)); parsed.set(cfg, { ...p, has: new Set(p.fileNames.map(f => path.resolve(f))) }) }
    return parsed.get(cfg)
  }
  // The nearest may only list others, one of which has the file.
  const configOf = file => {
    const first = nearest(file), todo = [first], seen = new Set()
    while (first && todo.length) {
      const c = todo.shift()
      if (seen.has(c) || !existsSync(c)) continue
      seen.add(c)
      if (parse(c).has.has(file)) return c
      todo.push(...(parse(c).projectReferences ?? []).map(r => ts.resolveProjectReferencePath(r)))
    }
    // JavaScript that no project takes stands alone, as in an editor.
    return first && (parse(first).options.allowJs || !/\.[cm]?jsx?$/.test(file)) ? first : undefined
  }
  for (const [cfg, some] of groupBy(files, configOf)) {
    let options = { allowJs: true, target: 99, moduleResolution: 100, module: 99 }, own = []
    if (cfg) ({ options, fileNames: own } = parse(cfg)); else if (parseInt(version) < 5) options.moduleResolution = 2
    const program = ts.createProgram([...new Set([...own, ...some])], { ...options, noEmit: true }), c = program.getTypeChecker()
    const whole = ts.TypeFormatFlags.NoTruncation | ts.TypeFormatFlags.UseAliasDefinedOutsideCurrentScope
    const view = file => {
      const sf = program.getSourceFile(file) ?? fail(`${rel(file)} is not part of the program`)
      const nodeAt = pos => {
        let n = sf
        for (;;) { const k = ts.forEachChild(n, x => x.getStart(sf) <= pos && pos < x.getEnd() ? x : undefined); if (!k) return n; n = k }
      }
      return {
        version, path: rel(file), text: sf.text, c, sf, flags: F, kinds: ts.SyntaxKind,
        // A comment or a keyword has no type; the compiler fails or says `any`.
        typeAt: p => { const n = nodeAt(p); if (n === sf) return; const t = c.getTypeAtLocation(n); return t.intrinsicName === 'error' && !ts.isIdentifier(n) ? undefined : t },
        symbolAt: p => c.getSymbolAtLocation(nodeAt(p)),
        symbolsOf: v => v.map(n => c.getSymbolAtLocation(n)), typesOf: v => v.map(n => c.getTypeAtLocation(n)), idOf: s => s,
        show: (t, f = 0) => c.typeToString(t, undefined, whole | f), expand: ts.TypeFormatFlags.InTypeAlias,
        typeOf: s => (s.flags & S.Value) ? c.getTypeOfSymbolAtLocation(s, sf) : c.getDeclaredTypeOfSymbol(s),
        docs: s => ts.displayPartsToString(s.getDocumentationComment(c)), alias: s => s.flags & S.Alias ? c.getAliasedSymbol(s) : s,
        optional: s => !!(s.flags & S.Optional), isValue: s => !!(s.flags & S.Value),
        calls: t => c.getSignaturesOfType(t, 0), builds: t => c.getSignaturesOfType(t, 1),
        signature: s => ({ parameters: s.getParameters().map(p => ({ name: p.name, type: c.typeToString(c.getTypeOfSymbolAtLocation(p, sf), undefined, whole) })), returns: c.typeToString(s.getReturnType(), undefined, whole) }),
        inputs: s => s.getParameters().map(p => c.getTypeOfSymbolAtLocation(p, sf)), output: s => s.getReturnType(),
        exports: () => { const m = c.getSymbolAtLocation(sf); return m ? c.getExportsOfModule(m) : [] },
        assignable: (a, b) => c.isTypeAssignableTo ? c.isTypeAssignableTo(a, b) : fail(`TypeScript ${version} cannot answer this; 5.4 or later can`),
        problems: () => [...program.getSyntacticDiagnostics(sf), ...program.getSemanticDiagnostics(sf)].map(d => ({ start: d.start ?? 0, code: d.code, category: ts.DiagnosticCategory[d.category].toLowerCase(), message: ts.flattenDiagnosticMessageText(d.messageText, '\n') })),
        parts: t => t.types ?? [t], symbolOf: t => t.symbol, standard: s => (s.declarations ?? []).some(d => program.isSourceFileDefaultLibrary(d.getSourceFile())),
        bases: s => { const t = s.flags & (S.Class | S.Interface) && c.getDeclaredTypeOfSymbol(s); return t ? c.getBaseTypes(t) : [] },
      }
    }
    for (const f of some) await go(f, view)
  }
}

async function newer({ req, version, exports }, files, go) {
  // 7.0 calls its entry points unstable.
  const load = n => import(pathToFileURL(req.resolve(exports[`./${n}`] ? `typescript/${n}` : `typescript/unstable/${n}`)).href)
  const { API, SymbolFlags: S, TypeFlags: F, DiagnosticCategory, NodeBuilderFlags } = await load('sync'), { SyntaxKind } = await load('ast')
  const api = new API({ cwd: root }), whole = NodeBuilderFlags.NoTruncation | NodeBuilderFlags.UseAliasDefinedOutsideCurrentScope
  try {
    for (const [cfg, some] of groupBy(files, nearest)) {
      const snap = api.updateSnapshot(cfg ? { openProjects: [cfg], openFiles: some } : { openFiles: some })
      const view = file => {
        const project = snap.getDefaultProjectForFile(file) ?? (cfg && snap.getProject(cfg)) ?? fail(`${rel(file)} is in no TypeScript project`)
        const c = project.checker, sf = project.program.getSourceFile(file) ?? fail(`${rel(file)} is not part of the program`)
        const show = (t, f = 0) => c.typeToString(t, undefined, whole | f), batch = f => v => { if (!v.length) return []; try { return f(v) } catch { return v.map(x => attempt(() => f([x])[0])) } }
        return {
          version, path: rel(file), text: sf.text, c, sf, flags: F, kinds: SyntaxKind, show, expand: NodeBuilderFlags.InTypeAlias,
          typeAt: p => {
            // A comment gives the module as a whole; a keyword gives an error type.
            const t = c.getTypeAtPosition(file, p), s = c.getSymbolAtPosition(file, p)
            return s ? (s.id === c.getSymbolAtLocation(sf)?.id ? undefined : t) : t?.intrinsicName === 'error' ? undefined : t
          },
          symbolAt: p => c.getSymbolAtPosition(file, p),
          symbolsOf: batch(v => c.getSymbolAtLocation(v)), typesOf: batch(v => c.getTypeAtLocation(v)), idOf: s => s.id,
          typeOf: s => (s.flags & S.Value) ? c.getTypeOfSymbol(s) : c.getDeclaredTypeOfSymbol(s),
          docs: s => c.getDocumentationCommentOfSymbol(s), alias: s => s.flags & S.Alias ? c.getAliasedSymbol(s) : s,
          optional: s => !!(s.flags & S.Optional), isValue: s => !!(s.flags & S.Value),
          calls: t => c.getSignaturesOfType(t, 0), builds: t => c.getSignaturesOfType(t, 1),
          signature: s => ({ parameters: s.getParameters().map(p => ({ name: p.name, type: show(c.getTypeOfSymbol(p)) })), returns: show(c.getReturnTypeOfSignature(s)) }),
          exports: () => { const m = c.getSymbolAtLocation(sf); return m ? c.getExportsOfModule(m) : [] },
          inputs: s => s.getParameters().map(p => c.getTypeOfSymbol(p)), output: s => c.getReturnTypeOfSignature(s),
          assignable: (a, b) => c.isTypeAssignableTo(a, b),
          problems: () => [...project.program.getSyntacticDiagnostics(file), ...project.program.getSemanticDiagnostics(file)].map(d => ({ start: d.pos, code: d.code, category: DiagnosticCategory[d.category].toLowerCase(), message: d.text })),
          parts: t => t.flags & F.UnionOrIntersection ? t.getTypes() : [t], symbolOf: t => t.getSymbol(), standard: s => s.declarations.some(d => project.program.getSourceFileMetadataByPath(d.path)?.isDefaultLibrary),
          bases: s => { const t = s.flags & (S.Class | S.Interface) && c.getDeclaredTypeOfSymbol(s); return t ? c.getBaseTypes(t) : [] },
        }
      }
      for (const f of some) await go(f, view)
      snap.dispose()
    }
  } finally { api.close() }
}
/** 7.0 fails to describe some types, tuples among them: whoever asks about
 * many goes on without. */
function attempt(f) { try { return f() } catch {} }
/** The same for one file, which has to be answered for. */
async function one(file, work) { if (statSync(inside(file)).isDirectory()) fail(`this takes one file, and ${file} is a directory`); let r; const { skipped, ...rest } = await each([inside(file)], async v => { r = await work(v) }); return { ...r, ...rest } }
/** All nodes of a file, each before what is in it. */
function* nodes(n) { const v = []; n.forEachChild(x => { v.push(x) }); for (const x of v) { yield x; yield* nodes(x) } }
const at = (v, n) => ({ path: v.path, ...place(v.text, n.getStart(v.sf)) })

// Lines and columns count from 1; columns count characters, as elsewhere.
let last
const starts = t => { if (last?.t !== t) { const v = [0]; for (let i = 0; i < t.length; i++) if (t[i] === '\n') v.push(i + 1); last = { t, v } } return last.v }
const place = (text, pos) => { const s = starts(text); let l = 0, r = s.length; while (r - l > 1) { const m = (l + r) >> 1; if (s[m] <= pos) l = m; else r = m } return { line: l + 1, column: [...text.slice(s[l], pos)].length + 1 } }
function split(at) {
  const m = /^(.*):(\d+):(\d+)$/.exec(at) ?? fail(`write a position as path:line:column, not \`${at}\``)
  return { file: inside(m[1]), line: +m[2], column: +m[3] }
}
function offset(text, { line, column }) {
  const s = starts(text)[line - 1] ?? fail(`there is no line ${line}`)
  const l = [...text.slice(s).split('\n', 1)[0]]
  if (column > l.length) fail(`line ${line} has no column ${column}`)
  return s + l.slice(0, column - 1).join('').length
}

/** Is it a promise of the standard library, or something made from one? */
function promised(v, t) {
  const F = v.flags, known = v.promises ??= new Map()
  if (!t || !(t.flags & (F.Object | F.Union | F.Intersection | F.Instantiable))) return false
  const like = t => {
    if (t.flags & F.Union) return v.parts(t).every(like)
    if (t.flags & F.Intersection) return v.parts(t).some(like)
    const s = v.symbolOf(t)
    if (!s) return false
    const id = v.idOf(s)
    if (!known.has(id)) { known.set(id, false); known.set(id, s.name === 'Promise' && v.standard(s) || v.bases(s).some(like)) }
    return known.get(id)
  }
  const a = v.c.getApparentType(t) ?? t
  return a.flags & F.Union ? v.parts(a).some(like) : like(a)
}
/** Does this expression leave a promise to itself? What typescript-eslint's
 * `no-floating-promises` says with its default options. */
function floats(v, e, type) {
  const K = v.kinds, typeOf = n => v.typesOf([n])[0]
  while (e.kind === K.ParenthesizedExpression) e = e.expression
  if (e.kind === K.BinaryExpression) {
    const op = e.operatorToken.kind
    if (op >= K.FirstAssignment && op <= K.LastAssignment) return
    if (op === K.CommaToken) return floats(v, e.left) ?? floats(v, e.right)
  }
  type ??= typeOf(e)
  if (!type) return
  const several = t => v.c.isArrayType(t) || v.c.isTupleType(t)
  const whole = v.c.getApparentType(type) ?? type
  if ((whole.flags & v.flags.Union ? v.parts(whole) : [whole]).some(t => several(t) && v.c.getTypeArguments(t).some(x => promised(v, x)))) return 'promises in an array'
  if (e.kind === K.AwaitExpression || !promised(v, type)) return
  if (e.kind === K.CallExpression) {
    const f = e.expression, name = f.kind === K.PropertyAccessExpression ? f.name.text : f.kind === K.ElementAccessExpression ? f.argumentExpression.text : undefined
    const handler = name === 'catch' ? e.arguments[0] : name === 'then' ? e.arguments[1] : undefined
    if (handler) { const t = typeOf(handler); return t && v.calls(t).length ? undefined : 'a promise whose failure goes to something that is no function' }
    if (name === 'finally') return floats(v, f.expression)
  }
  if (e.kind === K.ConditionalExpression) return floats(v, e.whenFalse) ?? floats(v, e.whenTrue)
  if (e.kind === K.BinaryExpression && [K.BarBarToken, K.AmpersandAmpersandToken, K.QuestionQuestionToken].includes(e.operatorToken.kind)) return floats(v, e.left) ?? floats(v, e.right)
  return 'a promise'
}

const commands = {
  type: ({ at, members }) => {
    const p = split(at)
    return one(p.file, v => {
      const pos = offset(v.text, p), t = v.typeAt(pos) ?? fail('nothing here has a type'), s = v.symbolAt(pos)
      const type = v.show(t), expanded = v.show(t, v.expand)
      const props = v.c.getPropertiesOfType(t)
      return {
        type, ...(expanded !== type && { expanded }), ...(s && { name: s.name, documentation: v.docs(v.alias(s)) }),
        any: !!(t.flags & v.flags.Any), signatures: v.calls(t).map(v.signature), constructors: v.builds(t).map(v.signature),
        members: props.slice(0, members).map(m => ({ name: m.name, type: v.show(v.typeOf(m)), optional: v.optional(m) })), members_omitted: Math.max(0, props.length - members),
      }
    })
  },
  exports: ({ path: p }) => one(p, v => ({ exports: v.exports().map(s => ({ name: s.name, type: v.show(v.typeOf(v.alias(s)), v.expand), documentation: v.docs(v.alias(s)) })) })),
  assignable: ({ from, to }) => {
    const a = split(from), b = split(to)
    if (a.file !== b.file) fail('both positions must be in one file; import one type there to compare across files')
    return one(a.file, v => {
      const x = v.typeAt(offset(v.text, a)) ?? fail('nothing at `from` has a type'), y = v.typeAt(offset(v.text, b)) ?? fail('nothing at `to` has a type')
      return { assignable: v.assignable(x, y), from: v.show(x), to: v.show(y) }
    })
  },
  async diagnostics() {
    const diagnostics = []
    const rest = await each(files, v => { diagnostics.push(...v.problems().map(({ start, ...d }) => ({ path: v.path, ...place(v.text, start), ...d }))) })
    return { diagnostics, ...rest }
  },
  /** Names whose type is `any`, where checking silently stops. */
  async any({ limit }) {
    const any = [], by_file = []
    let omitted = 0
    const rest = await each(files, v => {
      const names = [...nodes(v.sf)].filter(n => n.kind === v.kinds.Identifier), symbols = v.symbolsOf(names), known = new Map()
      let count = 0
      names.forEach((n, i) => {
        const s = symbols[i]
        if (!s || s.name !== n.text) return
        const id = v.idOf(s)
        if (!known.has(id)) { const real = v.alias(s); known.set(id, v.isValue(real) && !!(attempt(() => v.typeOf(real))?.flags & v.flags.Any)) }
        if (!known.get(id)) return
        count++
        if (any.length < limit) any.push({ name: n.text, ...at(v, n) }); else omitted++
      })
      if (count) by_file.push({ path: v.path, count })
    })
    by_file.sort((a, b) => b.count - a.count || (a.path < b.path ? -1 : 1))
    return { any, omitted, by_file, ...rest }
  },
  /** Functions declared more than once, and declarations that do nothing. */
  async overloads() {
    const overloaded = []
    let checked = true
    const rest = await each(files, v => {
      const K = v.kinds, fits = (a, b) => { try { return v.assignable(a, b) } catch { checked = false; return false } }
      const named = [...nodes(v.sf)].filter(n => [K.FunctionDeclaration, K.MethodDeclaration, K.MethodSignature].includes(n.kind) && n.name)
      // Only what is declared more than once in one place can be overloaded.
      const twice = [...groupBy(named, n => n.parent).values()].flatMap(v => [...groupBy(v, n => n.name.text).values()]).filter(v => v.length > 1).flat().map(n => n.name)
      const symbols = v.symbolsOf(twice)
      for (const [, some] of groupBy(twice.map((n, i) => [n, symbols[i]]).filter(x => x[1]), x => v.idOf(x[1]))) {
        if (some.length < 2) continue
        const t = v.typeOf(some[0][1]), sigs = t ? v.calls(t) : []
        if (sigs.length < 2) continue
        const shown = sigs.map(v.signature), problems = []
        sigs.forEach((later, j) => {
          const b = v.inputs(later)
          for (let i = 0; i < j; i++) {
            const a = v.inputs(sigs[i])
            // The compiler takes the first that fits, so one that accepts
            // everything a later one accepts hides it.
            if (a.length === b.length && !shown[i].parameters.some(q => q.name.startsWith('...')) && a.every((x, k) => !(x.flags & v.flags.TypeParameter) && fits(b[k], x))) { problems.push({ problem: 'unreachable', overload: j + 1, because_of: i + 1 }); return }
          }
          const i = j - 1
          if (i < 0 || shown[i].returns !== shown[j].returns) return
          const x = shown[i].parameters, y = shown[j].parameters, [s, l] = x.length < y.length ? [x, y] : [y, x]
          const other = s.filter((q, k) => q.type !== l[k].type).length
          if (l.length - s.length === 1 && other === 0) problems.push({ problem: 'could be one signature with an optional parameter', overload: j + 1, because_of: i + 1 })
          else if (l.length === s.length && other === 1) problems.push({ problem: 'could be one signature with a union type', overload: j + 1, because_of: i + 1 })
        })
        overloaded.push({ name: some[0][0].text, ...at(v, some[0][0]), overloads: shown, problems })
      }
    })
    return { overloaded, ...(!checked && { note: 'finding unreachable overloads needs TypeScript 5.4 or later' }), ...rest }
  },
  /** Promises that nobody waits for or handles. */
  async floating() {
    const floating = []
    const rest = await each(files, v => {
      const all = [...nodes(v.sf)].filter(n => n.kind === v.kinds.ExpressionStatement), types = v.typesOf(all.map(n => n.expression))
      all.forEach((n, i) => { const what = floats(v, n.expression, types[i]); if (what) floating.push({ ...at(v, n), what }) })
    })
    return { floating, ...rest }
  },
  /** Where the compiler spends its time, from its own trace. */
  async cost({ project, limit }) {
    const cfg = inside(project), dir = mkdtempSync(path.join(tmpdir(), 'aperture-ts-'))
    try {
      let pkg
      try { pkg = createRequire(cfg).resolve('typescript/package.json') } catch { fail('typescript is not installed in this project') }
      const r = spawnSync(process.execPath, [path.join(path.dirname(pkg), 'bin/tsc'), '-p', cfg, '--noEmit', '--incremental', 'false', '--composite', 'false', '--extendedDiagnostics', '--generateTrace', dir], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 })
      const files = readdirSync(dir)
      if (!files.includes('trace.json')) fail(`the compiler wrote no trace: ${(r.stdout + r.stderr).trim().split('\n').slice(0, 3).join(' | ')}`)
      const read = f => JSON.parse(readFileSync(path.join(dir, f), 'utf8'))
      const total = k => { const m = new RegExp(`^${k}:\\s*([\\d.]+)`, 'm').exec(r.stdout); return m ? +m[1] : undefined }
      const trace = read('trace.json'), real = realpathSync(root)
      // Some versions fold paths to lower case; the disk knows better.
      const spelled = new Map(), spell = f => { if (!spelled.has(f)) { let g = f; try { g = realpathSync.native(f) } catch {} spelled.set(f, g) } return spelled.get(f) }
      const name = f => { const g = spell(f); for (const base of [real, root]) { const x = path.relative(base, g); if (!x.startsWith('..') && !path.isAbsolute(x)) return x.split(path.sep).join('/') } return g }
      const texts = new Map(), text = f => { const g = spell(f); if (!texts.has(g)) texts.set(g, existsSync(g) ? readFileSync(g, 'utf8') : ''); return texts.get(g) }
      const open = new Map(), ms = new Map(), spots = []
      for (const e of [...trace].sort((a, b) => a.ts - b.ts)) {
        if (e.name === 'checkSourceFile' && e.args?.path) {
          const k = `${e.tid} ${e.args.path}`
          if (e.ph === 'B') open.set(k, e.ts); else if (e.ph === 'E' && open.has(k)) { const f = name(e.args.path); ms.set(f, (ms.get(f) ?? 0) + (e.ts - open.get(k)) / 1000); open.delete(k) }
        } else if (e.ph === 'X' && e.args?.path && e.args.pos !== undefined) spots.push({ e, ms: e.dur / 1000 })
      }
      const by = new Map()
      for (const f of files.filter(f => /^types.*\.json$/.test(f))) for (const t of read(f)) {
        const d = t.firstDeclaration ?? t.referenceLocation
        if (!d?.path) continue
        const k = `${d.path}:${d.start.line}:${t.symbolName ?? ''}`, had = by.get(k)
        if (had) had.types++; else by.set(k, { name: t.symbolName ?? '', path: d.path, line: d.start.line, types: 1 })
      }
      const round = x => Math.round(x * 10) / 10, own = x => !x.path.includes('node_modules/') && !path.isAbsolute(x.path)
      const list = v => ({ rows: v.slice(0, limit), omitted: Math.max(0, v.length - limit) })
      const skip = (t, p) => { while (p < t.length && /\s/.test(t[p])) p++; return p }
      return {
        totals: { types: total('Types'), instantiations: total('Instantiations'), check_seconds: total('Check time'), total_seconds: total('Total time') },
        files: list([...ms].map(([path, t]) => ({ path, ms: round(t) })).sort((a, b) => b.ms - a.ms || (a.path < b.path ? -1 : 1))),
        slow_code: list(spots.sort((a, b) => b.ms - a.ms).map(({ e, ms }) => ({ path: name(e.args.path), ...place(text(e.args.path), skip(text(e.args.path), e.args.pos)), ms: round(ms), step: e.name })).filter(own)),
        most_types: list([...by.values()].map(x => ({ ...x, path: name(x.path) })).filter(own).sort((a, b) => b.types - a.types || (a.path < b.path ? -1 : 1) || a.line - b.line)),
        compiler: JSON.parse(readFileSync(pkg, 'utf8')).version,
      }
    } finally { rmSync(dir, { recursive: true, force: true }) }
  },
}
try {
  process.stdout.write(JSON.stringify({ answer: await commands[command](params) }))
} catch (e) { process.stdout.write(JSON.stringify({ error: e?.message ?? String(e) })) }
