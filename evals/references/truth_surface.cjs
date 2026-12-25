// What the TypeScript compiler says packages export: truth_surface.cjs
// TYPESCRIPT ROOT. Prints what truth_surface.py does: `file line name` for
// each symbol that an entry of a package.json leads to, and for the public
// members of classes, interfaces, enums and object types. Private packages count too.
const ts = require(process.argv[2]), fs = require('fs'), path = require('path'), root = fs.realpathSync(process.argv[3]);
const pkgs = [], code = /\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$/;
(function walk(d) { for (const e of fs.readdirSync(d, { withFileTypes: true })) { if (e.isDirectory()) { if (!/^(node_modules|\.git|dist|\.aperture)$/.test(e.name)) walk(path.join(d, e.name)); } else if (e.name === 'package.json') { try { pkgs.push({ dir: d, v: JSON.parse(fs.readFileSync(path.join(d, e.name), 'utf8')) }); } catch {} } } })(root);
const leaves = v => typeof v === 'string' ? [v] : Array.isArray(v) ? v.flatMap(leaves) : v && typeof v === 'object' ? Object.values(v).flatMap(leaves) : [];
const file = b => [b, ...['.ts', '.tsx', '.d.ts', '.mts', '.js', '.jsx', '.mjs', '/index.ts', '/index.tsx', '/index.js'].map(e => b + e)].find(f => code.test(f) && fs.existsSync(f) && fs.statSync(f).isFile());
const stem = p => p.replace(/(\.d)?\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$/, '');
const source = (dir, p) => { const b = p.replace(/^\.\//, ''); const all = [p]; const m = b.match(/^(dist|build|lib)\/(?:(?:esm|cjs|types)\/)?(.*)$/); if (m) all.unshift('src/' + stem(m[2]), stem(m[2])); return all.map(x => file(path.join(dir, x)) || file(stem(path.join(dir, x)))).find(Boolean); };
const entries = p => { const e = p.v.exports; const o = e == null ? { '.': [p.v.source, p.v.types, p.v.module, p.v.main].filter(Boolean) } : typeof e === 'object' && Object.keys(e).some(k => k[0] === '.') ? e : { '.': e };
  // `./*` stands for each file that fits.
  const each = (dir, t) => { const [a, z] = t.replace(/^\.\//, '').split('*'), out = []; (function walk(d) { if (fs.existsSync(d)) for (const e of fs.readdirSync(d, { withFileTypes: true })) { const f = path.join(d, e.name); if (e.isDirectory()) { if (e.name !== 'node_modules') walk(f); } else { const r = path.relative(dir, f); if (r.startsWith(a) && r.endsWith(z) && code.test(r) && !/\.(test|spec)\./.test(r)) out.push([r.slice(a.length, r.length - z.length), f]); } } })(path.join(dir, path.dirname(a + 'x'))); return out; };
  const stars = Object.entries(o).filter(([k, v]) => k.includes('*') && leaves(v)[0]).flatMap(([k, v]) => each(p.dir, leaves(v)[0]).map(([m, f]) => [k.replace('*', m), f]));
  return stars.concat(Object.entries(o).filter(([k]) => !k.includes('*')).map(([k, v]) => [k, ...new Map(leaves(v).filter(x => code.test(x) || !/\.\w+$/.test(x)).map(x => source(p.dir, x)).filter(Boolean).sort((a, b) => b.includes('.d.') - a.includes('.d.')).reverse().map(f => [stem(f), f])).values()]).filter(x => x[1])); };
for (const p of pkgs) p.entries = entries(p);
const byName = new Map(pkgs.filter(p => p.v.name).map(p => [p.v.name, p]));
const files = [...new Set(pkgs.flatMap(p => p.entries.flatMap(e => e.slice(1))))];
const opts = { allowJs: true, jsx: ts.JsxEmit.Preserve, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, target: ts.ScriptTarget.ESNext, noEmit: true, types: [], noLib: true };
const host = ts.createCompilerHost(opts);
host.resolveModuleNames = (names, from) => names.map(n => {
  const parts = n.split('/'), name = n[0] === '@' ? parts.slice(0, 2).join('/') : parts[0], p = n[0] === '.' ? null : byName.get(name);
  if (p) { const sub = '.' + n.slice(name.length), hit = p.entries.find(e => e[0] === sub); if (hit) return { resolvedFileName: hit[1], extension: path.extname(hit[1]) }; }
  const r = ts.resolveModuleName(n, from, opts, host).resolvedModule; return r && !r.resolvedFileName.includes('node_modules') ? r : undefined; });
const program = ts.createProgram(files, opts, host), c = program.getTypeChecker(), out = new Set(), seen = new Set();
const say = (d, name) => { const f = d.getSourceFile(); if (f.fileName.startsWith(root + '/')) out.add([f.fileName.slice(root.length + 1), f.getLineAndCharacterOfPosition(d.getStart()).line + 1, name].join('\t')); };
const parts = t => { if (ts.isTypeLiteralNode(t)) for (const m of t.members) if (m.name && !ts.isComputedPropertyName(m.name)) say(m, m.name.getText()); ts.forEachChild(t, x => { if (!ts.isBlock(x)) parts(x); }); };
const visit = s => {
  if (s.flags & ts.SymbolFlags.Alias) s = c.getAliasedSymbol(s);
  if (seen.has(s)) return; seen.add(s);
  for (const d of s.declarations || []) {
    if (ts.isSourceFile(d)) { for (const x of c.getExportsOfModule(s)) visit(x); continue; }
    const n = d.name && ts.isIdentifier(d.name) ? d.name.text : ts.isExportAssignment(d) || ts.isBinaryExpression(d) || ts.isPropertyAccessExpression(d) ? null : 'default';
    if (n) say(d, n);
    if (ts.isClassLike(d) || ts.isInterfaceDeclaration(d) || ts.isEnumDeclaration(d)) for (const m of d.members) {
      const flags = ts.getCombinedModifierFlags(m); if (flags & (ts.ModifierFlags.Private | ts.ModifierFlags.Protected)) continue;
      if (ts.isConstructorDeclaration(m)) { for (const p of m.parameters) if (ts.isParameterPropertyDeclaration(p, m) && !(ts.getCombinedModifierFlags(p) & (ts.ModifierFlags.Private | ts.ModifierFlags.Protected))) say(p, p.name.text); say(m, 'constructor'); }
      else if (m.name && !ts.isComputedPropertyName(m.name) && !ts.isPrivateIdentifier(m.name)) say(m, m.name.getText());
      if (m.type && !ts.isFunctionLike(m)) parts(m.type);
    }
    // The parts of a type that is written out: `type A = { x: X } & B`.
    if (ts.isTypeAliasDeclaration(d)) parts(d.type);
    if (ts.isModuleDeclaration(d)) for (const x of c.getExportsOfModule(s)) visit(x);
  }
};
for (const f of files) { const sf = program.getSourceFile(f), s = sf && c.getSymbolAtLocation(sf); if (s) for (const x of c.getExportsOfModule(s)) visit(x); }
console.log([...out].sort().join('\n'));
