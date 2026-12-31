/* ==== views: architecture, modules, data, interfaces, screens ==== */
const VB_UI_ROLES = META.uiRoles || [];
const vbModules = () => BLUEPRINT.modules || [];
const vbModBy = id => vbModules().find(m => m.id === id);
let VB_SVG_N = 0;

/* ---- generic layered graph (SVG) -----------------------------------------
   nodes: [{ id, label, sub, rank, color }]  edges: [[fromId, toId]]
   dir 'down' ranks are rows, 'right' ranks are columns. */
function vbGraph(nodes, edges, o) {
  o = Object.assign({ dir: 'down', w: 176, h: 56, gm: 64, gc: 22, pad: 16, rankLabels: null }, o || {});
  const down = o.dir === 'down';
  const ranks = [...new Set(nodes.map(n => n.rank))].sort((a, b) => a - b);
  const byRank = ranks.map(r => nodes.filter(n => n.rank === r));
  const cross = down ? o.w : o.h, main = down ? o.h : o.w;
  const maxN = Math.max(1, ...byRank.map(a => a.length));
  const crossLen = maxN * cross + (maxN - 1) * o.gc;
  const lab = o.rankLabels ? (down ? 128 : 26) : 0;
  const pos = {};
  byRank.forEach((arr, ri) => {
    const len = arr.length * cross + (arr.length - 1) * o.gc;
    arr.forEach((n, i) => {
      const c = (crossLen - len) / 2 + i * (cross + o.gc), m = ri * (main + o.gm);
      pos[n.id] = down ? { x: o.pad + lab + c, y: o.pad + m } : { x: o.pad + m, y: o.pad + lab + c };
    });
  });
  const mainLen = ranks.length * main + (ranks.length - 1) * o.gm;
  const W = down ? o.pad * 2 + lab + crossLen : o.pad * 2 + mainLen;
  const H = down ? o.pad * 2 + mainLen : o.pad * 2 + lab + crossLen;
  const mid = 'vb-arr-' + (++VB_SVG_N);
  const rankOf = {}; nodes.forEach(n => { rankOf[n.id] = ranks.indexOf(n.rank); });
  const path = (a, b) => {
    const A = pos[a], B = pos[b]; if (!A || !B) return '';
    let x1, y1, x2, y2;
    if (rankOf[a] === rankOf[b]) {
      if (down) { const r = A.x < B.x; x1 = r ? A.x + o.w : A.x; x2 = r ? B.x : B.x + o.w; y1 = A.y + o.h / 2; y2 = B.y + o.h / 2; return 'M' + x1 + ' ' + y1 + ' L' + x2 + ' ' + y2; }
      const r = A.y < B.y; y1 = r ? A.y + o.h : A.y; y2 = r ? B.y : B.y + o.h; x1 = A.x + o.w / 2; x2 = B.x + o.w / 2; return 'M' + x1 + ' ' + y1 + ' L' + x2 + ' ' + y2;
    }
    const fwd = rankOf[a] < rankOf[b];
    if (down) {
      x1 = A.x + o.w / 2; y1 = fwd ? A.y + o.h : A.y; x2 = B.x + o.w / 2; y2 = fwd ? B.y : B.y + o.h;
      const d = (y2 - y1) / 2; return 'M' + x1 + ' ' + y1 + ' C' + x1 + ' ' + (y1 + d) + ' ' + x2 + ' ' + (y2 - d) + ' ' + x2 + ' ' + y2;
    }
    y1 = A.y + o.h / 2; x1 = fwd ? A.x + o.w : A.x; y2 = B.y + o.h / 2; x2 = fwd ? B.x : B.x + o.w;
    const d = (x2 - x1) / 2; return 'M' + x1 + ' ' + y1 + ' C' + (x1 + d) + ' ' + y1 + ' ' + (x2 - d) + ' ' + y2 + ' ' + x2 + ' ' + y2;
  };
  const labels = o.rankLabels ? ranks.map((r, ri) => down
    ? '<text class="vb-rl" x="' + o.pad + '" y="' + (o.pad + ri * (main + o.gm) + o.h / 2 + 4) + '">' + esc(o.rankLabels[r] || '') + '</text>'
    : '<text class="vb-rl" x="' + (o.pad + ri * (main + o.gm)) + '" y="' + (o.pad + 12) + '">' + esc(o.rankLabels[r] || '') + '</text>').join('') : '';
  const cut = (s, n) => { s = String(s || ''); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
  return '<svg class="vb-svg" width="' + W + '" height="' + H + '" viewBox="0 0 ' + W + ' ' + H + '" role="img" aria-label="' + esc(o.label || 'Diagram') + '">' +
    '<defs><marker id="' + mid + '" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" class="vb-arrowhead"/></marker></defs>' +
    labels + edges.map(([a, b]) => '<path class="vb-e" data-from="' + esc(a) + '" data-to="' + esc(b) + '" d="' + path(a, b) + '" marker-end="url(#' + mid + ')"/>').join('') +
    nodes.map(n => { const p = pos[n.id]; return '<g class="vb-n" data-node="' + esc(n.id) + '" transform="translate(' + p.x + ' ' + p.y + ')"' + (o.clickable ? ' tabindex="0" role="button"' : '') + '><title>' + esc(n.title || n.label) + '</title>' +
      '<rect width="' + o.w + '" height="' + o.h + '" rx="10"/><rect class="vb-stripe" width="5" height="' + o.h + '" rx="2" style="fill:var(' + (n.color || '--accent') + ')"/>' +
      '<text class="vb-nl" x="14" y="' + (n.sub ? 23 : o.h / 2 + 5) + '">' + esc(cut(n.label, 22)) + '</text>' + (n.sub ? '<text class="vb-ns" x="14" y="41">' + esc(cut(n.sub, 28)) + '</text>' : '') + '</g>'; }).join('') + '</svg>';
}

const VB_LAYER_ORDER = ['Client', 'Interface', 'Domain module', 'Infrastructure', 'Shared'];
const VB_LAYER_COLOR = { 'Client': '--r-fe', 'Interface': '--r-adm', 'Domain module': '--r-be', 'Infrastructure': '--r-data', 'Shared': '--r-leg' };
function vbLayers() {
  const seen = [...new Set(vbModules().map(m => m.layer))];
  return VB_LAYER_ORDER.filter(l => seen.includes(l)).concat(seen.filter(l => !VB_LAYER_ORDER.includes(l)));
}
const vbEdges = () => vbModules().flatMap(m => (m.uses || []).filter(u => vbModBy(u)).map(u => [m.id, u]));
const vbModTasks = m => m.folder ? ALL.filter(t => t.files.some(f => f.startsWith(m.folder) || m.folder.startsWith(f))) : [];

/* ============================================================ architecture */
function vbArchDraw(el) {
  const layers = vbLayers();
  const nodes = vbModules().map(m => ({ id: m.id, label: m.n, sub: m.folder, rank: layers.indexOf(m.layer), color: VB_LAYER_COLOR[m.layer] || '--accent', title: m.n + ' — ' + m.does }));
  const rankLabels = {}; layers.forEach((l, i) => { rankLabels[i] = l; });
  const envs = BLUEPRINT.envs || [];
  const br = META.branches || { main: 'main', dev: 'dev', work: ['feature/', 'hotfix/', 'bug/'] };
  const q = META.quality || {};

  el.innerHTML =
    '<div class="sec-h"><h2>System map</h2><p>Every module of the modular monolith, grouped by layer. An arrow means "may call through its port". Anything not drawn here is a forbidden import.</p></div>' +
    '<div class="vb-scroll card">' + (nodes.length ? vbGraph(nodes, vbEdges(), { dir: 'down', gc: 56, rankLabels, label: 'System map' }) : '<p class="empty">No modules defined.</p>') + '</div>' +

    '<div class="sec-h"><h2>Environments and stages</h2><p>The same images move left to right. Each stage ends with a gate (see the Roadmap go-live list).</p></div>' +
    '<div class="vb-pipe">' + (STAGES || []).map((s, i) => {
      const es = envs.filter(e => e[1] === s.id);
      return (i ? '<div class="vb-pipe-arrow" aria-hidden="true">→</div>' : '') + '<div class="card vb-stage"><h3><span class="badge b-ph">' + esc(s.id) + '</span>' + esc(s.n) + '</h3><p>' + esc(s.goal) + '</p>' +
        es.map(e => '<div class="vb-env"><b class="mono">' + esc(e[0]) + '</b><dl class="kv"><dt>Where</dt><dd>' + esc(e[2]) + '</dd><dt>Data</dt><dd>' + esc(e[3]) + '</dd><dt>Access</dt><dd>' + esc(e[4]) + '</dd><dt>Deploy</dt><dd class="mono" style="font-size:12px">' + esc(e[5]) + '</dd></dl></div>').join('') +
        '<p class="pl-note">Exit: ' + esc((s.exit || []).join(' · ')) + '</p></div>';
    }).join('') + '</div>' +

    '<div class="two"><div class="card"><h3>Branch strategy</h3><div class="vb-branches">' +
      '<div class="vb-br vb-br-main"><b>' + esc(br.main) + '</b><small>protected, all gates run</small></div><div class="vb-br-arr">←</div>' +
      '<div class="vb-br-work">' + (br.work || []).map(w => '<div class="vb-br"><b>' + esc(w) + '</b></div>').join('') + '</div></div>' +
      '<p class="pl-note">One task is one branch, cut from ' + esc(br.main) + ' and merged back when its gates are green.</p></div>' +
    '<div class="card"><h3>Quality gates</h3><div class="big">' +
      '<div><b>≥ ' + esc(q.coverage != null ? q.coverage : '—') + '%</b><span>test coverage and edge cases</span></div>' +
      '<div><b>≥ ' + esc(q.security != null ? q.security : '—') + '%</b><span>security tests coverage</span></div>' +
      '<div><b>TDD</b><span>failing test first, always</span></div><div><b>E2E</b><span>same spec on mock and real</span></div></div>' +
      '<p class="pl-note">A merge into ' + esc(br.main) + ' fails below these numbers.</p></div></div>' +

    '<div class="sec-h"><h2>Stack</h2><p>Each choice, with the reason it beats the alternative.</p></div>' +
    '<div class="tblwrap"><table><thead><tr><th>Area</th><th>Choice</th><th>Why</th><th>Alternative</th></tr></thead><tbody>' +
      (BLUEPRINT.stack || []).map(s => '<tr><td><b>' + esc(s[0]) + '</b></td><td>' + esc(s[1]) + '</td><td>' + esc(s[2]) + '</td><td>' + esc(s[3]) + '</td></tr>').join('') + '</tbody></table></div>' +
    '<div class="sec-h"><h2>Decisions that shape everything</h2></div>' +
    '<div class="grid">' + (BLUEPRINT.adrs || []).map((a, i) => '<div class="card"><h3><span class="badge">ADR-' + pad2(i + 1) + '</span>' + esc(a[0]) + '</h3><p>' + esc(a[1]) + '</p></div>').join('') + '</div>' +
    '<div class="globalrules"><b>Global rules — attached to every generated prompt</b><ol>' + GLOBAL_RULES.map(r => '<li>' + esc(r) + '</li>').join('') + '</ol></div>' +
    '<div class="sec-h"><h2>Rules that keep it simple</h2><p>Each rule is enforced by a test, a lint rule or a CI check.</p></div>' +
    '<div class="grid">' + (BLUEPRINT.rules || []).map(r => '<div class="card"><p>' + esc(r) + '</p></div>').join('') + '</div>' +
    '<div class="sec-h"><h2>Parked and out of scope</h2></div>' +
    '<div class="two"><div class="card"><h3>Parked</h3><ul class="plain-ul">' + (META.parked || []).map(x => '<li>' + esc(x) + '</li>').join('') + '</ul></div>' +
    '<div class="card"><h3>Non-goals</h3><ul class="plain-ul">' + (META.nonGoals || []).map(x => '<li>' + esc(x) + '</li>').join('') + '</ul></div></div>' +
    '<div class="sec-h"><h2>Definition of done for every task</h2></div>' +
    '<div class="grid">' + (BLUEPRINT.dod || []).map(x => '<div class="card"><p>' + esc(x) + '</p></div>').join('') + '</div>';
}

RENDER.architecture = function (el) {
  el.innerHTML = '<div class="view" id="vb-arch-main"></div><div class="view" id="arch-appendix"></div>';
  vbArchDraw($('#vb-arch-main')); renderAppendix($('#arch-appendix'));
};

/* ================================================================= modules */
RENDER.modules = function (el) {
  const mods = vbModules();
  if (!mods.length) { el.innerHTML = '<p class="empty">No modules defined.</p>'; return; }
  const layers = vbLayers();
  const usedBy = id => mods.filter(m => (m.uses || []).includes(id));
  const modChip = id => vbModBy(id) ? '<a class="tchip" href="#mod-' + esc(id) + '">' + esc(vbModBy(id).n) + '</a>' : '<span class="tchip">' + esc(id) + '</span>';
  const nodes = mods.map(m => ({ id: m.id, label: m.n, sub: m.layer, rank: layers.indexOf(m.layer), color: VB_LAYER_COLOR[m.layer] || '--accent', title: m.does }));
  el.innerHTML =
    '<div class="sec-h"><h2>Modules</h2><p>' + mods.length + ' modules of one modular monolith. Each owns its folder and its tables; other modules reach it only through its port. The split line says how it becomes a microservice when the product scales.</p></div>' +
    '<div class="sec-h"><h2 style="font-size:17px">Request route</h2><p>Left to right: where a request enters and every module it may pass through. Click a box to jump to its card.</p></div>' +
    '<div class="vb-scroll card">' + vbGraph(nodes, vbEdges(), { dir: 'right', w: 168, h: 56, gm: 64, gc: 34, label: 'Request route', clickable: true, rankLabels: Object.fromEntries(layers.map((l, i) => [i, l])) }) + '</div>' +
    '<div class="vb-modgrid">' + mods.map(m => {
      const ts = vbModTasks(m);
      return '<div class="card vb-mod" id="mod-' + esc(m.id) + '" style="--c:var(' + (VB_LAYER_COLOR[m.layer] || '--accent') + ')">' +
        '<h3 class="mono" style="font-size:15px">' + esc(m.n) + '<span class="badge">' + esc(m.layer) + '</span><span class="badge b-ph">' + esc(m.phase) + '</span></h3>' +
        '<p class="mono small muted">' + esc(m.folder || '') + '</p><p>' + esc(m.does) + '</p>' +
        '<dl class="kv"><dt>Owns</dt><dd>' + ((m.owns || []).map(t => '<button class="tchip" data-vb-table="' + esc(t) + '">' + esc(t) + '</button>').join(' ') || '<span class="muted">no tables</span>') + '</dd>' +
        '<dt>Exposes</dt><dd>' + ((m.exposes || []).map(apiChip).join(' ') || '<span class="muted">nothing public</span>') + '</dd>' +
        '<dt>Uses</dt><dd>' + ((m.uses || []).map(modChip).join(' ') || '<span class="muted">nothing</span>') + '</dd>' +
        '<dt>Used by</dt><dd>' + (usedBy(m.id).map(x => modChip(x.id)).join(' ') || '<span class="muted">entry point</span>') + '</dd>' +
        '<dt>Scaling</dt><dd>' + esc(m.scaling || '') + '</dd>' +
        '<dt>Split</dt><dd>' + esc(m.split || '') + '</dd>' +
        '<dt>Tasks</dt><dd>' + (ts.map(t => chipGo(t.k)).join(' ') || '<span class="muted">none write here</span>') + '</dd></dl></div>';
    }).join('') + '</div>' +
    '<div class="sec-h"><h2 style="font-size:17px">Dependency matrix</h2><p>Row may call column. Every empty cell is a forbidden import; a lint rule should fail on it.</p></div>' +
    '<div class="tblwrap"><table class="vb-matrix"><thead><tr><th>uses →</th>' + mods.map(m => '<th title="' + esc(m.n) + '">' + esc(m.id) + '</th>').join('') + '<th>uses</th></tr></thead><tbody>' +
      mods.map(r => '<tr><td><b>' + esc(r.n) + '</b></td>' + mods.map(c => '<td class="' + (r.id === c.id ? 'vb-self' : (r.uses || []).includes(c.id) ? 'vb-yes' : 'vb-no') + '">' + (r.id === c.id ? '·' : (r.uses || []).includes(c.id) ? '✓' : '') + '</td>').join('') + '<td class="mono">' + (r.uses || []).length + '</td></tr>').join('') +
      '<tr><td><b>used by</b></td>' + mods.map(c => '<td class="mono">' + usedBy(c.id).length + '</td>').join('') + '<td></td></tr></tbody></table></div>';
  el.addEventListener('click', e => {
    const n = e.target.closest('.vb-n[data-node]');
    if (n) { const c = document.getElementById('mod-' + n.dataset.node); if (c) { c.scrollIntoView({ behavior: 'smooth', block: 'center' }); c.classList.add('vb-flash'); setTimeout(() => c.classList.remove('vb-flash'), 1400); } return; }
    const tb = e.target.closest('[data-vb-table]'); if (tb) { location.hash = 'schema'; setTimeout(() => vbSchemaFocus(tb.dataset.vbTable), 80); }
  });
  el.addEventListener('keydown', e => { if ((e.key === 'Enter' || e.key === ' ') && e.target.closest('.vb-n')) { e.preventDefault(); e.target.dispatchEvent(new MouseEvent('click', { bubbles: true })); } });
};

/* ==================================================================== data */
function vbParseCol(s) {
  const p = String(s).split(' ');
  const o = { n: p[0], t: p[1] || '', pk: 0, u: 0, nl: 0, fk: null };
  for (let i = 2; i < p.length; i++) {
    if (p[i] === 'pk') o.pk = 1; else if (p[i] === 'u') o.u = 1; else if (p[i] === 'n') o.nl = 1;
    else if (p[i] === 'fk' || p[i] === 'ref') o.fk = p[++i];
  }
  return o;
}
const VB_TABLES = Object.entries(BLUEPRINT.schema || {}).flatMap(([g, o]) => Object.entries(o.t).map(([n, cols]) => ({ id: g + '.' + n, g, n, cols: cols.map(vbParseCol) })));
const VB_TBY = Object.fromEntries(VB_TABLES.map(t => [t.id, t]));
const VB_FKS = VB_TABLES.flatMap(t => t.cols.map((c, i) => c.fk ? { from: t.id, col: i, to: c.fk } : null).filter(Boolean));
const vbNeighbors = id => new Set([id, ...VB_FKS.filter(f => f.from === id).map(f => f.to), ...VB_FKS.filter(f => f.to === id).map(f => f.from)]);
const vbTableTasks = id => ALL.filter(t => t.tables.includes(id));
const VBS = { view: 'cards', tag: '', q: '', sel: '' };

function vbFocusSet() {
  if (VBS.sel) return vbNeighbors(VBS.sel);
  if (VBS.tag) { const s = new Set(); ((BLUEPRINT.dataTags || {})[VBS.tag] || []).forEach(id => vbNeighbors(id).forEach(x => s.add(x))); return s; }
  return null;
}
const vbMatches = t => !VBS.q || t.id.toLowerCase().includes(VBS.q) || t.cols.some(c => c.n.toLowerCase().includes(VBS.q));

function vbErSvg() {
  const groups = [...new Set(VB_TABLES.map(t => t.g))];
  const TW = 250, GX = 130, P = 20, HD = 28, ROW = 20, GAP = 28, GH = 30;
  const pos = {}; let H = 0;
  groups.forEach((g, gi) => {
    let y = P + GH;
    VB_TABLES.filter(t => t.g === g).forEach(t => { const h = HD + t.cols.length * ROW + 6; pos[t.id] = { x: P + gi * (TW + GX), y, h }; y += h + GAP; });
    H = Math.max(H, y);
  });
  const W = P * 2 + groups.length * TW + (groups.length - 1) * GX + 70;
  const mid = 'vb-er-' + (++VB_SVG_N);
  const lines = VB_FKS.map(f => {
    const A = pos[f.from], B = pos[f.to]; if (!A || !B) return '';
    const y1 = A.y + HD + f.col * ROW + ROW / 2, y2 = B.y + HD / 2;
    let d;
    if (B.x > A.x) { const x1 = A.x + TW, x2 = B.x, c = (x2 - x1) / 2; d = 'M' + x1 + ' ' + y1 + ' C' + (x1 + c) + ' ' + y1 + ' ' + (x2 - c) + ' ' + y2 + ' ' + x2 + ' ' + y2; }
    else if (B.x < A.x) { const x1 = A.x, x2 = B.x + TW, c = (x1 - x2) / 2; d = 'M' + x1 + ' ' + y1 + ' C' + (x1 - c) + ' ' + y1 + ' ' + (x2 + c) + ' ' + y2 + ' ' + x2 + ' ' + y2; }
    else { const x = A.x + TW, out = 30 + Math.min(60, Math.abs(y1 - y2) / 4); d = 'M' + x + ' ' + y1 + ' C' + (x + out) + ' ' + y1 + ' ' + (x + out) + ' ' + y2 + ' ' + x + ' ' + y2; }
    return '<path class="vb-fk" data-from="' + esc(f.from) + '" data-to="' + esc(f.to) + '" d="' + d + '" marker-end="url(#' + mid + ')"/><circle class="vb-fkdot" data-from="' + esc(f.from) + '" data-to="' + esc(f.to) + '" cx="' + (B.x < A.x ? A.x : A.x + TW) + '" cy="' + y1 + '" r="3"/>';
  }).join('');
  const boxes = VB_TABLES.map(t => {
    const p = pos[t.id];
    return '<g class="vb-ert" data-t="' + esc(t.id) + '" transform="translate(' + p.x + ' ' + p.y + ')" tabindex="0" role="button"><title>' + esc(t.id) + '</title>' +
      '<rect class="vb-erbox" width="' + TW + '" height="' + p.h + '" rx="8"/><rect class="vb-erhd" width="' + TW + '" height="' + HD + '" rx="8"/><rect class="vb-erhd" y="' + (HD - 8) + '" width="' + TW + '" height="8"/>' +
      '<text class="vb-ertn" x="10" y="19">' + esc(t.n) + '</text>' +
      t.cols.map((c, i) => { const y = HD + i * ROW + 14; return '<text class="vb-erk ' + (c.pk ? 'pk' : c.fk ? 'fk' : '') + '" x="10" y="' + y + '">' + (c.pk ? 'PK' : c.fk ? 'FK' : c.u ? 'U' : '') + '</text><text class="vb-erc" x="36" y="' + y + '">' + esc(c.n + (c.nl ? '?' : '')) + '</text><text class="vb-ert2" x="' + (TW - 10) + '" y="' + y + '" text-anchor="end">' + esc(c.t) + '</text>'; }).join('') + '</g>';
  }).join('');
  const glabels = groups.map((g, gi) => '<text class="vb-erg" x="' + (P + gi * (TW + GX)) + '" y="' + (P + 12) + '">' + esc(g) + '</text>').join('');
  return '<svg class="vb-svg vb-er" width="' + W + '" height="' + H + '" viewBox="0 0 ' + W + ' ' + H + '" role="img" aria-label="Entity relationship diagram"><defs><marker id="' + mid + '" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" class="vb-arrowhead"/></marker></defs>' + glabels + lines + boxes + '</svg>';
}
function vbSchemaApply() {
  const el = $('#v-schema'); if (!el) return;
  const focus = vbFocusSet();
  const vis = t => (!focus || focus.has(t.id)) && vbMatches(t);
  $$('.vb-dtbl', el).forEach(c => { const t = VB_TBY[c.dataset.t]; c.hidden = !vis(t); c.classList.toggle('hl', VBS.sel === t.id); });
  $$('.sgroup', el).forEach(g => { g.hidden = !$$('.vb-dtbl:not([hidden])', g).length; });
  $$('.vb-ert', el).forEach(g => { const t = VB_TBY[g.dataset.t]; g.classList.toggle('vb-dim', !vis(t)); g.classList.toggle('vb-sel', VBS.sel === t.id); });
  $$('.vb-fk,.vb-fkdot', el).forEach(p => { const a = VB_TBY[p.dataset.from], b = VB_TBY[p.dataset.to]; const on = a && b && vis(a) && vis(b) && (!VBS.sel || p.dataset.from === VBS.sel || p.dataset.to === VBS.sel); p.classList.toggle('vb-dim', !on); p.classList.toggle('vb-on', !!VBS.sel && on); });
  $$('[data-vb-tag]', el).forEach(b => b.setAttribute('aria-pressed', b.dataset.vbTag === VBS.tag));
  $$('[data-vb-view]', el).forEach(b => b.setAttribute('aria-pressed', b.dataset.vbView === VBS.view));
  $('#vb-cards', el).hidden = VBS.view !== 'cards';
  $('#vb-erwrap', el).hidden = VBS.view !== 'er';
  const info = $('#vb-selinfo', el);
  if (VBS.sel) {
    const t = VB_TBY[VBS.sel], rel = [...vbNeighbors(VBS.sel)].filter(x => x !== VBS.sel);
    info.hidden = false;
    info.innerHTML = '<b class="mono">' + esc(t.id) + '</b> · created by ' + (vbTableTasks(t.id).map(x => chipGo(x.k)).join(' ') || 'no task') + ' · related: ' + (rel.map(x => '<button class="tchip" data-vb-sel="' + esc(x) + '">' + esc(x) + '</button>').join(' ') || 'none') + ' <button class="btn" data-vb-sel="">Clear</button>';
  } else info.hidden = true;
}
function vbSchemaFocus(id) { VBS.sel = VB_TBY[id] ? id : ''; VBS.tag = ''; vbSchemaApply(); const c = $('#v-schema .vb-dtbl[data-t="' + id + '"]'); if (c && VBS.view === 'cards') c.scrollIntoView({ behavior: 'smooth', block: 'center' }); }

RENDER.schema = function (el) {
  const groups = Object.entries(BLUEPRINT.schema || {});
  const nC = VB_TABLES.reduce((a, t) => a + t.cols.length, 0);
  const tags = Object.keys(BLUEPRINT.dataTags || {});
  el.innerHTML = '<div class="sec-h"><h2>Data</h2><p>' + groups.length + ' schemas, ' + VB_TABLES.length + ' tables, ' + nC + ' columns, ' + VB_FKS.length + ' relations. One schema per module; a FK across schemas is stored as an id only once modules split into services.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="vb-sq" placeholder="Find a table or column" aria-label="Find a table or column" autocomplete="off"></label>' +
    '<div class="chips"><button class="chip" data-vb-view="cards" aria-pressed="true">Cards</button><button class="chip" data-vb-view="er" aria-pressed="false">Relations diagram</button></div>' +
    (tags.length ? '<div class="chips" aria-label="Filter by area"><button class="chip" data-vb-tag="" aria-pressed="true">All</button>' + tags.map(t => '<button class="chip" data-vb-tag="' + esc(t) + '" aria-pressed="false" title="' + esc(((BLUEPRINT.dataTags || {})[t] || []).join(', ')) + '">' + esc(t) + '</button>').join('') + '</div>' : '') + '</div>' +
    '<div class="card vb-selinfo" id="vb-selinfo" hidden></div>' +
    '<div id="vb-cards">' + groups.map(([g, o]) => '<section class="sgroup" data-s="' + esc(g) + '"><div class="sgh"><h2>' + esc(g) + '</h2><span>' + esc(o.d) + '</span><span class="badge">' + Object.keys(o.t).length + ' tables</span></div>' +
      '<div class="grid">' + Object.keys(o.t).map(n => {
        const t = VB_TBY[g + '.' + n];
        return '<div class="tbl vb-dtbl" data-t="' + esc(t.id) + '"><h4><button class="lnk" data-vb-sel="' + esc(t.id) + '">' + esc(n) + '</button></h4>' +
          t.cols.map(k => '<div class="col"><span>' + (k.pk ? '<span class="badge b-pk">PK</span>' : k.fk ? '<span class="badge b-fk">FK</span>' : k.u ? '<span class="badge">U</span>' : '') + '</span><span class="nm">' + esc(k.n) + (k.nl ? ' <span style="color:var(--fg-3)">?</span>' : '') + (k.fk ? ' <button class="fkl" data-vb-sel="' + esc(k.fk) + '">' + esc(k.fk) + '</button>' : '') + '</span><span class="ty">' + esc(k.t) + '</span></div>').join('') +
          '<div class="vb-tbltasks">built by ' + (vbTableTasks(t.id).map(x => chipGo(x.k)).join(' ') || '<span class="badge b-must">no task</span>') + '</div></div>';
      }).join('') + '</div></section>').join('') + '</div>' +
    '<div id="vb-erwrap" class="vb-scroll card" hidden>' + vbErSvg() + '<p class="pl-note">Click a table to highlight its relations. Arrow points from the FK column to the table it references.</p></div>' +
    '<p class="foot">Conventions: snake_case, text ids for user data, timestamps in UTC, ? marks nullable, FK target written as schema.table.</p>';
  $('#vb-sq', el).addEventListener('input', e => { VBS.q = e.target.value.toLowerCase().trim(); vbSchemaApply(); });
  el.addEventListener('click', e => {
    const v = e.target.closest('[data-vb-view]'); if (v) { VBS.view = v.dataset.vbView; vbSchemaApply(); return; }
    const tg = e.target.closest('[data-vb-tag]'); if (tg) { VBS.tag = tg.dataset.vbTag; VBS.sel = ''; vbSchemaApply(); return; }
    const s = e.target.closest('[data-vb-sel]'); if (s) { vbSchemaFocus(s.dataset.vbSel); return; }
    const g = e.target.closest('.vb-ert'); if (g) { VBS.sel = VBS.sel === g.dataset.t ? '' : g.dataset.t; vbSchemaApply(); }
  });
  el.addEventListener('keydown', e => { const g = e.target.closest && e.target.closest('.vb-ert'); if (g && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); VBS.sel = VBS.sel === g.dataset.t ? '' : g.dataset.t; vbSchemaApply(); } });
  vbSchemaApply();
};

/* ============================================================== interfaces */
const VB_METHOD_C = { GET: '--ok', POST: '--r-fe', PUT: '--warn', PATCH: '--warn', DELETE: '--bad' };
const vbMethod = a => a.method || a.kind || 'API';
const vbMethodBadge = a => '<span class="vb-m" style="--c:var(' + (VB_METHOD_C[a.method] || '--r-adm') + ')">' + esc(vbMethod(a)) + '</span>';
const vbWhere = a => a.path || a.sig || a.id;
const vbApiBase = () => 'http://localhost:8080';
function vbJsonPart(s) { const m = String(s || '').match(/\{[\s\S]*\}|\[[\s\S]*\]/); return m ? m[0] : ''; }
function vbSnippets(a) {
  if (!a.method || !a.path) return [['Usage', (a.sig || a.id) + (a.usage ? '\n\n// ' + a.usage : '')]];
  const url = vbApiBase() + a.path.replace(/\{(\w+)\}/g, (_, k) => '<' + k + '>');
  const body = vbJsonPart(a.req);
  const sess = a.auth && a.auth !== 'none';
  const curl = 'curl -i -X ' + a.method + " '" + url + "'" + (sess ? " \\\n  -b 'sid=<session>'" : '') + (body ? " \\\n  -H 'Content-Type: application/json' \\\n  -d '" + body + "'" : '');
  const fetchS = 'const res = await fetch(\'' + url + '\', {\n  method: \'' + a.method + '\',' + (sess ? '\n  credentials: \'include\',' : '') + (body ? '\n  headers: { \'Content-Type\': \'application/json\' },\n  body: JSON.stringify(' + body + '),' : '') + '\n});\nif (!res.ok) throw new Error(\'' + a.id + ' failed: \' + res.status);';
  return [['curl', curl], ['fetch', fetchS]];
}
function vbApiTasks(id) {
  const ts = ALL.filter(t => t.surf.includes(id));
  const impl = META.implRoles || [];
  const prov = ts.filter(t => impl.includes(t.r)), cons = ts.filter(t => VB_UI_ROLES.includes(t.r));
  return { prov, cons, other: ts.filter(t => !prov.includes(t) && !cons.includes(t)) };
}
const vbApiScreens = id => Object.entries(BLUEPRINT.screens || {}).filter(([, s]) => (s.api || []).includes(id));
function openApi(id) {
  const a = API_BY[id]; if (!a) return;
  const { prov, cons, other } = vbApiTasks(id), scr = vbApiScreens(id), snip = vbSnippets(a);
  const block = (t, v) => v ? '<div><b class="eyebrow">' + esc(t) + '</b><pre class="code" style="margin-top:6px">' + esc(v) + '</pre></div>' : '';
  openModal(a.id, '<div class="vb-apihead">' + vbMethodBadge(a) + '<code class="mono-inline">' + esc(vbWhere(a)) + '</code><span class="badge">auth: ' + esc(a.auth || 'none') + '</span><span class="badge b-ph">' + esc(a.phase || '') + '</span><span class="badge">' + esc(a.kind || 'REST') + '</span></div>' +
    '<p>' + esc(a.summary || '') + '</p>' +
    (a.usage ? '<div class="note"><span class="ic">i</span><div><b>How to use.</b> ' + esc(a.usage) + '</div></div>' : '') +
    '<div class="two">' + block('Request', a.req || '(no body)') + block('Response', a.res) + '</div>' +
    '<div><b class="eyebrow">Errors</b><ul class="plain-ul" style="margin-top:6px">' + ((a.errors || []).map(x => '<li class="mono" style="font-size:12.5px">' + esc(x) + '</li>').join('') || '<li>None documented</li>') + '</ul></div>' +
    '<dl class="kv dkv"><dt>Mock</dt><dd>' + esc(a.mock || 'no mock behaviour documented') + '</dd>' +
    '<dt>Provider</dt><dd>' + (prov.map(t => chipGo(t.k)).join(' ') || '<span class="badge b-must">no task</span>') + '</dd>' +
    '<dt>Consumer</dt><dd>' + (cons.map(t => chipGo(t.k)).join(' ') || '<span class="muted">none</span>') + '</dd>' +
    '<dt>Contract, tests</dt><dd>' + (other.map(t => chipGo(t.k)).join(' ') || '<span class="muted">none</span>') + '</dd>' +
    '<dt>Screens</dt><dd>' + (scr.map(([k, s]) => '<span class="tchip" title="' + esc(s.route || '') + '">' + esc(k + ' ' + s.n) + '</span>').join(' ') || '<span class="muted">none</span>') + '</dd></dl>' +
    '<div><div class="chips" id="vb-sniptabs">' + snip.map((s, i) => '<button class="chip" data-vb-snip="' + i + '" aria-pressed="' + (i === 0) + '">' + esc(s[0]) + '</button>').join('') + '</div><pre class="code" id="vb-snip" style="margin-top:8px">' + esc(snip[0][1]) + '</pre></div>',
    { wide: true, eyebrow: (a.group || 'Interface'), footer: '<button class="btn primary" id="vb-snipcopy">Copy snippet</button>' });
  let cur = 0;
  $('#vb-sniptabs').onclick = e => { const b = e.target.closest('[data-vb-snip]'); if (!b) return; cur = +b.dataset.vbSnip; $$('#vb-sniptabs .chip').forEach(x => x.setAttribute('aria-pressed', x === b)); $('#vb-snip').textContent = snip[cur][1]; };
  $('#vb-snipcopy').onclick = e => copyText(e.currentTarget, snip[cur][1], $('#modal .mb'));
}
RENDER.surfaces = function (el) {
  const groups = [...new Set(API.map(a => a.group || 'Other'))];
  if (!API.length) { el.innerHTML = '<p class="empty">No interfaces declared.</p>'; return; }
  el.innerHTML = '<div class="sec-h"><h2>Interfaces</h2><p>' + API.length + ' entry points in ' + groups.length + ' groups. The frontends keep calling them unchanged, so paths, status codes and bodies are frozen. Choose one for the full reference.</p></div>' +
    '<div class="vb-docs"><aside class="vb-side"><label class="search"><input id="vb-aq" placeholder="Search interfaces" aria-label="Search interfaces" autocomplete="off"></label>' +
    groups.map(g => '<div class="vb-sideg" data-g="' + esc(g) + '"><b class="eyebrow">' + esc(g) + '</b>' + API.filter(a => (a.group || 'Other') === g).map(a => '<button class="vb-sidei" data-vb-api="' + esc(a.id) + '" data-q="' + esc((a.id + ' ' + vbWhere(a) + ' ' + a.summary + ' ' + vbMethod(a)).toLowerCase()) + '">' + vbMethodBadge(a) + '<span>' + esc(a.id) + '</span></button>').join('') + '</div>').join('') +
    '</aside><div class="vb-docmain">' + groups.map(g => '<section class="vb-docg" data-g="' + esc(g) + '"><h2>' + esc(g) + '</h2>' +
      API.filter(a => (a.group || 'Other') === g).map(a => { const { prov } = vbApiTasks(a.id); return '<button class="vb-ep" data-vb-api="' + esc(a.id) + '" id="ep-' + esc(a.id) + '" data-q="' + esc((a.id + ' ' + vbWhere(a) + ' ' + a.summary + ' ' + vbMethod(a)).toLowerCase()) + '">' +
        '<span class="vb-ep-top">' + vbMethodBadge(a) + '<code class="vb-path">' + esc(vbWhere(a)) + '</code><span class="vb-sp"></span><span class="badge">' + esc(a.auth || 'none') + '</span><span class="badge b-ph">' + esc(a.phase || '') + '</span></span>' +
        '<span class="vb-ep-sum"><b class="mono">' + esc(a.id) + '</b> — ' + esc(a.summary || '') + '</span>' +
        '<span class="vb-ep-meta">built by ' + (prov.map(t => t.k).join(', ') || '—') + (a.mock ? ' · mocked' : '') + '</span></button>'; }).join('') + '</section>').join('') +
    '<p class="empty" id="vb-anone" hidden>No interface matches.</p></div></div>';
  $('#vb-aq', el).addEventListener('input', e => {
    const q = e.target.value.toLowerCase().trim();
    $$('[data-vb-api][data-q]', el).forEach(b => { b.hidden = !!q && !b.dataset.q.includes(q); });
    $$('.vb-sideg,.vb-docg', el).forEach(g => { g.hidden = !$$('[data-vb-api]:not([hidden])', g).length; });
    $('#vb-anone', el).hidden = !!$$('.vb-ep:not([hidden])', el).length;
  });
  el.addEventListener('click', e => { const b = e.target.closest('[data-vb-api]'); if (b) openApi(b.dataset.vbApi); });
};

/* ================================================================= screens */
const VBSC = { view: 'cards', q: '' };
function vbWire(regions) {
  return '<div class="vb-wf" aria-hidden="true">' + (regions || []).map(r => {
    const cls = /form|field|input|search/i.test(r) ? 'in' : /^(submit|save|close|cancel|create|add\b.*)$|button/i.test(r) ? 'btn' : /link|back to/i.test(r) ? 'link' : /header|logo|banner|bar/i.test(r) ? 'bar' : /column|grid|card|list/i.test(r) ? 'grid' : /body|markdown|message/i.test(r) ? 'text' : 'block';
    return '<div class="vb-wf-' + cls + '">' + (cls === 'grid' ? '<i></i><i></i><i></i>' : '') + '<span>' + esc(r) + '</span></div>';
  }).join('') + '</div>';
}
function vbScreenTasks(id) { return ALL.filter(t => t.screens.includes(id)); }
function vbScreensDraw() {
  const el = $('#v-screens'); if (!el) return;
  const box = $('#vb-scbody', el); if (!box) return;
  const S = BLUEPRINT.screens || {}, ids = Object.keys(S);
  const secs = [...new Set(ids.map(i => S[i].sec))];
  const match = i => { const s = S[i]; return !VBSC.q || (i + ' ' + s.n + ' ' + s.d + ' ' + (s.route || '') + ' ' + (s.api || []).join(' ') + ' ' + vbScreenTasks(i).map(t => t.k).join(' ')).toLowerCase().includes(VBSC.q); };
  if (VBSC.view === 'cards') {
    box.innerHTML = secs.map(sec => {
      const list = ids.filter(i => S[i].sec === sec && match(i));
      if (!list.length) return '';
      return '<section class="dsec"><h3>' + esc(sec) + ' <span class="badge">' + list.length + '</span></h3><div class="vb-scgrid">' + list.map(i => {
        const s = S[i], ts = vbScreenTasks(i), done = ts.length && ts.every(isD);
        return '<article class="card vb-sc" id="sc-' + esc(i) + '">' + vbWire(s.regions) +
          '<h3>' + esc(s.n) + '<span class="badge">' + esc(i) + '</span>' + (done ? '<span class="badge b-ph">built</span>' : '') + '</h3>' +
          '<code class="mono-inline">' + esc(s.route || '') + '</code><p>' + esc(s.d) + '</p>' +
          '<dl class="kv"><dt>States</dt><dd><div class="filechips">' + ((s.states || []).map(x => '<span>' + esc(x) + '</span>').join('') || '—') + '</div></dd>' +
          '<dt>API</dt><dd>' + ((s.api || []).map(apiChip).join(' ') || '<span class="muted">none</span>') + '</dd>' +
          '<dt>Built by</dt><dd class="vb-sctasks">' + (ts.map(t => '<span>' + chipGo(t.k) + ' ' + statusBadge(t) + '</span>').join('') || '<span class="badge b-must">no task</span>') + '</dd></dl></article>';
      }).join('') + '</div></section>';
    }).join('') || '<p class="empty">No screen matches.</p>';
    return;
  }
  // sitemap: nest screens by route prefix under one app root
  const routes = ids.map(i => ({ i, r: String(S[i].route || '').split(/\s*·\s*/)[0] }));
  const parentOf = x => { let best = null; routes.forEach(y => { if (y.i !== x.i && y.r && x.r.startsWith(y.r + '/') && (!best || y.r.length > best.r.length)) best = y; }); return best; };
  const depth = x => { let d = 1, p = parentOf(x); while (p) { d++; p = parentOf(p); } return d; };
  const nodes = [{ id: '__app', label: META.project || 'App', sub: 'entry', rank: 0, color: '--fg' }].concat(routes.map(x => ({ id: x.i, label: S[x.i].n, sub: S[x.i].route, rank: depth(x), color: vbScreenTasks(x.i).every(isD) && vbScreenTasks(x.i).length ? '--ok' : '--r-fe', title: S[x.i].d })));
  const edges = routes.map(x => { const p = parentOf(x); return [p ? p.i : '__app', x.i]; });
  box.innerHTML = '<div class="vb-scroll card">' + vbGraph(nodes, edges, { dir: 'right', w: 190, h: 56, gm: 70, gc: 16, label: 'Screen sitemap', clickable: true }) + '</div><p class="pl-note">Screens nested by route. Green = every task that builds it is done. Click a screen to open its card.</p>';
  $$('.vb-n', box).forEach(g => { if (g.dataset.node !== '__app' && !match(g.dataset.node)) g.classList.add('vb-dim'); });
}
RENDER.screens = function (el) {
  const ids = Object.keys(BLUEPRINT.screens || {});
  el.innerHTML = '<div class="sec-h"><h2>Screens</h2><p>' + ids.length + ' screens. Every screen is built by at least one task; the wireframe shows its regions top to bottom, the chips show the states it must handle and the API it calls.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="vb-dq" placeholder="Find a screen, route, API or task" aria-label="Find a screen" autocomplete="off"></label>' +
    '<div class="chips"><button class="chip" data-vb-sv="cards" aria-pressed="true">Cards</button><button class="chip" data-vb-sv="map" aria-pressed="false">Sitemap</button></div></div>' +
    '<div id="vb-scbody"></div>';
  $('#vb-dq', el).addEventListener('input', e => { VBSC.q = e.target.value.toLowerCase().trim(); vbScreensDraw(); });
  el.addEventListener('click', e => {
    const v = e.target.closest('[data-vb-sv]'); if (v) { VBSC.view = v.dataset.vbSv; $$('[data-vb-sv]', el).forEach(b => b.setAttribute('aria-pressed', b === v)); vbScreensDraw(); return; }
    const n = e.target.closest('.vb-n[data-node]');
    if (n && n.dataset.node !== '__app') { VBSC.view = 'cards'; $$('[data-vb-sv]', el).forEach(b => b.setAttribute('aria-pressed', b.dataset.vbSv === 'cards')); vbScreensDraw(); const c = document.getElementById('sc-' + n.dataset.node); if (c) { c.scrollIntoView({ behavior: 'smooth', block: 'center' }); c.classList.add('vb-flash'); setTimeout(() => c.classList.remove('vb-flash'), 1400); } }
  });
  el.addEventListener('keydown', e => { if ((e.key === 'Enter' || e.key === ' ') && e.target.closest && e.target.closest('.vb-n')) { e.preventDefault(); e.target.dispatchEvent(new MouseEvent('click', { bubbles: true })); } });
  vbScreensDraw();
};
REFRESH.screens = vbScreensDraw;
