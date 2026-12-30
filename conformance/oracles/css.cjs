// What Lightning CSS and Node say about the cases: css.cjs LIGHTNINGCSS
// PROJECT. The compiler says which classes a file has, what each composes and
// what its rules contain. The scripts are run, with style sheets that note
// which class is asked for where. Rules stand on lines of their own.
const [, , lightning, root] = process.argv
const css = require(lightning), path = require('path'), fs = require('fs'), { registerHooks } = require('module'), { pathToFileURL, fileURLToPath } = require('url')
const out = new Set(), rel = f => path.relative(root, f), read = f => fs.readFileSync(f, 'utf8')
const all = fs.readdirSync(root, { recursive: true }).map(f => path.join(root, f)).filter(f => fs.statSync(f).isFile())
const caseOf = f => rel(f).split(path.sep)[0]
const say = (f, facet, place, what, answers) => out.add([caseOf(f), facet, place, what, [...new Set(answers)].sort().join(' ')].join('\t'))
// Neither tool gives the column of a name, so it is looked up in its line.
const column = (f, line, name, from = 0) => { const t = read(f).split('\n')[line - 1]; const m = [...t.matchAll(new RegExp(`(?<![\\w-])${name}(?![\\w-])`, 'g'))].find(m => m.index >= from); if (!m) throw Error(`${rel(f)}:${line} has no ${name}`); return m.index }

const sheets = new Map()
for (const f of all.filter(f => f.endsWith('.css'))) {
  const module = f.endsWith('.module.css'), s = { module, classes: [], properties: [], keyframes: [], uses: [], imports: [], declares: [], exports: {} }
  const classes = parts => parts.flatMap(p => p.type === 'class' ? [p.name] : p.type === 'pseudo-class' && p.kind !== 'global' ? (p.selectors ?? (p.selector ? [p.selector] : [])).flatMap(classes) : [])
  let line = 0
  const r = css.transform({ filename: rel(f), code: fs.readFileSync(f), cssModules: true, visitor: {
    Rule(r) {
      if (r.value.loc) line = r.value.loc.line + 1
      if (r.type === 'import') s.imports.push([line, r.value.url])
      if (r.type === 'keyframes') s.keyframes.push([line, r.value.name.value])
      if (r.type !== 'style') return
      const named = new Set(r.value.selectors.flatMap(classes))
      for (const n of named) s.classes.push([line, n])
      const alone = r.value.selectors.length === 1 && r.value.selectors[0].length === 1 && named.size === 1
      for (const d of [...r.value.declarations.declarations, ...r.value.declarations.importantDeclarations]) for (const n of named) s.declares.push([d.property === 'custom' || d.property === 'unparsed' ? null : d.property, `${line}:${n}`, alone])
      for (const d of [...r.value.declarations.declarations, ...r.value.declarations.importantDeclarations]) {
        if (d.property === 'custom' && d.value.name.startsWith('--')) s.properties.push([line, d.value.name])
        if (d.property === 'composes') { const l = d.value.loc.line; if (d.value.from?.type === 'file') s.imports.push([l, d.value.from.value]); for (const n of d.value.names) s.uses.push(['class', l, n, d.value.from?.value]) }
        for (const a of d.property === 'animation' ? d.value.map(a => a.name) : d.property === 'animation-name' ? d.value : []) if (a.type === 'ident') s.uses.push(['keyframes', line, a.value])
      }
    },
    Variable(v) { s.uses.push(['property', line, v.name.ident]) },
  } })
  s.exports = r.exports
  sheets.set(f, s)
}
const at = (f, v, n) => v.filter(x => x[1] === n).map(x => `${rel(f)}:${x[0]}`)
const same = f => [...sheets].filter(([g]) => caseOf(g) === caseOf(f))
for (const [f, s] of sheets) {
  const def = (line, name, kind, known) => { const p = `${rel(f)}:${line}:${name}`; say(f, 'def', p, name, [kind]); if (known) say(f, 'in', p, name, [`${rel(f)}:${line}`]) }
  // A page can use the classes of a file that is no module.
  for (const [l, n] of s.classes) { if (s.module && !(n in s.exports)) throw Error(`${rel(f)}:${l}: ${n} is not exported`); def(l, n, 'selector', s.module) }
  for (const [l, n] of s.properties) def(l, n, 'custom_property', true)
  for (const [l, n] of s.keyframes) def(l, n, 'keyframes', true)
  for (const [l, to] of s.imports) say(f, 'import', `${rel(f)}:${l}`, to, [rel(path.join(path.dirname(f), to))])
  for (const p of new Set(s.declares.map(d => d[0]))) if (['font-weight', 'outline'].includes(p)) {
    const v = s.declares.filter(d => d[0] === p)
    say(f, 'declares', `${rel(f)}:${p}`, p, v.map(d => `${rel(f)}:${d[1]}`))
    if (v.some(d => d[2])) say(f, 'shaped', `${rel(f)}:${p}`, p, v.filter(d => d[2]).map(d => `${rel(f)}:${d[1].split(':')[0]}`))
  }
  for (const [kind, l, n, from] of s.uses) {
    const c = kind === 'class' ? read(f).split('\n')[l - 1].indexOf('composes') : kind === 'keyframes' ? read(f).split('\n')[l - 1].indexOf('animation') : read(f).split('\n')[l - 1].indexOf('var(')
    const g = from ? path.join(path.dirname(f), from) : f, t = sheets.get(g)
    // Custom properties belong to the whole page.
    const to = kind === 'class' ? at(g, t.classes, n) : kind === 'keyframes' ? at(f, s.keyframes, n) : same(f).flatMap(([g, t]) => at(g, t.properties, n))
    const p = `${rel(f)}:${l}:${column(f, l, n, c)}`
    say(f, 'use', p, n, to.length ? to : ['nothing']); say(f, 'in', p, n, [`${rel(f)}:${l}`])
  }
}

const asked = (f, name) => {
  const m = new Error().stack.split('\n').map(l => /\(?(file:.*?\.[mj]?[tj]s):(\d+):(\d+)\)?$/.exec(l)).find(m => m && !m[1].endsWith('.css'))
  if (!m) return
  const from = fileURLToPath(m[1]), p = `${rel(from)}:${m[2]}:${column(from, m[2], name, m[3] - 1)}`
  const to = at(f, sheets.get(f).classes, name); say(from, 'use', p, name, to.length ? to : ['nothing']); say(from, 'in', p, name, [])
  // What it was asked of is the sheet itself.
  const object = /import (\w+) from/.exec(read(from))[1], line = read(from).split('\n')[m[2] - 1]
  say(from, 'use', `${rel(from)}:${m[2]}:${line.lastIndexOf(object, m[3] - 1)}`, object, [`${rel(f)}:1`])
}
globalThis.sheet = f => new Proxy({}, { get: (_, n) => { if (typeof n === 'string') asked(f, n); return n } })
registerHooks({
  resolve(s, c, next) {
    const r = next(s, c), from = c.parentURL?.startsWith('file:') && fileURLToPath(c.parentURL)
    if (from && all.includes(from)) { const l = read(from).split('\n').findIndex(l => l.includes(`'${s}'`)) + 1; say(from, 'import', `${rel(from)}:${l}`, s, [rel(fileURLToPath(r.url))]) }
    return r
  },
  load(url, c, next) { return url.endsWith('.css') ? { format: 'module', shortCircuit: true, source: `export default globalThis.sheet(${JSON.stringify(fileURLToPath(url))})` } : next(url, c) },
})
const log = console.log
;(async () => {
  console.log = () => {}
  for (const f of all.filter(f => f.endsWith('.ts'))) {
    // A script says which custom properties it sets or reads in its texts.
    read(f).split('\n').forEach((t, i) => { for (const m of t.matchAll(/(?<=['(])--[\w-]+/g)) { const p = `${rel(f)}:${i + 1}:${m.index}`, to = same(f).flatMap(([g, s]) => at(g, s.properties, m[0])); say(f, 'use', p, m[0], to.length ? to : ['nothing']); say(f, 'in', p, m[0], []) } })
    await import(pathToFileURL(f))
  }
  log([...out].sort().join('\n'))
})()
