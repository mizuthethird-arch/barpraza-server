/* ==== views: design boards and the appendix ==== */
const VD = { q: '', sec: '', open: false };
function vdBoards() {
  const D = BLUEPRINT.design || {};
  return (D.sections || []).flatMap((s, si) => (s.boards || []).map(b => Object.assign({ section: s.title, page: s.page || '', si }, b)));
}
function vdBoardStatus(b) {
  const ts = (b.tasks || []).map(k => BYK[k]).filter(Boolean);
  if (!ts.length) return '<span class="badge b-must">no task</span>';
  if (ts.every(isD)) return '<span class="badge b-ph">built</span>';
  if (ts.some(t => frac(t) > 0)) return '<span class="badge b-fk">in progress</span>';
  return '<span class="badge">not started</span>';
}
function vdDrawList(el) {
  const D = BLUEPRINT.design || {};
  const q = VD.q;
  const secs = (D.sections || []).map((s, si) => ({ s, si, boards: (s.boards || []).filter(b => !q || (s.title + ' ' + b.title + ' ' + (b.file || '') + ' ' + (b.routes || []).join(' ') + ' ' + (b.tasks || []).join(' ')).toLowerCase().includes(q)) }))
    .filter(x => (!VD.sec || String(x.si) === VD.sec) && x.boards.length);
  $('#vd-list', el).innerHTML = secs.map(x => '<details class="phase vd-sec"' + (VD.open || q || VD.sec ? ' open' : '') + '><summary><span class="pid">' + (x.si + 1) + '</span><div class="pt"><h3>' + esc(x.s.title) + '</h3><span>' + x.boards.length + ' boards' + (x.s.page ? ' · page ' + esc(x.s.page) : '') + '</span></div><div class="pc"><small>' + x.boards.filter(b => (b.tasks || []).length && b.tasks.every(k => BYK[k] && isD(BYK[k]))).length + ' / ' + x.boards.length + ' built</small></div></summary>' +
    '<div class="grid vd-grid">' + x.boards.map(b => '<div class="card vd-board"><div class="vd-thumb" aria-hidden="true"><i></i><i></i><i></i></div><h3>' + esc(b.title) + '</h3>' +
      '<p class="mono small muted">' + esc(b.file || '') + '</p>' +
      '<div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center">' + vdBoardStatus(b) + (safeUrl(b.url) ? '<a class="btn" href="' + esc(safeUrl(b.url)) + '" target="_blank" rel="noopener">Open in canvas</a>' : '') + '</div>' +
      ((b.routes || []).length ? '<div><b class="eyebrow">Calls</b><div class="chips" style="margin-top:4px">' + b.routes.map(apiChip).join(' ') + '</div></div>' : '') +
      '<div><b class="eyebrow">Built by</b><div class="chips" style="margin-top:4px">' + ((b.tasks || []).map(chipGo).join(' ') || '<span class="badge b-must">no task</span>') + '</div></div></div>').join('') + '</div></details>').join('') || '<p class="empty">Nothing matches.</p>';
}
RENDER.design = function (el) {
  const D = BLUEPRINT.design;
  if (!D || !(D.sections || []).length) { el.innerHTML = '<div class="sec-h"><h2>Design</h2><p>No design canvas linked. Add a <span class="mono">design</span> block to the data to list boards and the tasks that build them.</p></div>'; return; }
  const all = vdBoards();
  const built = all.filter(b => (b.tasks || []).length && b.tasks.every(k => BYK[k] && isD(BYK[k]))).length;
  el.innerHTML = '<div class="sec-h"><h2>Design</h2><p>' + D.sections.length + ' sections, ' + all.length + ' boards. Each board links to the canvas, the API it calls and the tasks that build it. The canvas is the visual source of truth; tasks build exactly what the board shows.</p></div>' +
    '<div class="big"><div><b>' + all.length + '</b><span>boards</span></div><div><b id="vd-built">' + built + '</b><span>built</span></div><div><b>' + all.filter(b => !(b.tasks || []).length).length + '</b><span>without a task</span></div>' +
    (safeUrl(D.canvas) ? '<div><a class="btn primary" href="' + esc(safeUrl(D.canvas)) + '" target="_blank" rel="noopener">Open design canvas</a><span style="margin-top:6px">all boards</span></div>' : '') + '</div>' +
    '<div class="toolbar"><label class="search"><input id="vd-q" placeholder="Find a board, route or task" aria-label="Find a board" autocomplete="off"></label>' +
    '<select id="vd-sec" class="chip" aria-label="Section"><option value="">All sections</option>' + D.sections.map((s, i) => '<option value="' + i + '">' + esc(s.title) + '</option>').join('') + '</select>' +
    '<button class="btn" id="vd-exp">Expand all</button></div><div id="vd-list"></div>';
  $('#vd-q', el).addEventListener('input', e => { VD.q = e.target.value.toLowerCase().trim(); vdDrawList(el); });
  $('#vd-sec', el).addEventListener('change', e => { VD.sec = e.target.value; vdDrawList(el); });
  $('#vd-exp', el).addEventListener('click', e => { VD.open = !VD.open; e.currentTarget.textContent = VD.open ? 'Collapse all' : 'Expand all'; vdDrawList(el); });
  vdDrawList(el);
};
REFRESH.design = () => vdDrawList($('#v-design'));

/* ---- Appendix: reference data with no dedicated view (rendered at the end of Architecture) ---- */
// appendix: [ { title, note?, kind: "table", cols: [], rows: [[]] } | { title, note?, kind: "list", items: [] } | { title, note?, kind: "code", text } ]
function renderAppendix(host) {
  const A = BLUEPRINT.appendix || [];
  if (!host || !A.length) return;
  host.innerHTML = '<div class="sec-h"><h2>Appendix</h2><p>Reference data that has no view of its own. Kept here so nothing from the project is lost.</p></div>' +
    A.map(a => '<details class="phase"><summary><span class="pid">' + esc(a.kind || 'list') + '</span><div class="pt"><h3>' + esc(a.title) + '</h3>' + (a.note ? '<span>' + esc(a.note) + '</span>' : '') + '</div></summary><div style="padding:12px 16px">' +
      (a.kind === 'table' ? '<div class="tblwrap"><table><thead><tr>' + (a.cols || []).map(c => '<th>' + esc(c) + '</th>').join('') + '</tr></thead><tbody>' + (a.rows || []).map(r => '<tr>' + r.map(c => '<td>' + esc(c) + '</td>').join('') + '</tr>').join('') + '</tbody></table></div>'
        : a.kind === 'code' ? '<pre class="code">' + esc(a.text || '') + '</pre>'
        : '<ul class="plain-ul">' + (a.items || []).map(x => '<li>' + esc(x) + '</li>').join('') + '</ul>') +
      '</div></details>').join('');
}
