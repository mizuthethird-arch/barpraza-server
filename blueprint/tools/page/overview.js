/* ==== overview: where we stand, in ten seconds ==== */
const PACE = Object.assign({ workers: META.workers || 10, hours: hpDay }, lsGet('pace', {}));
const DAYS = META.days || 2;
const HOURS_NOTE = 'Hours are the estimated run time of one worker, not measured.';
const COUNTS = BLUEPRINT.counts || { written: NSTEPS, standard: 0 };
const ATOMS_NOTE = COUNTS.written.toLocaleString('en-GB') + ' atoms of work, and an entry check, an audit and a close for each of the ' + ALL.length + ' tasks. Each atom counts once.';
const WAVES = (function () { // phases that can run side by side form one wave
  const level = {}; const of = id => level[id] = level[id] != null ? level[id] : Math.max(0, ...[...PHASE_NEEDS[id]].map(n => of(n) + 1));
  PHASES.forEach(p => of(p.id));
  return [...new Set(Object.values(level))].sort((a, b) => a - b).map(l => PHASES.filter(p => level[p.id] === l && p.tasks.length)).filter(l => l.length);
})();
const taskLine = (t, extra) => '<li><button class="lnk" data-go="' + t.k + '"><span class="tid mono">' + t.k + '</span> ' + esc(t.t) + '</button><span class="ov-side">' + (extra || '') + roleChip(t.r) + '<span class="eff mono">' + t.e + 'h</span>' + issueLink(t.k) + '</span></li>';
const list = (l, extra, none, max) => l.length ? '<ol class="ov-list">' + l.slice(0, max).map(t => taskLine(t, extra && extra(t))).join('') + '</ol>' + (l.length > max ? '<p class="pl-note">And ' + (l.length - max) + ' more in the <a href="#roadmap">roadmap</a>.</p>' : '') : '<p class="empty">' + none + '</p>';

RENDER.overview = function (el) {
  el.innerHTML = '<div id="ov-top"></div><div class="two"><div class="card"><h3 id="ov-now-h"></h3><div id="ov-now"></div></div><div class="card"><h3 id="ov-blk-h"></h3><div id="ov-blk"></div></div></div>' +
    '<div class="card"><h3>Schedule: ' + DAYS + ' days, by wave</h3><form class="ov-pace" id="ov-pace"><label>Tasks at the same time<input type="number" id="ov-w" min="1" max="60" value="' + PACE.workers + '"></label><label>Working hours a day<input type="number" id="ov-h" min="1" max="24" value="' + PACE.hours + '"></label></form><div id="ov-plan"></div></div>';
  $('#ov-pace').addEventListener('submit', e => e.preventDefault());
  $('#ov-pace').addEventListener('input', () => {
    PACE.workers = Math.min(60, Math.max(1, Math.round(+$('#ov-w').value) || 1)); PACE.hours = Math.min(24, Math.max(1, +$('#ov-h').value || 1));
    lsSet('pace', PACE); drawSchedule();
  });
  REFRESH.overview();
};
REFRESH.overview = function () {
  const done = ALL.filter(isD).length, pct = HOURS ? Math.floor(sum(ALL.map(t => t.e * frac(t))) / HOURS * 100) : 0;
  const cases = sum(Object.values(casesDone()).flat()), total = sum(SERVICES.map(s => PARITY[s].same + PARITY[s].adapted));
  const running = ALL.filter(t => status(t) === 'progress'), ready = ALL.filter(t => status(t) === 'idle').sort((a, b) => b.unblocks.length - a.unblocks.length), blocked = ALL.filter(t => status(t) === 'blocked');
  $('#ov-top').innerHTML = '<div class="overall ov-hero"><div class="ov-pct"><b>' + pct + '%</b><span>of the work is done</span></div>' +
    '<div class="ov-nums"><div><b>' + done + '</b><span>of ' + ALL.length + ' tasks done</span></div><div><b>' + cases.toLocaleString('en-GB') + '</b><span>of ' + total.toLocaleString('en-GB') + ' original test cases pass</span></div><div><b>' + ATOMS.filter(a => DONE[a.id]).length + '</b><span>of ' + NSTEPS.toLocaleString('en-GB') + ' atoms ticked</span></div></div>' +
    '<div class="bar"><i style="width:' + pct + '%"></i></div><p class="pl-note">' + ATOMS_NOTE + '</p></div>';
  $('#ov-now-h').textContent = running.length + ready.length + (running.length + ready.length === 1 ? ' task' : ' tasks') + ' to work on now';
  $('#ov-now').innerHTML = (running.length ? '<h4 class="at-h">In progress</h4>' + list(running, t => '<span class="mono small">' + t.keys.filter(k => DONE[k]).length + '/' + t.keys.length + '</span>', '', 8) + '<h4 class="at-h">Ready to start</h4>' : '') +
    list(ready, t => t.unblocks.length ? '<span class="small muted">frees ' + t.unblocks.length + '</span>' : '', done === ALL.length ? 'Everything is done.' : 'Nothing new can start until a running task closes.', 8);
  $('#ov-blk-h').textContent = blocked.length ? blocked.length + (blocked.length === 1 ? ' task is' : ' tasks are') + ' blocked' : 'Nothing is blocked';
  const holds = {}; blocked.forEach(t => blockers(t).forEach(k => { holds[k] = (holds[k] || 0) + 1; }));
  const worst = Object.keys(holds).sort((a, b) => holds[b] - holds[a]).map(k => BYK[k]);
  $('#ov-blk').innerHTML = blocked.length ? '<p class="pl-note">These open tasks hold back the most others.</p>' + list(worst, t => '<span class="badge b-should">blocks ' + holds[t.k] + '</span>', '', 6) : '<p class="empty">Every open task can start.</p>';
  drawSchedule();
};
function drawSchedule() {
  const s = schedule(PACE.workers), limit = DAYS * PACE.hours, days = s.hours / PACE.hours, box = $('#ov-plan');
  if (!s.rows.length) { box.innerHTML = '<div class="hok"><b>All work is done.</b></div>'; return; }
  let need = 0;
  if (s.hours > limit && s.chain <= limit) for (need = PACE.workers + 1; need <= 60 && schedule(need).hours > limit;) need++;
  const verdict = s.hours <= limit + 1e-9 ? '<div class="hok"><b>It fits.</b> The open work takes ' + round1(days) + ' days at this pace.</div>'
    : '<div class="hwarn"><b>It does not fit.</b> The open work takes ' + round1(days) + ' days at this pace. ' + (s.chain > limit ? 'The longest chain of tasks alone is ' + round1(s.chain) + ' h, and ' + DAYS + ' days have ' + limit + ' h: more hands do not help, longer days or smaller tasks do.' : need <= 60 ? 'With ' + need + ' tasks at the same time it fits.' : 'Even 60 tasks at the same time do not fit.') + '</div>';
  const span = Math.max(limit, s.hours), at = h => (h / span * 100) + '%', dayLines = [];
  for (let d = 1; d * PACE.hours < span; d++) dayLines.push('<i class="ov-day" style="left:' + at(d * PACE.hours) + '"></i>');
  const when = h => { const d = Math.min(Math.floor(h / PACE.hours + 1e-9), 1e6); return 'day ' + (d + 1) + ', hour ' + round1(h - d * PACE.hours); };
  box.innerHTML = verdict + '<div class="ov-gantt"><div class="ov-row ov-head"><span></span><div class="ov-track">' + [...Array(Math.ceil(span / PACE.hours - 1e-9))].map((_, d) => '<b style="left:' + at(d * PACE.hours) + '">Day ' + (d + 1) + '</b>').join('') + '</div><span></span></div>' +
    WAVES.map((wave, i) => '<p class="eyebrow">Wave ' + (i + 1) + (wave.length > 1 ? ' · ' + wave.length + ' phases side by side' : '') + '</p>' + wave.map(p => {
      const l = p.tasks.map(t => BYK[t.k]), open = s.rows.filter(x => x.t.ph === p.id), part = sum(l.map(t => t.e * frac(t))) / phaseHours(p) * 100;
      const from = Math.min(...open.map(x => x.start)), to = Math.max(...open.map(x => x.end));
      return '<div class="ov-row"><span><b class="mono">' + p.id + '</b> ' + esc(p.n) + '<small>' + l.filter(isD).length + '/' + l.length + ' tasks · ' + phaseHours(p) + ' h</small></span><div class="ov-track">' + dayLines.join('') +
        (open.length ? '<i class="ov-bar" style="left:' + at(from) + ';width:' + at(to - from) + '" title="' + when(from) + ' to ' + when(to) + '"><em style="width:' + part + '%"></em></i>' : '') + '</div><small class="mono">' + (open.length ? when(to) : 'done') + '</small></div>';
    }).join('')).join('') + '</div><p class="pl-note">' + HOURS_NOTE + ' Calculated from the open tasks, their dependencies and the files they share: ' + Math.round(s.work) + ' h of work, longest chain ' + round1(s.chain) + ' h. The longest remaining chain always goes first.</p>' + planNotes();
}
const planNotes = () => { const m = META.schedule || {}; return (m.plan || []).length ? '<details class="pdet"><summary class="more">The plan in words</summary><ul class="plain-ul">' + m.plan.concat(m.mustRunInParallel || []).map(x => '<li>' + esc(x) + '</li>').join('') + '</ul></details>' : ''; };
