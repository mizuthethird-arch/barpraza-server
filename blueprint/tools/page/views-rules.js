/* ==== views: integrations, mocks, roles, playbooks, plan lab, compliance, risks, parallel work ==== */
const VC_MOCKS = BLUEPRINT.mocks || [];
const VC_MOCK_BY = Object.fromEntries(VC_MOCKS.map(m => [m[0], m]));
const vcDot = t => '<i class="vc-dot vc-' + status(t) + '" title="' + esc(STATUS_LABEL[status(t)]) + '"></i>';
const vcTask = k => BYK[k] ? '<span class="vc-tk">' + vcDot(BYK[k]) + chipGo(k) + '</span>' : chipGo(k);
const vcTasks = ks => ks.length ? '<div class="vc-tks">' + ks.map(vcTask).join('') + '</div>' : '<span class="badge">no task</span>';
const vcHas = (hay, q) => !q || String(hay).toLowerCase().includes(q);
const vcPressed = v => ' aria-pressed="' + (!!v) + '"';
const vcUniq = a => [...new Set(a)];

/* ---------------------------------------------------------- integrations */
const VC_INT = { q: '', cat: '' };
RENDER.integrations = function (el) {
  const rows = BLUEPRINT.integrations || [];
  const cats = vcUniq(rows.map(i => i[1]));
  el.innerHTML = '<div class="sec-h"><h2>Integrations</h2><p>Every outside dependency: what it gives, when it is connected, what happens when it fails, and which mock stands in until it is chosen.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="vc-iq" placeholder="Search integrations" aria-label="Search integrations" autocomplete="off"></label>' +
    '<div class="chips" id="vc-icats"><button class="chip" data-c=""' + vcPressed(true) + '>All ' + rows.length + '</button>' +
    cats.map(c => '<button class="chip" data-c="' + esc(c) + '"' + vcPressed(false) + '>' + esc(c) + '</button>').join('') + '</div>' +
    '<span class="pl-note" id="vc-icount"></span></div>' +
    '<div class="grid" id="vc-igrid">' + rows.map((i, n) => {
      const m = VC_MOCK_BY[i[7]];
      const users = i[7] ? ALL.filter(t => t.mocks.includes(i[7])).map(t => t.k) : [];
      return '<div class="card" data-n="' + n + '"><h3>' + esc(i[0]) + '<span class="badge">' + esc(i[1]) + '</span><span class="badge b-ph">' + esc(i[3]) + '</span></h3><p>' + esc(i[2]) + '</p>' +
        '<dl class="kv"><dt>Config</dt><dd class="mono" style="font-size:12px">' + esc(i[4]) + '</dd><dt>If it fails</dt><dd>' + esc(i[5]) + '</dd><dt>Fallback</dt><dd>' + esc(i[6]) + '</dd>' +
        '<dt>Mock</dt><dd>' + (m ? '<a class="fkl" href="#mocks">' + esc(m[0]) + '</a> <span class="mono small">' + esc(m[4]) + '</span>' : '<span class="muted">none needed</span>') + '</dd>' +
        (users.length ? '<dt>Tasks</dt><dd>' + vcTasks(users) + '</dd>' : '') + '</dl></div>';
    }).join('') + '</div><p class="empty" id="vc-iempty" hidden>Nothing matches.</p>';
  const apply = () => {
    let n = 0;
    $$('#vc-igrid .card', el).forEach(c => {
      const i = rows[+c.dataset.n];
      const ok = (!VC_INT.cat || i[1] === VC_INT.cat) && vcHas(i.join(' '), VC_INT.q);
      c.hidden = !ok; if (ok) n++;
    });
    $('#vc-icount', el).textContent = n + ' of ' + rows.length;
    $('#vc-iempty', el).hidden = n > 0;
  };
  $('#vc-iq', el).addEventListener('input', e => { VC_INT.q = e.target.value.toLowerCase().trim(); apply(); });
  $('#vc-icats', el).addEventListener('click', e => {
    const b = e.target.closest('.chip'); if (!b) return;
    VC_INT.cat = b.dataset.c; $$('#vc-icats .chip', el).forEach(x => x.setAttribute('aria-pressed', x === b)); apply();
  });
  apply();
};

/* ----------------------------------------------------------------- mocks */
function vcMockLife(m) {
  const users = ALL.filter(t => t.mocks.includes(m[0]));
  const intro = users[0] || null;
  const swaps = users.filter(t => t.ph > 'P06');
  const swap = swaps.length ? swaps[swaps.length - 1] : (users.length > 1 ? users[users.length - 1] : null);
  const state = swap && isD(swap) ? 'real' : intro && frac(intro) > 0 ? 'mock active' : 'planned';
  const decisions = (BLUEPRINT.decisions || []).filter(d => (d[4] || []).includes(m[0]));
  return { users, intro, swap, state, decisions };
}
function vcRenderMocks(el) {
  el.innerHTML = '<div class="sec-h"><h2>Mocks</h2><p>Anything not decided or not built yet still gets built: it runs behind a mock with a switch, and an integration task swaps in the real thing. The mock follows the contract, so nothing breaks at the swap.</p></div>' +
    '<div class="flow"><span>decide later</span><i>→</i><span>contract</span><i>→</i><span>mock behind a switch</span><i>→</i><span>work against the mock</span><i>→</i><span>real side done</span><i>→</i><span>integration task flips the switch</span><i>→</i><span>same tests, both modes</span></div>' +
    '<div class="sec-h"><h2 style="font-size:17px">Lifecycle per mock</h2></div>' +
    '<div class="grid">' + VC_MOCKS.map(m => {
      const L = vcMockLife(m);
      const cls = L.state === 'real' ? 'b-ph' : L.state === 'mock active' ? 'b-should' : '';
      return '<div class="card"><h3 class="mono" style="font-size:15px">' + esc(m[0]) + '<span class="badge ' + cls + '">' + esc(L.state) + '</span><span class="badge b-ph">real in ' + esc(m[5]) + '</span></h3>' +
        '<p>' + esc(m[1]) + '</p>' +
        '<div class="vc-life"><div><small>Introduced</small>' + (L.intro ? vcTask(L.intro.k) : '<span class="badge">not used yet</span>') + '</div><i>→</i>' +
        '<div><small>Used by</small><b class="mono">' + L.users.length + ' tasks</b></div><i>→</i>' +
        '<div><small>Swapped to real</small>' + (L.swap ? vcTask(L.swap.k) : '<span class="badge">no swap task</span>') + '</div></div>' +
        '<dl class="kv"><dt>Switch</dt><dd class="mono" style="font-size:12px">' + esc(m[4]) + '</dd><dt>Stand-in</dt><dd>' + esc(m[2]) + '</dd><dt>Faithful</dt><dd>' + esc(m[3]) + '</dd>' +
        '<dt>Decision</dt><dd>' + (L.decisions.length ? L.decisions.map(d => '<span class="badge b-should">' + esc(d[0]) + '</span> ' + esc(d[1])).join('<br>') : '<span class="muted">not a deferred decision: not built yet</span>') + '</dd></dl>' +
        (m[6] ? '<p class="pl-note">' + esc(m[6]) + '</p>' : '') + '</div>';
    }).join('') + '</div>' +
    '<div class="sec-h"><h2 style="font-size:17px">All mocks</h2></div>' +
    '<div class="tblwrap"><table><thead><tr><th>Mock</th><th>Stands in for</th><th>Dev stand-in</th><th>How faithful</th><th>Switch</th><th>Real in</th><th>Used by</th></tr></thead><tbody>' +
    VC_MOCKS.map(m => '<tr><td class="mono" style="font-size:12.5px"><b>' + esc(m[0]) + '</b></td><td>' + esc(m[1]) + '</td><td>' + esc(m[2]) + '</td><td>' + esc(m[3]) + '</td><td class="mono" style="font-size:12px">' + esc(m[4]) + '</td><td><span class="badge b-ph">' + esc(m[5]) + '</span></td><td>' + vcTasks(ALL.filter(t => t.mocks.includes(m[0])).map(t => t.k)) + '</td></tr>').join('') +
    '</tbody></table></div>' +
    '<p class="foot">Rule: a mock is never shipped as the real thing. A task that only works against a mock says so in its done-when.</p>';
}
RENDER.mocks = el => { vcRenderMocks(el); };

/* ----------------------------------------------------------------- roles */
let VC_ROLE = '';
function vcRenderRoles(el) {
  const per = Object.keys(ROLES).map(r => {
    const ts = ALL.filter(t => t.r === r), h = ts.reduce((a, t) => a + t.e, 0);
    const st = { done: 0, progress: 0, blocked: 0, idle: 0 }; ts.forEach(t => st[status(t)]++);
    return { r, ts, h, st };
  }).sort((a, b) => b.h - a.h);
  const max = Math.max(1, ...per.map(x => x.h));
  const sel = per.find(x => x.r === VC_ROLE);
  el.innerHTML = '<div class="sec-h"><h2>Roles and workload</h2><p>Hours each role carries, and where its tasks stand. Click a role to list its tasks.</p></div>' +
    '<div class="card vc-wl">' + per.map(x => '<button class="vc-wlrow" data-role="' + x.r + '"' + vcPressed(x.r === VC_ROLE) + '>' +
      '<span><span class="rchip" style="--c:var(' + rc(x.r) + ')">' + x.r + '</span> ' + esc(ROLES[x.r].n) + '</span>' +
      '<span class="bar"><i style="width:' + (x.h / max * 100) + '%;background:var(' + rc(x.r) + ')"></i></span>' +
      '<span class="vc-split" title="done / in progress / blocked / idle">' + ['done', 'progress', 'blocked', 'idle'].map(s => x.ts.length && x.st[s] ? '<i class="vc-' + s + '" style="flex:' + x.st[s] + '"></i>' : '').join('') + '</span>' +
      '<span class="mono small">' + x.h + 'h · ' + x.ts.length + ' · ' + x.st.done + ' done</span></button>').join('') + '</div>' +
    '<div class="vc-legend">' + ['done', 'progress', 'blocked', 'idle'].map(s => '<span><i class="vc-dot vc-' + s + '"></i>' + STATUS_LABEL[s] + '</span>').join('') + '</div>' +
    (sel ? '<div class="sec-h"><h2 style="font-size:17px"><span class="rchip" style="--c:var(' + rc(sel.r) + ')">' + sel.r + '</span> ' + esc(ROLES[sel.r].n) + '</h2></div>' +
      '<div class="tblwrap"><table><thead><tr><th>Task</th><th>Phase</th><th>Hours</th><th>Status</th></tr></thead><tbody>' +
      (sel.ts.map(t => '<tr><td><button class="lnk" data-go="' + t.k + '"><span class="tid mono">' + t.k + '</span> ' + esc(t.t) + '</button></td><td class="mono">' + t.stage + ' · ' + t.ph + '</td><td class="mono">' + t.e + '</td><td>' + statusBadge(t) + '</td></tr>').join('') || '<tr><td colspan="4" class="empty">No tasks for this role.</td></tr>') +
      '</tbody></table></div>' : '') +
    '<div class="sec-h"><h2 style="font-size:17px">Who does what</h2></div><div class="grid">' + per.map(x => '<button class="card vc-cardbtn" data-role="' + x.r + '"' + vcPressed(x.r === VC_ROLE) + '><h3><span class="rchip" style="--c:var(' + rc(x.r) + ')">' + x.r + '</span>' + esc(ROLES[x.r].n) + '</h3><p class="mono" style="font-size:12.5px">' + x.ts.length + ' tasks · ' + x.h + ' h · ' + x.st.done + ' done · ' + x.st.progress + ' in progress · ' + x.st.blocked + ' blocked</p></button>').join('') + '</div>';
}
RENDER.roles = el => {
  vcRenderRoles(el);
  el.addEventListener('click', e => { const b = e.target.closest('[data-role]'); if (!b) return; VC_ROLE = VC_ROLE === b.dataset.role ? '' : b.dataset.role; vcRenderRoles(el); });
};

/* ------------------------------------------------------------- playbooks */
RENDER.playbooks = function (el) {
  const journeys = BLUEPRINT.journeys || [], flows = BLUEPRINT.flows || [], plays = BLUEPRINT.playbooks || [];
  const journeyHtml = j => {
    const actors = vcUniq(j.steps.map(s => s[0]));
    return '<div class="card"><h3>' + esc(j.n) + '<span class="badge">' + j.steps.length + ' steps</span></h3><p>' + esc(j.d || '') + '</p>' +
      '<div class="vc-swim-wrap"><div class="vc-swim" style="grid-template-columns:110px repeat(' + j.steps.length + ',minmax(150px,1fr))">' +
      actors.map(a => '<div class="vc-lane">' + esc(a) + '</div>' + j.steps.map((s, i) => '<div class="vc-cell">' + (s[0] === a ?
        '<div class="vc-stepbox"><span class="vc-num">' + (i + 1) + '</span><span>' + esc(s[1]) + '</span>' + (s[2] ? apiChip(s[2]) : '') + '</div>' : '') + '</div>').join('')).join('') +
      '</div></div></div>';
  };
  const flowHtml = f => '<div class="card"><h3>' + esc(f[0]) + '<span class="badge">' + f[1].length + ' states</span></h3><div class="vc-sm">' +
    f[1].map((s, i) => '<span class="vc-smstep">' + (i ? '<span class="vc-arrow" aria-hidden="true"></span>' : '') + '<span class="vc-node' + (i === 0 ? ' start' : i === f[1].length - 1 ? ' end' : '') + '">' + esc(s) + '</span></span>').join('') + '</div></div>';
  const playHtml = (p, i) => '<details class="card vc-play" data-i="' + i + '"><summary><b>' + esc(p[0]) + '</b><span class="pl-note">' + esc(p[1]) + '</span></summary>' +
    '<ol class="vc-pflow">' + [['Detected by', p[1]], ['Automatic action', p[2]], ['Your step', p[3]], ['What the user sees', p[4]]].map((x, n) => '<li><small>' + (n + 1) + ' · ' + x[0] + '</small><span>' + esc(x[1]) + '</span></li>').join('') + '</ol></details>';
  el.innerHTML = '<div class="sec-h"><h2>How the program works</h2><p>Journeys show who does what and which interface each step calls. State machines list the only legal transitions. Playbooks say what happens when things go wrong.</p></div>' +
    '<nav class="chips vc-subnav"><a class="chip" href="#vc-journeys">Journeys ' + journeys.length + '</a><a class="chip" href="#vc-flows">State machines ' + flows.length + '</a><a class="chip" href="#vc-plays">Incident playbooks ' + plays.length + '</a></nav>' +
    '<section id="vc-journeys" class="vc-sec"><div class="sec-h"><h2 style="font-size:19px">Journeys</h2><p>Lanes are actors; read left to right. Click an interface to open its contract.</p></div>' + (journeys.map(journeyHtml).join('') || '<p class="empty">No journeys.</p>') + '</section>' +
    '<section id="vc-flows" class="vc-sec"><div class="sec-h"><h2 style="font-size:19px">State machines</h2><p>Only these transitions are legal; anything else is rejected and logged.</p></div><div class="grid">' + flows.map(flowHtml).join('') + '</div></section>' +
    '<section id="vc-plays" class="vc-sec"><div class="sec-h"><h2 style="font-size:19px">Incident playbooks</h2><p>Detected automatically, handled by a default action, escalated only when a human decision is needed.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="vc-pbq" placeholder="Search playbooks" aria-label="Search playbooks" autocomplete="off"></label><button class="btn" id="vc-pbx">Expand all</button></div>' +
    '<div class="vc-plays">' + plays.map(playHtml).join('') + '</div><p class="empty" id="vc-pbempty" hidden>Nothing matches.</p></section>';
  $('.vc-subnav', el).addEventListener('click', e => { const a = e.target.closest('a'); if (!a) return; e.preventDefault(); const s = $(a.getAttribute('href'), el); if (s) s.scrollIntoView({ behavior: 'smooth', block: 'start' }); });
  $('#vc-pbq', el).addEventListener('input', e => {
    const q = e.target.value.toLowerCase().trim(); let n = 0;
    $$('.vc-play', el).forEach(d => { const ok = vcHas(plays[+d.dataset.i].join(' '), q); d.hidden = !ok; if (ok) { n++; if (q) d.open = true; } });
    $('#vc-pbempty', el).hidden = n > 0;
  });
  $('#vc-pbx', el).addEventListener('click', e => { const open = e.currentTarget.dataset.o !== '1'; $$('.vc-play', el).forEach(d => d.open = open); e.currentTarget.dataset.o = open ? '1' : '0'; e.currentTarget.textContent = open ? 'Collapse all' : 'Expand all'; });
};

/* --------------------------------------------------------------- plan lab */
const VC_LAB = { hpDay: hpDay, dpWeek: dpWeek, overhead: 0.25, risk: 1 };
RENDER.plan = function (el) {
  const inp = (k, label, step, min, max) => '<label for="vc-p-' + k + '">' + label + '<input type="number" id="vc-p-' + k + '" data-k="' + k + '" step="' + step + '" min="' + min + '"' + (max != null ? ' max="' + max + '"' : '') + ' value="' + VC_LAB[k] + '"></label>';
  el.innerHTML = '<div class="note"><span class="ic">i</span><div><b>Every number here is computed from the task list.</b> ' + HOURS_NOTE + ' Change the working rhythm and the schedule recalculates. The risk factor covers review, rework and the days a task runs long.</div></div>' +
    '<div class="lab"><form class="form" id="vc-lform" onsubmit="return false">' +
    inp('hpDay', 'Productive hours per day', 0.5, 1) + inp('dpWeek', 'Working days per week', 1, 1, 7) + inp('risk', 'Risk and rework factor', 0.05, 1) + inp('overhead', 'Share of time on non-task work (0–0.5)', 0.05, 0, 0.5) +
    '</form><div class="out"><div class="big" id="vc-lbig"></div><div><div class="stack" id="vc-lstack"></div><div class="leg" id="vc-lleg" style="margin-top:10px"></div></div>' +
    '<div><h3>By stage</h3><div class="tblwrap" style="margin-top:8px"><table><thead><tr><th>Stage</th><th>Phases</th><th>Tasks</th><th>Atoms</th><th>Hours</th><th>Weeks</th></tr></thead><tbody id="vc-lstages"></tbody></table></div></div>' +
    '<div><h3>By phase</h3><div class="tblwrap" style="margin-top:8px"><table><thead><tr><th>Phase</th><th>Stage</th><th>Tasks</th><th>Atoms</th><th>Hours</th><th>Weeks</th></tr></thead><tbody id="vc-lphases"></tbody></table></div></div>' +
    '<div><h3>By role</h3><div class="tblwrap" style="margin-top:8px"><table><thead><tr><th>Role</th><th>Tasks</th><th>Hours</th><th>Share</th></tr></thead><tbody id="vc-lroles"></tbody></table></div></div>' +
    '<p class="foot">Weeks = hours × risk ÷ (hours per day × days per week × (1 − overhead)). The critical path is the longest dependency chain, so it is a floor: no amount of parallel work beats it.</p></div></div>';
  const steps = ts => sum(ts.map(t => t.keys.length));
  const run = () => {
    $$('#vc-lform input', el).forEach(i => { const v = parseFloat(i.value); if (isFinite(v)) VC_LAB[i.dataset.k] = v; });
    const effWeek = VC_LAB.hpDay * VC_LAB.dpWeek * (1 - VC_LAB.overhead);
    const W = h => effWeek > 0 ? h * VC_LAB.risk / effWeek : Infinity;
    const F = n => isFinite(n) ? Math.round(n * 10) / 10 : '∞';
    $('#vc-lbig', el).innerHTML = [[ALL.length, 'tasks'], [NSTEPS, 'atoms'], [Math.round(HOURS), 'total hours'], [F(W(HOURS)), 'weeks of work'], [F(W(CP.hours)), 'critical path weeks'], [CP.tasks, 'tasks on the critical path']]
      .map(x => '<div><b>' + x[0] + '</b><span>' + x[1] + '</span></div>').join('');
    const byRole = Object.keys(ROLES).map(r => ({ r, ts: ALL.filter(t => t.r === r) })).map(x => Object.assign(x, { h: x.ts.reduce((a, t) => a + t.e, 0) })).filter(x => x.h > 0).sort((a, b) => b.h - a.h);
    $('#vc-lstack', el).innerHTML = byRole.map(x => '<i style="width:' + (x.h / HOURS * 100) + '%;--c:var(' + rc(x.r) + ')" title="' + x.r + ' ' + x.h + 'h"></i>').join('');
    $('#vc-lleg', el).innerHTML = byRole.map(x => '<div><i style="--c:var(' + rc(x.r) + ')"></i>' + x.r + '<em>' + x.h + 'h · ' + Math.round(x.h / HOURS * 100) + '%</em></div>').join('');
    $('#vc-lstages', el).innerHTML = STAGES.map(s => { const ts = stageTasks(s), h = ts.reduce((a, t) => a + t.e, 0); return '<tr><td><b>' + esc(s.id) + '</b> ' + esc(s.n) + '</td><td class="mono">' + PHASES.filter(p => p.stage === s.id).length + '</td><td class="mono">' + ts.length + '</td><td class="mono">' + steps(ts) + '</td><td class="mono">' + h + '</td><td class="mono">' + F(W(h)) + '</td></tr>'; }).join('') || '<tr><td colspan="6" class="empty">No stages.</td></tr>';
    $('#vc-lphases', el).innerHTML = PHASES.map(p => { const ts = ALL.filter(t => t.ph === p.id), h = phaseHours(p); return '<tr><td><b>' + p.id + '</b> ' + esc(p.n) + '</td><td class="mono">' + esc(p.stage || '-') + '</td><td class="mono">' + ts.length + '</td><td class="mono">' + steps(ts) + '</td><td class="mono">' + h + '</td><td class="mono">' + F(W(h)) + '</td></tr>'; }).join('');
    $('#vc-lroles', el).innerHTML = byRole.map(x => '<tr><td><span class="rchip" style="--c:var(' + rc(x.r) + ')">' + x.r + '</span> ' + esc(ROLES[x.r].n) + '</td><td class="mono">' + x.ts.length + '</td><td class="mono">' + x.h + '</td><td class="mono">' + Math.round(x.h / HOURS * 100) + '%</td></tr>').join('');
  };
  $('#vc-lform', el).addEventListener('input', run); run();
};

/* ------------------------------------------------------------- compliance */
const VC_CMP = { q: '', area: '', level: '' };
function vcRenderComply(el) {
  const rows = BLUEPRINT.comp || [];
  const areas = vcUniq(rows.map(c => c[1])), levels = vcUniq(['must', 'should', 'later'].concat(rows.map(c => c[4])));
  const lvlCls = l => l === 'must' ? 'b-must' : l === 'should' ? 'b-should' : '';
  el.innerHTML = '<div class="note"><span class="ic">!</span><div><b>Not legal advice, and not a blocker.</b> Items marked <b>later</b> are decisions not made yet: tracked, behind a placeholder, and no task waits on them. Only <b>must</b> blocks a public release.</div></div>' +
    '<div class="sec-h"><h2>Compliance and obligations</h2><p>What the project has to respect. A rule without tasks of its own holds for every task.</p></div>' +
    '<div class="toolbar"><label class="search"><input id="vc-cq" placeholder="Search requirements and tasks" aria-label="Search compliance" autocomplete="off" value="' + esc(VC_CMP.q) + '"></label>' +
    '<div class="chips" id="vc-careas"><button class="chip" data-a=""' + vcPressed(!VC_CMP.area) + '>All areas</button>' + areas.map(a => '<button class="chip" data-a="' + esc(a) + '"' + vcPressed(VC_CMP.area === a) + '>' + esc(a) + '</button>').join('') + '</div>' +
    '<div class="chips" id="vc-clevels"><button class="chip" data-l=""' + vcPressed(!VC_CMP.level) + '>Any level</button>' + levels.map(l => '<button class="chip" data-l="' + esc(l) + '"' + vcPressed(VC_CMP.level === l) + '>' + esc(l) + '</button>').join('') + '</div>' +
    '<span class="pl-note" id="vc-ccount"></span></div>' +
    '<div class="grid" id="vc-cgrid">' + rows.map((c, i) => {
      const ts = ALL.filter(t => t.comp.includes(c[0]));
      const done = ts.length && ts.every(isD);
      return '<div class="card" data-i="' + i + '"><h3><span class="badge">' + esc(c[0]) + '</span>' + esc(c[2]) + '</h3><div style="display:flex;gap:6px;flex-wrap:wrap"><span class="badge">' + esc(c[1]) + '</span><span class="badge ' + lvlCls(c[4]) + '">' + esc(c[4]) + '</span>' +
        (ts.length ? '<span class="badge ' + (done ? 'b-ph' : '') + '">' + ts.filter(isD).length + '/' + ts.length + ' tasks done</span>' : '<span class="badge">every task</span>') + '</div><p>' + esc(c[3]) + '</p>' +
        (ts.length ? '<div><b class="eyebrow">Satisfied by</b>' + vcTasks(ts.map(t => t.k)) + '</div>' : '') + '</div>';
    }).join('') + '</div><p class="empty" id="vc-cempty" hidden>Nothing matches.</p>' +
    '<div class="sec-h"><h2>Decisions behind these</h2></div><div class="tblwrap"><table><thead><tr><th>ID</th><th>Question</th><th>State</th><th>What happens meanwhile</th><th>Affects</th></tr></thead><tbody>' +
    (BLUEPRINT.decisions || []).map(d => '<tr><td class="mono">' + esc(d[0]) + '</td><td><b>' + esc(d[1]) + '</b></td><td><span class="badge ' + (d[2] === 'deferred' ? 'b-should' : 'b-ph') + '">' + esc(d[2]) + '</span></td><td>' + esc(d[3]) + '</td><td class="mono small">' + esc((d[4] || []).join(', ')) + '</td></tr>').join('') + '</tbody></table></div>';
  const apply = () => {
    let n = 0;
    $$('#vc-cgrid .card', el).forEach(card => {
      const c = rows[+card.dataset.i];
      const hay = c.join(' ') + ' ' + ALL.filter(t => t.comp.includes(c[0])).map(t => t.k + ' ' + t.t).join(' ');
      const ok = (!VC_CMP.area || c[1] === VC_CMP.area) && (!VC_CMP.level || c[4] === VC_CMP.level) && vcHas(hay, VC_CMP.q);
      card.hidden = !ok; if (ok) n++;
    });
    $('#vc-ccount', el).textContent = n + ' of ' + rows.length;
    $('#vc-cempty', el).hidden = n > 0;
  };
  $('#vc-cq', el).addEventListener('input', e => { VC_CMP.q = e.target.value.toLowerCase().trim(); apply(); });
  $('#vc-careas', el).addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; VC_CMP.area = b.dataset.a; $$('#vc-careas .chip', el).forEach(x => x.setAttribute('aria-pressed', x === b)); apply(); });
  $('#vc-clevels', el).addEventListener('click', e => { const b = e.target.closest('.chip'); if (!b) return; VC_CMP.level = b.dataset.l; $$('#vc-clevels .chip', el).forEach(x => x.setAttribute('aria-pressed', x === b)); apply(); });
  apply();
}
RENDER.compliance = el => {
  vcRenderComply(el);
};

/* ------------------------------------------------------------------ risks */
const VC_LEVELS = ['low', 'medium', 'high'];
const VC_RSK = { cell: null, area: '', sev: '' };
function vcRenderRisks(el) {
  const rows = (BLUEPRINT.risks || []).map((r, i) => ({ i, sev: r[0], area: r[1], risk: r[2], mit: r[3], like: r[4] || 'medium', owner: r[5] || '', tasks: r[6] || [] }));
  rows.forEach(r => { const ts = r.tasks.map(k => BYK[k]).filter(Boolean); r.mitigated = ts.length > 0 && ts.every(isD); r.started = ts.some(t => frac(t) > 0); });
  const areas = vcUniq(rows.map(r => r.area));
  const score = (s, l) => (VC_LEVELS.indexOf(s) + 1) * (VC_LEVELS.indexOf(l) + 1);
  const shown = rows.filter(r => (!VC_RSK.cell || (r.sev === VC_RSK.cell[0] && r.like === VC_RSK.cell[1])) && (!VC_RSK.area || r.area === VC_RSK.area) && (!VC_RSK.sev || r.sev === VC_RSK.sev));
  const n = k => rows.filter(r => r.sev === k).length;
  const agentName = id => { const a = AGENTS.find(x => x.id === id); return a ? a.name : id; };
  const matrix = '<div class="vc-heat" role="grid" aria-label="Risk matrix: severity by likelihood"><div class="vc-hax"></div>' + VC_LEVELS.map(l => '<div class="vc-hax">likelihood ' + l + '</div>').join('') +
    VC_LEVELS.slice().reverse().map(s => '<div class="vc-hax vc-hrow">severity ' + s + '</div>' + VC_LEVELS.map(l => {
      const c = rows.filter(r => r.sev === s && r.like === l), sel = VC_RSK.cell && VC_RSK.cell[0] === s && VC_RSK.cell[1] === l;
      return '<button class="vc-hcell vc-h' + score(s, l) + '" data-cell="' + s + '|' + l + '"' + vcPressed(sel) + ' title="' + c.length + ' risks: ' + s + ' severity, ' + l + ' likelihood"><b>' + c.length + '</b>' + (c.length ? '<small>' + c.filter(r => r.mitigated).length + ' mitigated</small>' : '') + '</button>';
    }).join('')).join('') + '</div>';
  el.innerHTML = '<div class="sec-h"><h2>Risks</h2><p>What is most likely to hurt this build and the tasks in the plan that answer it. ' + n('high') + ' high, ' + n('medium') + ' medium, ' + n('low') + ' low. A risk is mitigated when all its linked tasks are done.</p></div>' +
    '<div class="vc-risktop">' + matrix + '<div class="big">' +
      '<div><b>' + rows.length + '</b><span>risks</span></div><div><b>' + rows.filter(r => r.mitigated).length + '</b><span>mitigated</span></div>' +
      '<div><b>' + rows.filter(r => !r.mitigated && r.started).length + '</b><span>mitigation in progress</span></div><div><b>' + rows.filter(r => r.sev === 'high' && !r.mitigated).length + '</b><span>high and open</span></div></div></div>' +
    '<div class="toolbar"><div class="chips" id="vc-rsev"><button class="chip" data-s=""' + vcPressed(!VC_RSK.sev) + '>Any severity</button>' + VC_LEVELS.slice().reverse().map(s => '<button class="chip" data-s="' + s + '"' + vcPressed(VC_RSK.sev === s) + '>' + s + '</button>').join('') + '</div>' +
    '<div class="chips" id="vc-rarea"><button class="chip" data-a=""' + vcPressed(!VC_RSK.area) + '>All areas</button>' + areas.map(a => '<button class="chip" data-a="' + esc(a) + '"' + vcPressed(VC_RSK.area === a) + '>' + esc(a) + '</button>').join('') + '</div>' +
    (VC_RSK.cell || VC_RSK.area || VC_RSK.sev ? '<button class="btn" id="vc-rclear">Clear filters</button>' : '') + '<span class="pl-note">' + shown.length + ' of ' + rows.length + '</span></div>' +
    '<div class="grid">' + (shown.sort((a, b) => score(b.sev, b.like) - score(a.sev, a.like)).map(r => '<div class="card vc-risk vc-r-' + r.sev + '"><h3><span class="badge ' + (r.sev === 'high' ? 'b-must' : r.sev === 'medium' ? 'b-should' : 'b-ph') + '">' + esc(r.sev) + '</span>' + esc(r.area) +
      (r.mitigated ? '<span class="badge b-ph">mitigated</span>' : r.started ? '<span class="badge b-fk">in progress</span>' : '<span class="badge">open</span>') + '</h3>' +
      '<p><b>' + esc(r.risk) + '</b></p><dl class="kv"><dt>Plan</dt><dd>' + esc(r.mit) + '</dd><dt>Likelihood</dt><dd>' + esc(r.like) + '</dd><dt>Owner</dt><dd>' + esc(agentName(r.owner) || '-') + '</dd>' +
      '<dt>Tasks</dt><dd>' + vcTasks(r.tasks) + '</dd></dl></div>').join('') || '<p class="empty">No risk matches.</p>') + '</div>' +
    '<div class="sec-h"><h2>Still open</h2><p>Things the plan does not settle yet. None of them blocks the roadmap.</p></div>' +
    '<div class="grid">' + (BLUEPRINT.open || []).map(x => '<div class="card"><p>' + esc(x) + '</p></div>').join('') + '</div>';
}
RENDER.review = el => {
  vcRenderRisks(el);
  el.addEventListener('click', e => {
    const c = e.target.closest('[data-cell]');
    if (c) { const v = c.dataset.cell.split('|'); VC_RSK.cell = VC_RSK.cell && VC_RSK.cell[0] === v[0] && VC_RSK.cell[1] === v[1] ? null : v; vcRenderRisks(el); return; }
    const s = e.target.closest('#vc-rsev .chip'); if (s) { VC_RSK.sev = s.dataset.s; vcRenderRisks(el); return; }
    const a = e.target.closest('#vc-rarea .chip'); if (a) { VC_RSK.area = a.dataset.a; vcRenderRisks(el); return; }
    if (e.target.closest('#vc-rclear')) { VC_RSK.cell = null; VC_RSK.area = ''; VC_RSK.sev = ''; vcRenderRisks(el); }
  });
};

/* ---------------------------------------------------------- parallel work */
const VC_PAR = { phase: '', crit: true };
// Phase level = 1 + highest level of the phases it needs. Same level + no path = can run in parallel.
function vcPhaseLevels() {
  const L = {};
  const lv = id => { if (id in L) return L[id]; L[id] = 0; let m = 0; PHASE_NEEDS[id].forEach(d => { m = Math.max(m, lv(d) + 1); }); return L[id] = m; };
  PHASES.forEach(p => lv(p.id));
  return L;
}
function vcPhaseReach() {
  const R = {};
  const reach = id => { if (R[id]) return R[id]; R[id] = new Set(); PHASE_NEEDS[id].forEach(d => { R[id].add(d); reach(d).forEach(x => R[id].add(x)); }); return R[id]; };
  PHASES.forEach(p => reach(p.id));
  return R;
}
function vcParCard(t) {
  const crit = VC_PAR.crit && CP.set.has(t.k);
  return '<button class="vc-ptask vc-' + status(t) + (crit ? ' crit' : '') + '" data-go="' + t.k + '" style="--c:var(' + rc(t.r) + ')">' +
    '<span class="vc-prow"><span class="tid mono">' + t.k + '</span><span class="rchip" style="--c:var(' + rc(t.r) + ')">' + t.r + '</span><span class="eff mono">' + t.e + 'h</span>' + vcDot(t) + '</span>' +
    '<span class="vc-ptitle">' + esc(t.t) + '</span>' +
    '<span class="filechips w">' + t.files.map(f => '<span>' + esc(f) + '</span>').join('') + '</span></button>';
}
// How long the whole plan takes, from tools/schedule.py. It does not change with the progress.
function vcTiming() {
  const goals = BLUEPRINT.timing || []; if (!goals.length) return '';
  const counts = Object.keys(goals[0].workers), h = n => round1(n) + ' h';
  return '<h3>1 · How long it takes</h3><p class="pl-note"><b>' + HOURS_NOTE + '</b> A task starts when the tasks it needs are done and nobody writes one of its files. A worker has one task at a time, and work goes on ' + hpDay + ' hours a day. The longest chain is the shortest time possible: more workers do not help below it.</p>' +
    '<div class="tblwrap"><table class="vc-time"><thead><tr><th>From the start until</th>' + counts.map(n => '<th>' + n + ' workers</th>').join('') + '<th>Longest chain</th><th>All work</th></tr></thead><tbody>' +
    goals.map(g => '<tr><td><b>' + g.until + '</b> is done: ' + esc(g.name) + '<div class="small muted">' + g.tasks + ' tasks</div></td>' + counts.map(n => '<td><b class="mono">' + h(g.workers[n]) + '</b><div class="small muted">' + round1(g.workers[n] / hpDay) + ' days</div></td>').join('') + '<td><b class="mono">' + h(g.chain.hours) + '</b><div class="small muted">' + g.chain.tasks.length + ' tasks</div></td><td class="mono">' + h(g.hours) + '</td></tr>').join('') + '</tbody></table></div>' +
    goals.map(g => '<details class="pdet"><summary class="more">Longest chain until ' + g.until + '</summary><ol class="ov-list">' + g.chain.tasks.map(k => taskLine(BYK[k])).join('') + '</ol></details>').join('');
}
function vcRenderParallel(el) {
  const LV = vcPhaseLevels(), R = vcPhaseReach();
  const maxLv = Math.max(0, ...Object.values(LV));
  const parallelWith = id => PHASES.filter(p => p.id !== id && !R[id].has(p.id) && !R[p.id].has(id)).map(p => p.id);
  const phaseNode = p => {
    const ts = ALL.filter(t => t.ph === p.id), h = phaseHours(p), d = h ? ts.reduce((a, t) => a + t.e * frac(t), 0) / h * 100 : 0;
    const pw = parallelWith(p.id);
    return '<button class="vc-pnode' + (VC_PAR.phase === p.id ? ' sel' : '') + '" data-phase="' + p.id + '"' + vcPressed(VC_PAR.phase === p.id) + '>' +
      '<span class="vc-prow"><span class="pid">' + p.id + '</span><span class="badge">' + esc(p.stage || '') + '</span><span class="mono small">' + ts.length + ' tasks · ' + h + 'h</span></span>' +
      '<b>' + esc(p.n) + '</b><span class="bar"><i style="width:' + d + '%"></i></span>' +
      '<small>needs: ' + ([...PHASE_NEEDS[p.id]].join(', ') || 'nothing') + '</small>' +
      (pw.length ? '<small class="vc-ok">parallel with: ' + pw.join(', ') + '</small>' : '') + '</button>';
  };
  const levels = []; for (let i = 0; i <= maxLv; i++) levels.push(PHASES.filter(p => LV[p.id] === i));
  const sel = ALL.filter(t => !VC_PAR.phase || t.ph === VC_PAR.phase);
  const batches = batchesFor(sel);
  // conflicts: same wave, different batch, overlapping files
  const conflicts = [];
  vcUniq(batches.map(b => b.wave)).forEach(w => {
    const bs = batches.filter(b => b.wave === w);
    bs.forEach((b1, i) => bs.slice(i + 1).forEach(b2 => b1.tasks.forEach(t1 => b2.tasks.forEach(t2 => { const f = fileConflicts(t1, t2); if (f.length) conflicts.push([t1, t2, f]); }))));
  });
  const ready = ALL.filter(t => !isD(t) && !blockers(t).length);
  const readySets = conflictFree(ready);
  const maxPar = Math.max(0, ...batches.map(b => b.tasks.length));
  el.innerHTML = '<div class="sec-h"><h2>Parallel work</h2><p>Which phases can run side by side, then which tasks inside them can run at the same time without touching the same files. A batch is a set of tasks with no dependency between them and no shared file: they can be worked on in any order or at the same time, by one worker or by many.</p></div>' +
    '<div class="vc-legend"><span><i class="vc-dot vc-done"></i>done</span><span><i class="vc-dot vc-progress"></i>in progress</span><span><i class="vc-dot vc-blocked"></i>blocked</span><span><i class="vc-dot vc-idle"></i>ready / idle</span><span><span class="vc-critkey"></span>critical path</span></div>' +
    vcTiming() + '<h3>2 · Phases</h3><p class="pl-note">Columns are levels: a phase sits right of every phase it needs. Phases with no path between them can run in parallel. Click a phase to focus the batches below.</p>' +
    '<div class="vc-pgraph">' + levels.map((ps, i) => (i ? '<span class="vc-larrow" aria-hidden="true">→</span>' : '') + '<div class="vc-plevel"><small class="eyebrow">Level ' + (i + 1) + (ps.length > 1 ? ' · ' + ps.length + ' in parallel' : '') + '</small>' + ps.map(phaseNode).join('') + '</div>').join('') + '</div>' +
    '<h3>3 · Batches</h3>' +
    '<div class="pl-bar"><select id="vc-plph" class="chip" aria-label="Phase"><option value="">All phases</option>' + PHASES.map(p => '<option value="' + p.id + '"' + (VC_PAR.phase === p.id ? ' selected' : '') + '>' + p.id + ' · ' + esc(p.n) + '</option>').join('') + '</select>' +
    '<button class="chip" id="vc-plcrit"' + vcPressed(VC_PAR.crit) + '>Critical path</button>' +
    '<span class="pl-stats"><span><b>' + sel.length + '</b> tasks</span><span><b>' + batches.length + '</b> batches</span><span>largest batch <b>' + maxPar + '</b> tasks</span><span>critical path <b>' + CP.hours + '</b> h</span></span></div>' +
    '<div class="vc-batches">' + batches.map((b, i) => {
      const left = b.tasks.filter(t => !isD(t));
      return '<div class="card vc-batch' + (left.length ? '' : ' vc-bdone') + '"><h3><span class="badge b-ph">Batch ' + (i + 1) + '</span>run together' +
        '<span class="badge">' + b.tasks.length + ' task' + (b.tasks.length > 1 ? 's' : '') + '</span><span class="badge">' + Math.max(...b.tasks.map(t => t.e)) + 'h wall · ' + b.tasks.reduce((a, t) => a + t.e, 0) + 'h work</span>' +
        (b.part ? '<span class="badge b-should">split by file conflict</span>' : '') + '</h3>' +
        '<p class="pl-note">Wave ' + (b.wave + 1) + (b.part ? ', part ' + (b.part + 1) + ' (after part ' + b.part + ')' : '') + ' · ' + (left.length ? left.length + ' not done' : 'all done') + '</p>' +
        '<div class="vc-ptasks">' + b.tasks.map(vcParCard).join('') + '</div></div>';
    }).join('') + '</div>' +
    '<h3>4 · Why some tasks wait</h3>' + (conflicts.length ?
      '<div class="tblwrap"><table><thead><tr><th>Task</th><th>Task</th><th>Shared path</th><th>Effect</th></tr></thead><tbody>' + conflicts.map(c => '<tr><td>' + vcTask(c[0].k) + '</td><td>' + vcTask(c[1].k) + '</td><td><div class="filechips w">' + c[2].map(f => '<span>' + esc(f) + '</span>').join('') + '</div></td><td>No dependency between them, but they write the same path, so they go in different batches.</td></tr>').join('') + '</tbody></table></div>' :
      '<p class="pl-note">No file conflicts inside any wave' + (VC_PAR.phase ? ' of ' + VC_PAR.phase : '') + ': every task that could run in parallel writes its own files.</p>') +
    '<h3>5 · Ready now</h3><p class="pl-note">Not done and nothing blocking, grouped so each set is conflict-free.</p>' +
    (readySets.length ? '<div class="vc-batches">' + readySets.map((g, i) => '<div class="card vc-batch"><h3><span class="badge b-fk">Set ' + (i + 1) + '</span>start now<span class="badge">' + g.length + ' task' + (g.length > 1 ? 's' : '') + '</span></h3><div class="vc-ptasks">' + g.map(vcParCard).join('') + '</div></div>').join('') + '</div>' : '<p class="empty">Everything is done or waiting.</p>');
}
RENDER.parallel = el => {
  vcRenderParallel(el);
  el.addEventListener('click', e => {
    const p = e.target.closest('[data-phase]'); if (p) { VC_PAR.phase = VC_PAR.phase === p.dataset.phase ? '' : p.dataset.phase; vcRenderParallel(el); return; }
    if (e.target.closest('#vc-plcrit')) { VC_PAR.crit = !VC_PAR.crit; vcRenderParallel(el); }
  });
  el.addEventListener('change', e => { if (e.target.id === 'vc-plph') { VC_PAR.phase = e.target.value; vcRenderParallel(el); } });
};

for (const [k, draw] of [['mocks', vcRenderMocks], ['roles', vcRenderRoles], ['compliance', vcRenderComply], ['review', vcRenderRisks], ['parallel', vcRenderParallel]]) REFRESH[k] = () => draw($('#v-' + k));
