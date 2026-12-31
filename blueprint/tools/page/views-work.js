/* ==== views: role tracks, agents, prompts, traceability ==== */
/* ---------------------------------------------------------- role tracks */
const vaTRACK_ROLES = Object.keys(ROLES).filter(r => ALL.some(t => t.r === r)), vaTRK = { role: vaTRACK_ROLES[0], status: 'all', sort: 'order' };
const vaStatusGroup = t => { const s = status(t); return s === 'blocked' ? 'idle' : s; };
const vaSTATUS_ORDER = { progress: 0, idle: 1, blocked: 2, done: 3 };

RENDER.tracks = function (el) {
  el.innerHTML = '<div class="sec-h"><h2>Role tracks</h2><p>The full ordered work list for one role, so a person or an agent can own a whole lane. Pick a role card, filter by status, click a row to open the task.</p></div>' +
    '<div class="va-roles" id="va-rcards"></div>' +
    '<div class="card va-prog" id="va-trprog"></div>' +
    '<div class="toolbar"><div class="chips" id="va-trstat" role="group" aria-label="Status filter">' +
    [['all', 'All'], ['done', 'Done'], ['progress', 'In progress'], ['idle', 'Idle']].map(([k, l]) => '<button class="chip" data-s="' + k + '" aria-pressed="' + (vaTRK.status === k) + '">' + l + '</button>').join('') + '</div>' +
    '<label class="va-sort">Sort <select id="va-trsort" aria-label="Sort tasks"><option value="order">Roadmap order</option><option value="status">Status</option><option value="hours">Hours, largest first</option></select></label></div>' +
    '<div class="tblwrap"><table><thead><tr><th>#</th><th>Task</th><th>Stage · phase</th><th>Tier</th><th>Hours</th><th>Atoms</th><th>Needs</th><th>Status</th></tr></thead><tbody id="va-trbody"></tbody></table></div>';
  el.addEventListener('click', e => {
    const rb = e.target.closest('[data-role]'); if (rb) { vaTRK.role = rb.dataset.role; vaUpdateTracks(); return; }
    const sb = e.target.closest('#va-trstat [data-s]'); if (sb) { vaTRK.status = sb.dataset.s; $$('#va-trstat .chip').forEach(x => x.setAttribute('aria-pressed', x === sb)); vaUpdateTracks(); return; }
    if (e.target.closest('[data-go]')) return; // dependency chips handled globally
    const row = e.target.closest('tr[data-k]'); if (row) openTask(row.dataset.k);
  });
  el.addEventListener('keydown', e => { const row = e.target.closest('tr[data-k]'); if (row && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); openTask(row.dataset.k); } });
  $('#va-trsort').addEventListener('change', e => { vaTRK.sort = e.target.value; vaUpdateTracks(); });
  vaUpdateTracks();
};

function vaUpdateTracks() {
  if (!$('#va-trbody')) return;
  $('#va-rcards').innerHTML = vaTRACK_ROLES.map(r => {
    const a = ALL.filter(t => t.r === r), h = a.reduce((x, t) => x + t.e, 0), dn = a.reduce((x, t) => x + t.e * frac(t), 0);
    return '<button class="card va-rolecard" data-role="' + r + '" aria-pressed="' + (r === vaTRK.role) + '" style="--c:var(' + rc(r) + ')">' +
      '<span class="va-rc-h"><span class="rchip" style="--c:var(' + rc(r) + ')">' + r + '</span><b>' + esc(ROLES[r].n) + '</b></span>' +
      '<span class="mono small muted">' + a.length + ' tasks · ' + a.reduce((x, t) => x + t.keys.length, 0) + ' atoms · ' + h + ' h</span>' +
      '<span class="bar"><i style="width:' + (h ? dn / h * 100 : 0) + '%;background:var(' + rc(r) + ')"></i></span></button>';
  }).join('');
  const all = ALL.filter(t => t.r === vaTRK.role);
  const grp = { done: [], progress: [], idle: [] };
  all.forEach(t => grp[vaStatusGroup(t)].push(t));
  const hrs = a => a.reduce((x, t) => x + t.e, 0), tot = hrs(all) || 1;
  const nBlocked = all.filter(t => status(t) === 'blocked').length;
  const seg = [['done', 'Done', '--ok'], ['progress', 'In progress', '--r-fe'], ['idle', 'Idle', '--fg-3']];
  $('#va-trprog').innerHTML = '<div class="va-prog-top"><h3><span class="rchip" style="--c:var(' + rc(vaTRK.role) + ')">' + vaTRK.role + '</span> ' + esc(ROLES[vaTRK.role].n) + '</h3>' +
    '<b class="mono">' + Math.round(hrs(grp.done) / tot * 100) + '% done</b></div>' +
    '<div class="va-stack" role="img" aria-label="Progress for ' + esc(vaTRK.role) + '">' + seg.map(([k, , c]) => '<i style="width:' + (hrs(grp[k]) / tot * 100) + '%;background:var(' + c + ')"></i>').join('') + '</div>' +
    '<div class="va-legend">' + seg.map(([k, l, c]) => '<span><i style="background:var(' + c + ')"></i>' + l + ' <b class="mono">' + grp[k].length + ' tasks · ' + hrs(grp[k]) + ' h</b></span>').join('') +
    (nBlocked ? '<span class="muted">' + nBlocked + ' of the idle tasks are blocked by a dependency</span>' : '') + '</div>';
  let rows = all.filter(t => vaTRK.status === 'all' || vaStatusGroup(t) === vaTRK.status);
  if (vaTRK.sort === 'status') rows = rows.slice().sort((a, b) => vaSTATUS_ORDER[status(a)] - vaSTATUS_ORDER[status(b)]);
  if (vaTRK.sort === 'hours') rows = rows.slice().sort((a, b) => b.e - a.e);
  $('#va-trbody').innerHTML = rows.map((t, i) =>
    '<tr class="tasklink" data-k="' + t.k + '" tabindex="0" title="Open ' + t.k + '"><td class="mono">' + (i + 1) + '</td><td><span class="tid mono">' + t.k + '</span> <b>' + esc(t.t) + '</b>' + '</td>' +
    '<td class="mono">' + esc(t.stage || '') + ' · ' + t.ph + '</td><td><span class="tier t-' + t.p + '">' + tierName(t) + '</span></td><td class="mono">' + t.e + '</td>' +
    '<td class="mono">' + t.keys.filter(k => DONE[k]).length + '/' + t.keys.length + '</td><td>' + (t.deps.map(chipGo).join(' ') || '—') + '</td><td>' + statusBadge(t) + '</td></tr>').join('') ||
    '<tr><td colspan="8" class="empty">No tasks match this role and status.</td></tr>';
}
REFRESH.tracks = vaUpdateTracks;

/* --------------------------------------------------------------- agents */
RENDER.agents = function (el) {
  const unowned = ALL.filter(t => !t.agent);
  el.innerHTML =
    '<div class="sec-h"><h2>Roles of the workers</h2><p>' + AGENTS.length + ' kinds of worker, each with a mandate, guardrails and a fixed output.</p></div>' +
    '<div class="grid">' + AGENTS.map(a => {
      const owns = (a.owns || []).map(k => BYK[k]).filter(Boolean);
      return '<div class="card acard"><h3>' + esc(a.name) + '<span class="rchip" style="--c:var(' + rc(a.role) + ')">' + esc(a.role) + '</span><span class="badge">' + owns.length + ' tasks · ' + agentHours(a) + 'h</span></h3>' +
        '<p class="mono small muted">' + esc(a.id) + '</p>' +
        '<div><div class="bar"><i data-va-ab="' + esc(a.id) + '" style="width:0;background:var(' + rc(a.role) + ')"></i></div><p class="mono small muted" data-va-at="' + esc(a.id) + '"></p></div>' +
        '<p><b>Mandate.</b> ' + esc(a.mandate) + '</p><p><b>When to use.</b> ' + esc(a.when) + '</p>' +
        '<dl class="kv"><dt>Tools</dt><dd>' + esc((a.tools || []).join(', ') || 'read only') + '</dd><dt>Output</dt><dd>' + esc(a.output) + '</dd><dt>Escalates</dt><dd>' + esc(a.escalate) + '</dd></dl>' +
        '<div><b class="eyebrow">Guardrails</b><ul class="plain-ul guard">' + (a.guardrails || []).map(g => '<li>' + esc(g) + '</li>').join('') + '</ul></div>' +
        '<div><b class="eyebrow">Owns</b><div class="chips" style="margin-top:6px">' + (owns.map(t => chipGo(t.k)).join(' ') || '<span class="badge b-must">no tasks</span>') + '</div></div>' +
        '<div class="rowact"><button class="cp" data-va-agent="' + esc(a.id) + '">Copy agent prompt</button></div></div>';
    }).join('') + '</div>' +
    (unowned.length ? '<div class="note"><span class="ic">!</span><div><b>' + unowned.length + ' tasks have no agent.</b> ' + unowned.slice(0, 12).map(t => t.k).join(', ') + '. Add an agent or widen a mandate.</div></div>' : '') +
    '<div class="sec-h"><h2>Roster at a glance</h2><p>Load and progress per agent, and where each one sits in the phase order.</p></div>' +
    '<div class="tblwrap"><table><thead><tr><th>Agent</th><th>Role</th><th>Tasks</th><th>Hours</th><th>Done</th><th>Phases</th><th>Guardrails</th></tr></thead><tbody>' +
    AGENTS.map(a => {
      const owns = (a.owns || []).map(k => BYK[k]).filter(Boolean);
      return '<tr><td><b>' + esc(a.name) + '</b><br><span class="mono small muted">' + esc(a.id) + '</span></td><td><span class="rchip" style="--c:var(' + rc(a.role) + ')">' + esc(a.role) + '</span></td><td class="mono">' + owns.length + '</td><td class="mono">' + agentHours(a) + '</td>' +
        '<td class="mono" data-va-ad="' + esc(a.id) + '"></td><td class="mono">' + [...new Set(owns.map(t => t.ph))].sort().join(' ') + '</td><td class="mono">' + (a.guardrails || []).length + '</td></tr>';
    }).join('') + '</tbody></table></div>';
  el.addEventListener('click', e => {
    const cp = e.target.closest('[data-va-agent]');
    if (cp) { const a = AGENTS.find(x => x.id === cp.dataset.vaAgent); copyText(cp, agentPromptFor(a), cp.closest('.card')); }
  });
  vaUpdateAgents();
};
function vaUpdateAgents() {
  AGENTS.forEach(a => {
    const owns = (a.owns || []).map(k => BYK[k]).filter(Boolean), h = agentHours(a) || 1;
    const dh = owns.reduce((x, t) => x + t.e * frac(t), 0), dn = owns.filter(isD).length;
    const pct = Math.round(dh / h * 100);
    $$('[data-va-ab="' + a.id + '"]').forEach(e => e.style.width = pct + '%');
    $$('[data-va-at="' + a.id + '"]').forEach(e => e.textContent = dn + ' of ' + owns.length + ' tasks done · ' + pct + '%');
    $$('[data-va-ad="' + a.id + '"]').forEach(e => e.textContent = dn + '/' + owns.length);
  });
}
REFRESH.agents = vaUpdateAgents;

/* -------------------------------------------------------------- prompts */
const vaPFIL = { q: '', tag: '' };
const vaPrompts = BLUEPRINT.prompts || [];
RENDER.prompts = function (el) {
  const tags = [...new Set(vaPrompts.flatMap(p => p.tags))].sort();
  el.innerHTML = '<div class="sec-h"><h2>Saved prompts</h2><p>Instructions for work that repeats. Every copy carries the global rules. The prompts of single atoms are in the Pipeline and in each task.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="va-pq" placeholder="Search prompts" aria-label="Search prompts" autocomplete="off"></label><div class="chips" id="va-ptags">' +
    ['', ...tags].map(t => '<button class="chip" data-tag="' + esc(t) + '" aria-pressed="' + !t + '">' + esc(t || 'All') + '</button>').join('') + '</div></div><div class="grid" id="va-pgrid"></div>';
  $('#va-pq').addEventListener('input', e => { vaPFIL.q = e.target.value.toLowerCase().trim(); vaDrawPrompts(); });
  el.addEventListener('click', e => {
    const tag = e.target.closest('[data-tag]'), copy = e.target.closest('[data-pid]');
    if (tag) { vaPFIL.tag = tag.dataset.tag; $$('#va-ptags .chip').forEach(x => x.setAttribute('aria-pressed', x === tag)); vaDrawPrompts(); }
    if (copy) vaCopyPrompt(copy, vaPrompts.find(p => p.id === copy.dataset.pid));
  });
  vaDrawPrompts();
};
function vaDrawPrompts() {
  const shown = vaPrompts.filter(p => (!vaPFIL.tag || p.tags.includes(vaPFIL.tag)) && (!vaPFIL.q || (p.n + ' ' + p.when + ' ' + p.body).toLowerCase().includes(vaPFIL.q)));
  $('#va-pgrid').innerHTML = shown.map(p => '<div class="card pcard"><h3>' + esc(p.n) + '</h3><p class="pl-note">' + esc(p.when) + '</p><div class="chips">' + p.tags.map(t => '<span class="badge">' + esc(t) + '</span>').join('') + '</div>' +
    '<details class="pdet"><summary class="more">Show prompt</summary><pre class="code pbody">' + esc(p.body) + '</pre></details><div class="rowact"><button class="cp" data-pid="' + esc(p.id) + '">Copy</button></div></div>').join('') || '<p class="empty">No prompt matches.</p>';
}
/* A prompt with a gap asks for the task or the mock first. */
function vaCopyPrompt(btn, p) {
  const holes = holesOf(p.body), task = holes.some(h => h.startsWith('task_')), mock = holes.includes('mock_id');
  if (!task && !mock) { copyText(btn, withRules(fillVars(p.body)), btn.closest('.card')); return; }
  openModal(p.n, '<p class="pl-note">' + esc(p.when) + '</p>' +
    (task ? '<label class="field">Task<select id="pf-t">' + ALL.map(t => '<option value="' + t.k + '">' + t.k + ' · ' + esc(t.t) + '</option>').join('') + '</select></label>' : '') +
    (mock ? '<label class="field">Mock<select id="pf-m">' + (BLUEPRINT.mocks || []).map(m => '<option value="' + esc(m[0]) + '">' + esc(m[0]) + ' · ' + esc(m[1]) + '</option>').join('') + '</select></label>' : ''),
    { focus: 'select', footer: '<button class="btn" data-close>Cancel</button><button class="btn primary" id="pf-c">Copy</button>' });
  $('#pf-c').onclick = e => copyText(e.currentTarget, withRules(fillVars(p.body, { task: task ? $('#pf-t').value : '', mock: mock ? $('#pf-m').value : '' })), $('#modal .mb'));
}

/* ------------------------------------------------------- traceability */
const vaTKINDS = [['surf', 'Interfaces'], ['tables', 'Tables'], ['mocks', 'Mocks']].filter(([k]) => ({ surf: API.length, tables: Object.keys(BLUEPRINT.schema || {}).length, mocks: (BLUEPRINT.mocks || []).length })[k]);
function vaTraceItems(kind) {
  if (kind === 'surf') return API.map(a => ({ id: a.id, sub: a.group, what: (a.method || a.kind) + ' ' + (a.path || a.sig || '') + ' — ' + a.summary }));
  if (kind === 'tables') return Object.entries(BLUEPRINT.schema || {}).flatMap(([g, o]) => Object.keys(o.t).map(t => ({ id: g + '.' + t, sub: g, what: o.d })));
  return (BLUEPRINT.mocks || []).map(m => ({ id: m[0], sub: m[4], what: m[1] + ' → ' + m[2] }));
}
const vaTRACE = {};
vaTKINDS.forEach(([k]) => { vaTRACE[k] = {}; ALL.forEach(t => t[k].forEach(id => (vaTRACE[k][id] = vaTRACE[k][id] || []).push(t.k))); });
const vaTraceTasks = (kind, id) => (vaTRACE[kind][id] || []).map(k => BYK[k]);
const vaProgressBadge = ts => !ts.length ? '<span class="badge b-must">no task</span>' : ts.every(isD) ? '<span class="badge b-ph">done</span>' : ts.some(t => frac(t) > 0) ? '<span class="badge b-fk">in progress</span>' : '<span class="badge">not started</span>';
const vaTR = { kind: vaTKINDS.length ? vaTKINDS[0][0] : '', q: '', gap: false, pick: '' };

RENDER.trace = function (el) {
  el.innerHTML =
    '<div class="sec-h"><h2>Traceability</h2><p>Every interface, table and mock is linked to the tasks that build it, and every task to its atoms. Anything without a task is nobody\'s work.</p></div>' +
    '<div class="big" id="va-tkpi"></div>' +
    '<div id="va-orph"></div>' +
    '<div class="sec-h"><h2>Requirement chain explorer</h2><p>Pick one item and follow it down: item, tasks, atoms, status.</p></div>' +
    '<div class="cardgen"><label>Item<select id="va-tpick"><option value="">— choose an item —</option>' +
    vaTKINDS.map(([k, l]) => '<optgroup label="' + l + '">' + vaTraceItems(k).map(x => '<option value="' + k + '|' + esc(x.id) + '"' + (vaTR.pick === k + '|' + x.id ? ' selected' : '') + '>' + esc(x.id) + ' · ' + esc(x.what.slice(0, 60)) + '</option>').join('') + '</optgroup>').join('') +
    '</select></label></div><div id="va-tchain"></div>' +
    '<div class="sec-h"><h2>Task × trace matrix</h2><p>How many items of each kind every task builds. Empty rows are tasks that trace to nothing.</p></div>' +
    '<div class="tblwrap"><table class="va-matrix"><thead><tr><th>Task</th>' + vaTKINDS.map(([, l]) => '<th>' + l + '</th>').join('') + '<th>Atoms</th><th>Status</th></tr></thead><tbody id="va-tmatrix"></tbody></table></div>' +
    '<div class="sec-h"><h2>All items</h2></div>' +
    '<div class="toolbar"><label class="search"><input id="va-tq" placeholder="Find an interface, table or mock" aria-label="Find an item" autocomplete="off"></label>' +
    '<div class="chips" id="va-tkind" role="group" aria-label="Item kind">' + vaTKINDS.map(([k, l]) => '<button class="chip" data-k="' + k + '" aria-pressed="' + (k === vaTR.kind) + '">' + l + '</button>').join('') + '</div>' +
    '<button class="chip" id="va-tgap" aria-pressed="' + vaTR.gap + '">Not done only</button></div>' +
    '<div class="tblwrap"><table><thead><tr><th>Item</th><th>Group</th><th>What</th><th>Built by</th><th>Status</th></tr></thead><tbody id="va-trows"></tbody></table></div>';
  $('#va-tq').addEventListener('input', e => { vaTR.q = e.target.value.toLowerCase().trim(); vaDrawTraceRows(); });
  $('#va-tkind').addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; vaTR.kind = b.dataset.k; $$('#va-tkind .chip').forEach(x => x.setAttribute('aria-pressed', x === b)); vaDrawTraceRows(); });
  $('#va-tgap').addEventListener('click', e => { vaTR.gap = !vaTR.gap; e.currentTarget.setAttribute('aria-pressed', vaTR.gap); vaDrawTraceRows(); });
  $('#va-tpick').addEventListener('change', e => { vaTR.pick = e.target.value; vaDrawChain(); });
  vaUpdateTrace();
};

function vaUpdateTrace() {
  if (!$('#va-tkpi')) return;
  const kpi = vaTKINDS.map(([k, l]) => { const items = vaTraceItems(k); const c = items.filter(x => vaTRACE[k][x.id]).length; return '<div' + (c < items.length ? ' class="va-bad"' : '') + '><b>' + c + '/' + items.length + '</b><span>' + l + ' traced to a task</span></div>'; });
  $('#va-tkpi').innerHTML = kpi.join('');
  // orphans
  const orphanItems = vaTKINDS.flatMap(([k, l]) => vaTraceItems(k).filter(x => !vaTRACE[k][x.id]).map(x => l.replace(/s$/, '') + ' ' + x.id));
  const bare = ALL.filter(t => vaTKINDS.every(([k]) => !t[k].length));
  $('#va-orph').innerHTML = orphanItems.length
    ? '<div class="hwarn"><b>' + orphanItems.length + ' item' + (orphanItems.length > 1 ? 's have' : ' has') + ' no task.</b> Check that nobody has to build ' + (orphanItems.length > 1 ? 'them' : 'it') + '.<ul>' + orphanItems.map(x => '<li>' + esc(x) + '</li>').join('') + '</ul></div>'
    : '<div class="hok"><b>No orphans.</b> Every interface, table and mock is built by at least one task.</div>';
  if (bare.length) $('#va-orph').innerHTML += '<div class="hwarn" style="margin-top:10px"><b>' + bare.length + ' tasks trace to nothing.</b> Fine for setup or docs work; check the rest. <div class="chips" style="margin-top:6px">' + bare.slice(0, 60).map(t => chipGo(t.k)).join(' ') + '</div></div>';
  // matrix
  const max = Math.max(1, ...ALL.flatMap(t => vaTKINDS.map(([k]) => t[k].length)));
  $('#va-tmatrix').innerHTML = ALL.map(t => {
    const none = vaTKINDS.every(([k]) => !t[k].length);
    return '<tr' + (none ? ' class="va-norow"' : '') + '><td><button class="tchip" data-go="' + t.k + '">' + t.k + '</button> <span class="small">' + esc(t.t) + '</span></td>' +
      vaTKINDS.map(([k]) => { const n = t[k].length; return '<td class="va-cell" style="--a:' + (n / max * 55) + '%" title="' + esc(t[k].join(', ')) + '">' + (n || '') + '</td>'; }).join('') +
      '<td class="mono">' + t.keys.length + '</td><td>' + statusBadge(t) + '</td></tr>';
  }).join('');
  vaDrawChain(); vaDrawTraceRows();
}

function vaDrawChain() {
  const box = $('#va-tchain'); if (!box) return;
  if (!vaTR.pick) { box.innerHTML = '<p class="pl-note">Choose an item to see its chain.</p>'; return; }
  const [kind, id] = vaTR.pick.split('|');
  const item = vaTraceItems(kind).find(x => x.id === id) || { id, sub: '', what: '' };
  const ts = vaTraceTasks(kind, id);
  box.innerHTML = '<div class="va-chain"><div class="card va-node"><span class="eyebrow">' + esc((vaTKINDS.find(x => x[0] === kind) || [])[1]) + '</span><h3>' + esc(item.id) + '</h3><p>' + esc(item.what) + '</p>' + vaProgressBadge(ts) + '</div>' +
    (ts.length ? ts.map(t => '<div class="va-link"><div class="card va-node"><h3>' + chipGo(t.k) + ' ' + esc(t.t) + ' ' + statusBadge(t) + '</h3><p class="small muted">' + esc(t.stage + ' · ' + t.ph + ' · ' + t.r + ' · ' + t.e + 'h · ' + t.branch) + '</p>' +
      '<ol class="va-steps">' + t.atoms.map(a => '<li class="' + (DONE[a.id] ? 'done' : '') + '"><span class="sty">' + BLOCKS[a.block] + '</span> ' + atomChip(a.id) + ' ' + esc(a.t) + '</li>').join('') + '</ol>' +
      '<p class="small"><b>Done when:</b> ' + esc(t.dw) + '</p></div></div>').join('') : '<div class="hbad"><b>No task builds this item.</b></div>') + '</div>';
}

function vaDrawTraceRows() {
  const body = $('#va-trows'); if (!body) return;
  const rows = vaTraceItems(vaTR.kind).map(x => ({ x, ts: vaTraceTasks(vaTR.kind, x.id) }))
    .filter(r => (!vaTR.q || (r.x.id + ' ' + r.x.sub + ' ' + r.x.what + ' ' + r.ts.map(t => t.k).join(' ')).toLowerCase().includes(vaTR.q)) && (!vaTR.gap || !r.ts.length || !r.ts.every(isD)));
  body.innerHTML = rows.map(r => '<tr' + (r.ts.length ? '' : ' class="va-norow"') + '><td class="mono" style="font-size:12.5px;overflow-wrap:anywhere">' + (vaTR.kind === 'surf' ? apiChip(r.x.id) : '<b>' + esc(r.x.id) + '</b>') + '</td><td>' + esc(r.x.sub) + '</td><td>' + esc(r.x.what) + '</td><td>' + (r.ts.map(t => chipGo(t.k)).join(' ') || '') + '</td><td>' + vaProgressBadge(r.ts) + '</td></tr>').join('') ||
    '<tr><td colspan="5" class="empty">Nothing matches.</td></tr>';
}
REFRESH.trace = vaUpdateTrace;
