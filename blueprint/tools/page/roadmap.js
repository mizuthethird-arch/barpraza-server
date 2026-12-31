/* ==== roadmap: stages, phases, tasks ==== */
const FIL = { q: '', roles: new Set(), tiers: new Set(), hide: false, ready: false };
const taskRow = t => '<li class="task" data-id="' + t.k + '"><label class="chk" title="Ticked when the issue is closed"><input type="checkbox" disabled data-task="' + t.k + '" aria-label="Done: ' + esc(t.t) + '"><span class="box"></span></label>' +
  '<div class="tb"><div class="tt"><span class="tid mono">' + t.k + '</span><b>' + esc(t.t) + '</b><span class="stp mono" data-sc="' + t.k + '"></span><span data-issue="' + t.k + '"></span><span class="blk" data-blk="' + t.k + '" hidden></span></div><p>' + esc(t.d) + '</p><p class="lays">' + layerChips(t.layers) + '</p>' +
  '<button class="more" data-more="' + t.k + '" aria-expanded="false">Show ' + t.keys.length + ' atoms and files</button><div class="detail" id="d-' + t.k + '" hidden></div></div>' +
  '<div class="tm"><span class="tier t-' + t.p + '">' + tierName(t) + '</span>' + roleChip(t.r) + '<span class="eff mono">' + t.e + 'h</span><button class="cp" data-tprompt="' + t.k + '">Copy coordinator prompt</button></div></li>';
const phaseBlock = p => '<details class="phase" id="ph-' + p.id + '"><summary><span class="pid">' + p.id + '</span><div class="pt"><h3>' + esc(p.n) + '</h3><span>' + esc(p.goal) + '</span></div>' +
  '<div class="pc"><small data-pc="' + p.id + '"></small><div class="bar"><i data-pb="' + p.id + '" style="width:0"></i></div><small>' + p.tasks.length + ' tasks · ' + phaseHours(p) + 'h</small></div></summary>' +
  '<dl class="deliv"><dt>Deliverable</dt><dd>' + esc(p.deliverable || '') + '</dd><dt>See it</dt><dd><code>' + esc(p.demo || '') + '</code></dd></dl>' +
  '<div class="exit"><b>When</b><span class="plain">' + esc(p.when || '') + '</span><b>Exit criteria</b>' + (p.exit || []).map(x => '<span>' + esc(x) + '</span>').join('') + '</div>' +
  '<ul class="tasks">' + p.tasks.map(t => taskRow(BYK[t.k])).join('') + '</ul></details>';
const chipButton = (attr, k, name, title, colour) => '<button class="chip" aria-pressed="false" data-' + attr + '="' + k + '" title="' + esc(title) + '"' + (colour ? ' style="--c:var(' + colour + ')"><i></i>' : '>') + esc(name) + '</button>';

RENDER.roadmap = function (el) {
  const decisions = BLUEPRINT.decisions || [];
  el.innerHTML = '<div class="hok"><b>Checked when this page was built.</b> ' + ALL.length + ' tasks · ' + NSTEPS + ' atoms · ' + Math.round(HOURS) + ' h. Every dependency exists, no circle, every original case is in exactly one place, every atom has a proof.</div>' +
    '<details class="globalrules"><summary><b>Global rules, for every task</b></summary><ol>' + GLOBAL_RULES.map(r => '<li>' + esc(r) + '</li>').join('') + '</ol></details>' +
    '<div class="strip" id="strip">' + PHASES.map(p => '<button class="seg" data-p="' + p.id + '" style="--w:' + (phaseHours(p) || 1) + '" title="' + esc(p.n) + ' · ' + phaseHours(p) + ' h"><span>' + p.id + '</span><em>' + phaseHours(p) + 'h</em></button>').join('') + '</div>' +
    '<div class="two"><div class="card"><h3>Milestones</h3><ol class="ms" id="ms">' + (BLUEPRINT.milestones || []).map(m => '<li data-ph="' + m[2] + '"><span class="mdot"></span><div><b>' + esc(m[0] + ' ' + m[1]) + '</b> <span class="badge b-ph">after ' + esc(m[2]) + '</span><p>' + esc(m[3]) + '</p></div></li>').join('') + '</ol></div>' +
    '<div class="card"><h3>Decisions</h3><ul class="dl-list">' + (decisions.map(d => '<li><span class="badge ' + (d[2] === 'deferred' ? 'b-should' : 'b-ph') + '">' + esc(d[0]) + '</span> <b>' + esc(d[1]) + '</b> <span class="badge">' + esc(d[2]) + '</span><p>' + esc(d[3]) + '</p></li>').join('') || '<li class="empty">None.</li>') + '</ul></div></div>' +
    '<div class="toolbar"><label class="search"><input id="rq" placeholder="Search tasks, atoms and files" aria-label="Search tasks, atoms and files" autocomplete="off"></label>' +
    '<div class="chips" id="tchips">' + Object.keys(TIERS).map(k => chipButton('t', k, TIERS[k][0], TIERS[k][1])).join('') + '</div>' +
    '<div class="chips" id="rchips">' + Object.keys(ROLES).filter(r => ALL.some(t => t.r === r)).map(r => chipButton('r', r, r, ROLES[r].n, rc(r))).join('') + '</div>' +
    '<button class="chip" id="ready" aria-pressed="false" title="Not done, and nothing blocks it">Ready only</button><button class="chip" id="hide" aria-pressed="false">Hide done</button><button class="btn" id="expand">Expand all</button></div>' +
    '<div id="phases">' + STAGES.map(s => { const ph = PHASES.filter(p => p.stage === s.id); return '<section class="stage"><div class="stage-h"><span class="sid2">' + esc(s.id) + '</span><div><h2>' + esc(s.n) + '</h2><p>' + esc(s.goal) + '</p></div><div><div class="bar"><i data-sb="' + s.id + '" style="width:0"></i></div><small>' + ph.length + ' phases · ' + sum(ph.map(phaseHours)) + 'h</small></div></div>' + ph.map(phaseBlock).join('') + '</section>'; }).join('') + '</div>' +
    '<p class="empty" id="rnone" hidden>No task matches.</p>' +
    ((BLUEPRINT.goLive || []).length ? '<div class="sec-h"><h2>Go-live gates</h2><p>Checked by the Owner between two stages.</p></div><ul class="plain-ul">' + BLUEPRINT.goLive.map(g => '<li><span class="badge">' + esc(g[0]) + '</span> ' + esc(g[1]) + '</li>').join('') + '</ul>' : '');
  el.addEventListener('click', e => {
    const seg = e.target.closest('.seg'), more = e.target.closest('[data-more]'), chip = e.target.closest('#tchips .chip, #rchips .chip');
    if (seg) { const d = $('#ph-' + seg.dataset.p); d.hidden = false; d.open = true; d.scrollIntoView({ behavior: 'smooth', block: 'start' }); }
    if (more) { const t = BYK[more.dataset.more], d = $('#d-' + t.k), open = d.hidden; d.innerHTML = open ? detailHtml(t) : ''; d.hidden = !open; more.setAttribute('aria-expanded', open); more.textContent = (open ? 'Hide ' : 'Show ') + t.keys.length + ' atoms and files'; }
    if (chip) { const set = chip.dataset.r ? FIL.roles : FIL.tiers, k = chip.dataset.r || chip.dataset.t; set.has(k) ? set.delete(k) : set.add(k); chip.setAttribute('aria-pressed', set.has(k)); applyFilters(); }
  });
  $('#rq').addEventListener('input', e => { FIL.q = e.target.value.toLowerCase().trim(); applyFilters(); });
  ['hide', 'ready'].forEach(k => $('#' + k).addEventListener('click', e => { FIL[k] = !FIL[k]; e.currentTarget.setAttribute('aria-pressed', FIL[k]); applyFilters(); }));
  $('#expand').addEventListener('click', e => { const b = e.currentTarget, open = b.textContent === 'Expand all'; $$('.phase', el).forEach(d => { d.open = open; }); b.textContent = open ? 'Collapse all' : 'Expand all'; });
  const first = PHASES.find(p => p.tasks.some(t => !isD(BYK[t.k]))); if (first) $('#ph-' + first.id).open = true;
  REFRESH.roadmap();
};
function applyFilters() {
  const active = FIL.q || FIL.roles.size || FIL.tiers.size || FIL.hide || FIL.ready;
  $$('#phases .task').forEach(li => {
    const t = BYK[li.dataset.id];
    const hay = [t.k, t.key, t.t, t.d, t.branch, ...t.files, ...t.atoms.map(a => a.t)].join(' ').toLowerCase();
    li.hidden = !((!FIL.q || hay.includes(FIL.q)) && (!FIL.roles.size || FIL.roles.has(t.r)) && (!FIL.tiers.size || FIL.tiers.has(t.p)) && (!FIL.hide || !isD(t)) && (!FIL.ready || (!isD(t) && !blockers(t).length)));
  });
  $$('#phases .phase').forEach(d => { const n = $$('.task:not([hidden])', d).length; d.hidden = !!active && !n; if (active && n) d.open = true; });
  $('#rnone').hidden = !!$$('#phases .phase:not([hidden])').length;
}
REFRESH.roadmap = function () {
  const share = l => { const h = sum(l.map(t => t.e)); return (h ? sum(l.map(t => t.e * frac(t))) / h * 100 : 0) + '%'; };
  ALL.forEach(t => {
    const box = $('input[data-task="' + t.k + '"]'), blk = $('[data-blk="' + t.k + '"]'), wait = blockers(t);
    box.checked = isD(t); box.indeterminate = !isD(t) && frac(t) > 0; box.closest('.task').classList.toggle('done', isD(t));
    $('[data-sc="' + t.k + '"]').textContent = t.keys.filter(k => DONE[k]).length + '/' + t.keys.length + ' atoms';
    $('[data-issue="' + t.k + '"]').innerHTML = issueLink(t.k);
    blk.hidden = !wait.length || isD(t); blk.innerHTML = 'needs ' + wait.slice(0, 6).map(chipGo).join(' ') + (wait.length > 6 ? ' and ' + (wait.length - 6) + ' more' : '');
  });
  PHASES.forEach(p => {
    const l = p.tasks.map(t => BYK[t.k]);
    $('[data-pc="' + p.id + '"]').textContent = l.filter(isD).length + ' / ' + l.length;
    $('[data-pb="' + p.id + '"]').style.width = share(l);
    $('.seg[data-p="' + p.id + '"]').style.setProperty('--p', share(l));
  });
  STAGES.forEach(s => { const e = $('[data-sb="' + s.id + '"]'); if (e) e.style.width = share(stageTasks(s)); });
  $$('#ms li').forEach(li => { const i = PHASES.findIndex(p => p.id === li.dataset.ph), need = PHASES.slice(0, i + 1).flatMap(p => p.tasks.map(t => BYK[t.k])); li.classList.toggle('hit', need.length > 0 && need.every(isD)); });
  applyFilters();
};
function goTask(k) {
  location.hash = 'roadmap';
  setTimeout(() => {
    const li = $('#phases .task[data-id="' + k + '"]'); if (!li) return;
    li.hidden = false; const d = li.closest('.phase'); d.hidden = false; d.open = true;
    li.scrollIntoView({ behavior: 'smooth', block: 'center' }); li.classList.add('flash'); setTimeout(() => li.classList.remove('flash'), 1600);
  }, 80);
}
