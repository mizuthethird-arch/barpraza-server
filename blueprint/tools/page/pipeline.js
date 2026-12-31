/* ==== pipeline: what can run now, and every block of every task ==== */
RENDER.pipeline = async function (el) {
  el.innerHTML = '<div class="sec-h"><h2>Pipeline</h2><p>An atom is ready when everything before it is ticked. Copy its prompt into a fresh session, run its proof, tick it in the issue.</p></div><div class="big" id="pp-kpi"></div>' +
    '<div class="sec-h"><h2>Ready now</h2></div><div class="grid" id="pp-ready"></div><div class="card"><h3>Waits for a person</h3><div id="pp-person"></div></div>' +
    '<div class="sec-h"><h2>Blocks per task</h2><p>Ticked atoms of all atoms. Choose a cell to see its atoms.</p></div>' +
    '<div class="tblwrap" tabindex="0" role="region" aria-label="Blocks per task"><table class="pp-m"><thead><tr><th scope="col">Task</th>' + USED_BLOCKS.map(i => '<th scope="col">' + BLOCKS[i] + '</th>').join('') + '</tr></thead><tbody id="pp-rows"></tbody></table></div>' +
    '<div class="sec-h"><h2>Facts</h2><p>Each fact is written once, with its source in the original code. Prompts quote it.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="pp-q" placeholder="Search facts" aria-label="Search facts" autocomplete="off"></label></div><ul class="ats" id="pp-facts"><li class="empty">Loading…</li></ul>';
  el.addEventListener('click', e => { const c = e.target.closest('[data-cell2]'); if (!c) return; const [k, n] = c.dataset.cell2.split('|'); openModal(k + ' · ' + blockName(+n), atomList(BYK[k].atoms.filter(a => a.block === +n)), { eyebrow: BYK[k].t, wide: true, focus: '.at-t' }); });
  REFRESH.pipeline();
  try { await loadTexts(); } catch (e) { $('#pp-facts').innerHTML = '<li class="hbad">The facts could not be loaded. ' + esc(e.message) + '</li>'; return; }
  $('#pp-q').addEventListener('input', drawFacts); drawFacts();
};
const USED_BLOCKS = BLOCKS.map((_, i) => i).filter(i => ATOMS.some(a => a.block === i));
REFRESH.pipeline = function () {
  const ready = ATOMS.filter(a => atomStatus(a) === 'ready'), go = ready.filter(a => a.needs !== 'person');
  $('#pp-kpi').innerHTML = [[ATOMS.filter(a => DONE[a.id]).length + '/' + NSTEPS, 'atoms ticked'], [go.length, 'ready now'], [ready.length - go.length, 'wait for a person'], [ALL.filter(isD).length + '/' + ALL.length, 'tasks closed']].map(x => '<div><b>' + x[0] + '</b><span>' + x[1] + '</span></div>').join('');
  $('#pp-ready').innerHTML = [...new Set(go.map(a => a.task))].map(k => '<div class="card"><h3>' + chipGo(k) + ' ' + esc(BYK[k].t) + ' ' + issueLink(k) + '</h3>' + atomList(go.filter(a => a.task === k)) + '</div>').join('') || '<p class="empty">Nothing is ready.</p>';
  $('#pp-person').innerHTML = atomList(ready.filter(a => a.needs === 'person'));
  $('#pp-rows').innerHTML = ALL.map(t => '<tr><th scope="row">' + chipGo(t.k) + '</th>' + USED_BLOCKS.map(i => {
    const l = t.atoms.filter(a => a.block === i), d = l.filter(a => DONE[a.id]).length, r = l.filter(a => atomStatus(a) === 'ready').length;
    return l.length ? '<td><button class="pp-c ' + (d === l.length ? 'd' : r ? 'r' : '') + '" data-cell2="' + t.k + '|' + i + '" aria-label="' + t.k + ', ' + BLOCKS[i] + ': ' + d + ' of ' + l.length + ' ticked">' + d + '/' + l.length + (r ? '<small>' + r + ' ready</small>' : '') + '</button></td>' : '<td class="pp-0">–</td>';
  }).join('') + '</tr>').join('');
};
function drawFacts() {
  const used = {}; ATOMS.forEach(a => a.facts.forEach(f => { used[f] = (used[f] || 0) + 1; }));
  const q = $('#pp-q').value.toLowerCase().trim();
  $('#pp-facts').innerHTML = Object.entries(TEXTS.facts).filter(([id, f]) => !q || (id + ' ' + f.text + ' ' + f.source).toLowerCase().includes(q)).map(([id, f]) => '<li class="pp-f"><span class="badge ' + (f.state === 'confirmed' ? 'b-ph' : 'b-should') + '">' + esc(f.state) + '</span><div><b class="mono">' + esc(id) + '</b> <small class="muted">in ' + (used[id] || 0) + ' prompts · ' + esc(f.source) + ' · ' + esc(f.checked) + '</small><p>' + esc(f.text) + '</p></div></li>').join('') || '<li class="empty">Nothing matches.</li>';
}
