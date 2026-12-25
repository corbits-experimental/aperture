// Asks the project's own TypeScript compiler, 4.x to 7.x, one question.
// Request on stdin: {root, command, params}. Answer on stdout: {answer} or {error}.
import { createRequire } from 'node:module'
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

const { root, command, params } = JSON.parse(readFileSync(0, 'utf8'))
const fail = m => { throw new Error(m) }
const inside = p => {
  const f = path.resolve(root, p)
  if (!existsSync(f)) fail(`no file ${p}`)
  const r = path.relative(realpathSync(root), realpathSync(f))
  if (r.startsWith('..') || path.isAbsolute(r)) fail(`${p} is outside the project`)
  return f
}
const rel = f => path.relative(root, f).split(path.sep).join('/')

/** One view of both compiler generations. */
async function open(file) {
  const req = createRequire(file)
  let pkg
  try { pkg = req.resolve('typescript/package.json') } catch { fail('typescript is not installed in this project') }
  const { version, exports } = JSON.parse(readFileSync(pkg, 'utf8'))
  if (parseInt(version) < 7) {
    const ts = req('typescript')
    const cfg = ts.findConfigFile(path.dirname(file), ts.sys.fileExists)
    let options = { allowJs: true, target: 99, moduleResolution: 100, module: 99 }, files = []
    if (cfg) {
      const p = ts.parseJsonConfigFileContent(ts.readConfigFile(cfg, ts.sys.readFile).config, ts.sys, path.dirname(cfg))
      options = p.options; files = p.fileNames
    } else if (parseInt(version) < 5) options.moduleResolution = 2
    const program = ts.createProgram([...new Set([...files, file])], { ...options, noEmit: true })
    const c = program.getTypeChecker(), sf = program.getSourceFile(file) ?? fail(`${rel(file)} is not part of the program`)
    const nodeAt = pos => {
      let n = sf
      for (;;) { const k = ts.forEachChild(n, x => x.getStart(sf) <= pos && pos < x.getEnd() ? x : undefined); if (!k) return n; n = k }
    }
    const whole = ts.TypeFormatFlags.NoTruncation | ts.TypeFormatFlags.UseAliasDefinedOutsideCurrentScope
    return {
      version, config: cfg, text: sf.text, c,
      // A comment or a keyword has no type; the compiler fails or says `any`.
      typeAt: p => { const n = nodeAt(p); if (n === sf) return; const t = c.getTypeAtLocation(n); return t.intrinsicName === 'error' && !ts.isIdentifier(n) ? undefined : t },
      symbolAt: p => c.getSymbolAtLocation(nodeAt(p)),
      show: (t, f = 0) => c.typeToString(t, undefined, whole | f), expand: ts.TypeFormatFlags.InTypeAlias,
      typeOf: s => (s.flags & ts.SymbolFlags.Value) ? c.getTypeOfSymbolAtLocation(s, sf) : c.getDeclaredTypeOfSymbol(s),
      docs: s => ts.displayPartsToString(s.getDocumentationComment(c)), alias: s => s.flags & ts.SymbolFlags.Alias ? c.getAliasedSymbol(s) : s,
      optional: s => !!(s.flags & ts.SymbolFlags.Optional), isValue: s => !!(s.flags & ts.SymbolFlags.Value), flags: ts.TypeFlags,
      calls: t => c.getSignaturesOfType(t, 0), builds: t => c.getSignaturesOfType(t, 1),
      signature: s => ({ parameters: s.getParameters().map(p => ({ name: p.name, type: c.typeToString(c.getTypeOfSymbolAtLocation(p, sf), undefined, whole) })), returns: c.typeToString(s.getReturnType(), undefined, whole) }),
      inputs: s => s.getParameters().map(p => c.getTypeOfSymbolAtLocation(p, sf)), output: s => s.getReturnType(),
      exports: () => { const m = c.getSymbolAtLocation(sf); return m ? c.getExportsOfModule(m) : [] },
      assignable: (a, b) => c.isTypeAssignableTo ? c.isTypeAssignableTo(a, b) : fail(`TypeScript ${version} cannot answer this; 5.4 or later can`),
      problems: () => [...program.getSyntacticDiagnostics(sf), ...program.getSemanticDiagnostics(sf)].map(d => ({ start: d.start ?? 0, code: d.code, category: ts.DiagnosticCategory[d.category].toLowerCase(), message: ts.flattenDiagnosticMessageText(d.messageText, '\n') })),
      close() {},
    }
  }
  // 7.0 calls the entry point unstable.
  const at = exports['./sync'] ? 'typescript/sync' : 'typescript/unstable/sync'
  const { API, SymbolFlags, TypeFlags, DiagnosticCategory, NodeBuilderFlags } = await import(pathToFileURL(req.resolve(at)).href)
  const api = new API({ cwd: root })
  let cfg
  for (let d = path.dirname(file); ; d = path.dirname(d)) {
    const f = path.join(d, 'tsconfig.json')
    if (existsSync(f)) { cfg = f; break }
    if (d === path.dirname(d)) break
  }
  const snap = api.updateSnapshot(cfg ? { openProjects: [cfg], openFiles: [file] } : { openFiles: [file] })
  const project = snap.getDefaultProjectForFile(file) ?? (cfg && snap.getProject(cfg)) ?? fail(`${rel(file)} is in no TypeScript project`)
  const c = project.checker, sf = project.program.getSourceFile(file) ?? fail(`${rel(file)} is not part of the program`)
  const whole = NodeBuilderFlags.NoTruncation | NodeBuilderFlags.UseAliasDefinedOutsideCurrentScope
  const show = (t, f = 0) => c.typeToString(t, undefined, whole | f)
  return {
    version, config: cfg, text: sf.text, c, show, expand: NodeBuilderFlags.InTypeAlias,
    typeAt: p => {
      // A comment gives the module as a whole; a keyword gives an error type.
      const t = c.getTypeAtPosition(file, p), s = c.getSymbolAtPosition(file, p)
      return s ? (s.id === c.getSymbolAtLocation(sf)?.id ? undefined : t) : t?.intrinsicName === 'error' ? undefined : t
    },
    symbolAt: p => c.getSymbolAtPosition(file, p),
    typeOf: s => (s.flags & SymbolFlags.Value) ? c.getTypeOfSymbol(s) : c.getDeclaredTypeOfSymbol(s),
    docs: s => c.getDocumentationCommentOfSymbol(s), alias: s => s.flags & SymbolFlags.Alias ? c.getAliasedSymbol(s) : s,
    optional: s => !!(s.flags & SymbolFlags.Optional), isValue: s => !!(s.flags & SymbolFlags.Value), flags: TypeFlags,
    calls: t => c.getSignaturesOfType(t, 0), builds: t => c.getSignaturesOfType(t, 1),
    signature: s => ({ parameters: s.getParameters().map(p => ({ name: p.name, type: show(c.getTypeOfSymbol(p)) })), returns: show(c.getReturnTypeOfSignature(s)) }),
    exports: () => { const m = c.getSymbolAtLocation(sf); return m ? c.getExportsOfModule(m) : [] },
    inputs: s => s.getParameters().map(p => c.getTypeOfSymbol(p)), output: s => c.getReturnTypeOfSignature(s),
    assignable: (a, b) => c.isTypeAssignableTo(a, b),
    problems: () => [...project.program.getSyntacticDiagnostics(file), ...project.program.getSemanticDiagnostics(file)].map(d => ({ start: d.pos, code: d.code, category: DiagnosticCategory[d.category].toLowerCase(), message: d.text })),
    close() { api.close() },
  }
}

// Lines and columns count from 1; columns count characters, as elsewhere.
const starts = t => { const v = [0]; for (let i = 0; i < t.length; i++) if (t[i] === '\n') v.push(i + 1); return v }
const place = (text, pos) => { const s = starts(text); let l = s.length - 1; while (l > 0 && s[l] > pos) l--; return { line: l + 1, column: [...text.slice(s[l], pos)].length + 1 } }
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

const commands = {
  async type({ at, members }) {
    const p = split(at), v = await open(p.file)
    try {
      const pos = offset(v.text, p), t = v.typeAt(pos) ?? fail('nothing here has a type'), s = v.symbolAt(pos)
      const type = v.show(t), expanded = v.show(t, v.expand)
      const props = v.c.getPropertiesOfType(t)
      return {
        type, ...(expanded !== type && { expanded }), ...(s && { name: s.name, documentation: v.docs(v.alias(s)) }),
        any: !!(t.flags & v.flags.Any), signatures: v.calls(t).map(v.signature), constructors: v.builds(t).map(v.signature),
        members: props.slice(0, members).map(m => ({ name: m.name, type: v.show(v.typeOf(m)), optional: v.optional(m) })), members_omitted: Math.max(0, props.length - members),
        compiler: v.version,
      }
    } finally { v.close() }
  },
  async exports({ path: p }) {
    const v = await open(inside(p))
    try { return { exports: v.exports().map(s => ({ name: s.name, type: v.show(v.typeOf(v.alias(s)), v.expand), documentation: v.docs(v.alias(s)) })), compiler: v.version } } finally { v.close() }
  },
  async assignable({ from, to }) {
    const a = split(from), b = split(to)
    if (a.file !== b.file) fail('both positions must be in one file; import one type there to compare across files')
    const v = await open(a.file)
    try {
      const x = v.typeAt(offset(v.text, a)) ?? fail('nothing at `from` has a type'), y = v.typeAt(offset(v.text, b)) ?? fail('nothing at `to` has a type')
      return { assignable: v.assignable(x, y), from: v.show(x), to: v.show(y), compiler: v.version }
    } finally { v.close() }
  },
  async diagnostics({ path: p }) {
    const v = await open(inside(p))
    try { return { diagnostics: v.problems().map(({ start, ...d }) => ({ path: p, ...place(v.text, start), ...d })), compiler: v.version } } finally { v.close() }
  },
  /** Names whose type is `any`, where checking silently stops. */
  async any({ path: p }) {
    const v = await open(inside(p))
    try {
      const found = [], word = /[\p{L}_$][\p{L}\p{N}_$]*/gu
      for (const m of v.text.matchAll(word)) {
        const s = v.symbolAt(m.index)
        if (!s || s.name !== m[0]) continue
        const real = v.alias(s)
        if (v.isValue(real) && v.show(v.typeOf(real)) === 'any') found.push({ name: m[0], path: p, ...place(v.text, m.index) })
      }
      return { any: found, compiler: v.version }
    } finally { v.close() }
  },
  /** Functions declared more than once, and declarations that do nothing. */
  async overloads({ path: p }) {
    const v = await open(inside(p))
    try {
      // The start of a function, method or constructor declaration.
      const at = new Map(), head = /^[ \t]*(?:export\s+|default\s+|declare\s+|async\s+|public\s+|private\s+|protected\s+|static\s+|override\s+|abstract\s+)*(?:function\s*\*?\s*)?([\p{L}_$][\p{L}\p{N}_$]*)\s*\??\s*[<(]/gmu
      for (const m of v.text.matchAll(head)) {
        const pos = m.index + m[0].lastIndexOf(m[1], m[0].length - 1), s = v.symbolAt(pos)
        if (!s || s.name !== m[1]) continue
        const t = v.typeOf(s), sigs = t ? v.calls(t) : []
        if (sigs.length < 2) continue
        const key = `${m[1]} ${v.show(t)}`
        const had = at.get(key)
        if (had) had.places.push(pos); else at.set(key, { name: m[1], places: [pos], sigs })
      }
      let checked = true
      const fits = (a, b) => { try { return v.assignable(a, b) } catch { checked = false; return false } }
      const found = []
      for (const { name, places, sigs } of at.values()) {
        // Calls of a function declared elsewhere also look like this.
        if (places.length < 2) continue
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
        found.push({ name, path: p, ...place(v.text, places[0]), overloads: shown, problems })
      }
      return { overloaded: found, ...(!checked && { note: 'finding unreachable overloads needs TypeScript 5.4 or later' }), compiler: v.version }
    } finally { v.close() }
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
