/* ==== parity: every original test case and its Rust test ==== */
/* A row of data/cases.json: [id, title, state, atom, rustFile, rustTest, layer, note] */
const loadCases = () => load('cases');
const CASE_WORD = { ported: ['ported', 'b-ph'], adapted: ['adapted', 'b-fk'], retired: ['retired', ''], open: ['open', 'b-should'] };
const caseState = c => c[2] === 'retired' ? 'retired' : !DONE[c[3]] ? 'open' : c[2] === 'adapted' ? 'adapted' : 'ported';
const serviceOf = c => c[0].slice(0, c[0].indexOf('/'));
function casesIn(rows, refs) { // refs like payments/test/refunds.test.ts#1-3,7
  const want = refs.map(r => { const [file, part] = r.split('#'); return { file, part: part ? part.split(',').map(x => x.split('-').map(Number)) : null }; });
  return rows.filter(c => { const [file, n] = c[0].split('#'); return want.some(w => w.file === file && (!w.part || w.part.some(([a, b]) => +n >= a && +n <= (b || a)))); });
}
const caseRow = c => { const w = CASE_WORD[caseState(c)], plan = caseState(c) === 'open' && c[2] === 'adapted' ? ' <span class="badge">will be adapted</span>' : ''; return '<tr><td><b>' + esc(c[1]) + '</b><div class="mono small muted">' + esc(c[0]) + '</div>' + (c[7] ? '<div class="small">' + esc(c[7]) + '</div>' : '') + '</td><td><span class="badge ' + w[1] + '">' + w[0] + '</span>' + plan + '</td><td>' + (c[3] ? atomChip(c[3]) + ' ' + issueLink(ATOM_BY[c[3]].task) : '-') + '</td><td class="mono small pr-t">' + (c[5] ? esc(c[5]) + '<div class="muted">' + esc(c[4]) + '</div>' : 'no Rust test') + '</td></tr>'; };
const caseTable = rows => '<table class="pr-cases"><thead><tr><th>Original case</th><th>State</th><th>Atom</th><th>Rust test</th></tr></thead><tbody>' + rows.map(caseRow).join('') + '</tbody></table>';

const PAR = { service: '', state: '', q: '', max: 60 };
RENDER.parity = function (el) {
  el.innerHTML = '<div class="sec-h"><h2>Parity</h2><p>Every test case of the old services has one place here. Ported: the same test passes in Rust. Adapted: the same behaviour, proven another way. Retired: the thing it tested no longer exists. Open: not proven yet.</p></div>' +
    '<div class="big" id="pr-kpi"></div><div class="tblwrap"><table class="pr-serv"><thead><tr><th>Service</th><th>Progress</th><th>Cases</th><th>Ported</th><th>Adapted</th><th>Retired</th><th>Still open</th></tr></thead><tbody id="pr-serv"></tbody></table></div>' +
    '<div class="toolbar"><label class="search"><input id="pr-q" placeholder="Search a case, file or Rust test" aria-label="Search cases" autocomplete="off"></label>' +
    '<select id="pr-s" class="chip" aria-label="Service"><option value="">All services</option>' + SERVICES.map(s => '<option>' + esc(s) + '</option>').join('') + '</select>' +
    '<div class="chips" id="pr-st"><button class="chip" data-s="" aria-pressed="true">All states</button>' + Object.keys(CASE_WORD).map(s => '<button class="chip" data-s="' + s + '" aria-pressed="false">' + s + '</button>').join('') + '</div><span class="pl-note" id="pr-n"></span></div>' +
    '<div class="tblwrap" id="pr-rows"><p class="empty">Loading the cases…</p></div><button class="btn" id="pr-more" hidden>Show more</button>';
  const again = () => { PAR.max = 60; drawCases(); };
  $('#pr-q').addEventListener('input', e => { PAR.q = e.target.value.toLowerCase().trim(); again(); });
  $('#pr-s').addEventListener('change', e => { PAR.service = e.target.value; again(); });
  $('#pr-st').addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; PAR.state = b.dataset.s; $$('#pr-st .chip').forEach(x => x.setAttribute('aria-pressed', x === b)); again(); });
  $('#pr-more').addEventListener('click', () => { PAR.max += 200; drawCases(); });
  $('#pr-serv').addEventListener('click', e => { const b = e.target.closest('[data-serv]'); if (!b) return; PAR.service = $('#pr-s').value = b.dataset.serv; again(); $('#pr-q').closest('.toolbar').scrollIntoView({ behavior: 'smooth', block: 'start' }); });
  REFRESH.parity();
};
REFRESH.parity = function () {
  const done = casesDone(), all = SERVICES.map(s => { const p = PARITY[s], total = p.same + p.adapted + p.retired; return { s, total, ported: done[s][0], adapted: done[s][1], retired: p.retired, open: p.same + p.adapted - done[s][0] - done[s][1] }; });
  const f = n => n.toLocaleString('en-GB'), col = k => sum(all.map(x => x[k]));
  $('#pr-kpi').innerHTML = [['total', 'original cases'], ['ported', 'ported'], ['adapted', 'adapted'], ['retired', 'retired'], ['open', 'still open']].map(([k, l]) => '<div><b>' + f(col(k)) + '</b><span>' + l + '</span></div>').join('');
  $('#pr-serv').innerHTML = all.sort((a, b) => b.total - a.total).map(x => '<tr><td><button class="lnk" data-serv="' + esc(x.s) + '"><b>' + esc(x.s) + '</b></button></td><td><div class="pr-bar" role="img" aria-label="' + Math.round((x.total - x.open) / x.total * 100) + '% settled">' + ['ported', 'adapted', 'retired'].map(k => '<i class="pr-' + k + '" style="width:' + x[k] / x.total * 100 + '%"></i>').join('') + '</div></td>' + ['total', 'ported', 'adapted', 'retired', 'open'].map(k => '<td class="mono">' + f(x[k]) + '</td>').join('') + '</tr>').join('');
  drawCases();
};
async function drawCases() {
  const box = $('#pr-rows'); let rows;
  try { rows = await loadCases(); } catch (e) { box.innerHTML = '<div class="hbad"><b>The list of cases could not be loaded.</b> ' + esc(e.message) + '. The numbers above are complete.</div>'; return; }
  const words = PAR.q.split(/\s+/).filter(Boolean);
  const hits = rows.filter(c => (!PAR.service || serviceOf(c) === PAR.service) && (!PAR.state || caseState(c) === PAR.state) && (!words.length || words.every(w => (c[0] + ' ' + c[1] + ' ' + c[3] + ' ' + c[4] + ' ' + c[5]).toLowerCase().includes(w))));
  box.innerHTML = hits.length ? caseTable(hits.slice(0, PAR.max)) : '<p class="empty">No case matches.</p>';
  $('#pr-n').textContent = hits.length.toLocaleString('en-GB') + ' cases'; $('#pr-more').hidden = hits.length <= PAR.max;
  $('#pr-more').textContent = 'Show more (' + (hits.length - PAR.max) + ' left)';
}

/* ==== test layers: planned and done, per module ==== */
RENDER.layers = function (el) {
  el.innerHTML = '<div class="sec-h"><h2>Test layers</h2><p>Every module needs unit, integration, smoke and end to end tests. The tester writes them first and shows them red, another person makes them green. Each cell shows tests that pass of tests planned.</p></div><div id="ly-kpi" class="big"></div>' +
    '<div class="tblwrap"><table class="ly"><thead><tr><th>Module</th>' + COMMITTED.map(l => '<th>' + LAYER_NAMES[l] + '</th>').join('') + '</tr></thead><tbody id="ly-rows"></tbody></table></div><div id="ly-lean"></div>';
  REFRESH.layers();
};
const LAYERS = BLUEPRINT.layers || {}; // module -> layer -> { atom: number of tests it turns green }
const REQUIRED = ['unit', 'integration', 'smoke', 'e2e'];
const COMMITTED = Object.keys(LAYER_NAMES).filter(l => l !== 'lean' && (REQUIRED.includes(l) || Object.values(LAYERS).some(m => m[l])));
const layerCount = (m, l) => { const n = Object.entries((LAYERS[m] || {})[l] || {}); return { all: sum(n.map(x => x[1])), done: sum(n.filter(x => DONE[x[0]]).map(x => x[1])) }; };
const layerCell = (m, l) => { const n = layerCount(m, l); return '<td>' + (n.all ? '<span class="ly-c' + (n.done === n.all ? ' d' : '') + '"><b class="mono">' + n.done + '/' + n.all + '</b><span class="bar"><i style="width:' + n.done / n.all * 100 + '%"></i></span></span>' : REQUIRED.includes(l) && isModule(m) ? '<span class="badge b-must">missing</span>' : '<span class="muted">-</span>') + '</td>'; };
const isModule = m => (BLUEPRINT.moduleNames || []).includes(m);
REFRESH.layers = function () {
  const names = Object.keys(LAYERS);
  $('#ly-kpi').innerHTML = COMMITTED.map(l => { const n = names.map(m => layerCount(m, l)); return '<div><b>' + sum(n.map(x => x.done)) + '/' + sum(n.map(x => x.all)) + '</b><span>' + LAYER_NAMES[l] + '</span></div>'; }).join('');
  $('#ly-rows').innerHTML = names.map(m => '<tr><td><b>' + esc(m) + '</b></td>' + COMMITTED.map(l => layerCell(m, l)).join('') + '</tr>').join('');
  const lean = names.filter(m => LAYERS[m].lean);
  $('#ly-lean').innerHTML = lean.length ? '<div class="sec-h"><h2>' + LEAN_LABEL + '</h2><p>Quick checks and machine-checked proofs of the money rules. They run on the machine that builds the task and stay in a folder that git ignores. Their only results are a pass before a task closes, and facts for the knowledge graph.</p></div><div class="tblwrap"><table class="ly"><thead><tr><th>Module</th><th>Checks</th><th>Atoms</th></tr></thead><tbody>' + lean.map(m => '<tr><td><b>' + esc(m) + '</b></td>' + layerCell(m, 'lean') + '<td>' + Object.keys(LAYERS[m].lean).map(atomChip).join(' ') + '</td></tr>').join('') + '</tbody></table></div>' : '';
};
