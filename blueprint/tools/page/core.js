/* ==== core: clipboard, windows, task and atom details ==== */
const say = s => { const l = $('#live'); l.textContent = ''; setTimeout(() => { l.textContent = s; }, 30); };
/* `text` may be a function that first loads what it needs. A refused clipboard shows the text to copy by hand. */
async function copyText(btn, text, host) {
  const label = btn.dataset.label = btn.dataset.label || btn.textContent;
  let value = '';
  try { value = typeof text === 'function' ? await text() : text; } catch (e) { btn.textContent = 'Not loaded'; say('The text could not be loaded.'); return; }
  try { await navigator.clipboard.writeText(value); say('Copied.'); btn.textContent = 'Copied'; }
  catch (e) {
    let area = host && host.querySelector('textarea.ptxt');
    if (!area && host) { area = document.createElement('textarea'); area.className = 'ptxt'; area.readOnly = true; area.setAttribute('aria-label', 'Text to copy'); host.appendChild(area); }
    if (area) { area.value = value; area.focus(); area.select(); }
    btn.textContent = 'Select and copy';
  }
  setTimeout(() => { btn.textContent = label; }, 1800);
}

let BACK_TO = null; // what had the focus before the window opened
function openModal(title, body, o = {}) {
  const back = $('#modal'); if (back.hidden) BACK_TO = document.activeElement;
  back.innerHTML = '<div class="modal' + (o.wide ? ' wide' : '') + '" role="dialog" aria-modal="true" aria-labelledby="m-title"><div class="mh"><div>' + (o.eyebrow ? '<div class="eyebrow">' + esc(o.eyebrow) + '</div>' : '') + '<h2 id="m-title">' + esc(title) + '</h2></div><button class="mx" data-close aria-label="Close">×</button></div>' +
    '<div class="mb">' + body + '</div>' + (o.footer ? '<div class="mf">' + o.footer + '</div>' : '') + '</div>';
  back.hidden = false; document.body.style.overflow = 'hidden';
  (back.querySelector(o.focus || '.mf button') || back.querySelector('.mx')).focus();
}
function closeModal() {
  const back = $('#modal'); if (back.hidden) return;
  back.hidden = true; back.innerHTML = ''; document.body.style.overflow = '';
  if (BACK_TO && BACK_TO.isConnected) BACK_TO.focus();
}

const tierName = t => (TIERS[t.p] || ['?'])[0];
const roleChip = r => '<span class="rchip" style="--c:var(' + rc(r) + ')" title="' + esc((ROLES[r] || {}).n || r) + '">' + esc(r) + '</span>';
const chipGo = k => BYK[k] ? '<button class="tchip" data-go="' + k + '" title="' + esc(BYK[k].t) + '">' + k + '</button>' : '<span class="tchip">' + esc(k) + '</span>';
const apiChip = id => API_BY[id] ? '<button class="tchip" data-api="' + esc(id) + '" title="' + esc(API_BY[id].summary) + '">' + esc(id) + '</button>' : '<span class="tchip">' + esc(id) + '</span>';
const atomChip = k => ATOM_BY[k] ? '<button class="tchip" data-atom="' + k + '" title="' + esc(ATOM_BY[k].t) + '">' + k + '</button>' : '<span class="tchip">' + esc(k) + '</span>';
const anyChip = k => BYK[k] ? chipGo(k) : atomChip(k);
const layerChips = l => l.map(x => '<span class="badge lay lay-' + x + '"' + (x === 'lean' ? ' title="' + LEAN_LABEL + '"' : '') + '>' + (x === 'lean' ? LEAN_LABEL : esc(LAYER_NAMES[x] || x)) + '</span>').join(' ');
const casesOf = a => sum(Object.values(a.greens || {}).map(n => n[0] + n[1]));

const ATOM_WORD = { done: ['done', 'b-ph'], ready: ['ready', 'b-fk'], locked: ['waits', ''] };
const atomBadge = k => { const s = ATOM_WORD[atomStatus(ATOM_BY[k])]; return '<span class="badge ast ' + s[1] + '" data-ast="' + k + '">' + s[0] + '</span>'; };
const needsText = a => a.needs === 'person' ? ' · a person does this' : a.needs === 'large' ? ' · larger model' : '';
const atomRow = a => '<li class="at">' + atomBadge(a.id) + '<button class="lnk at-t" data-atom="' + a.id + '"><span class="mono">' + a.id + '</span> ' + esc(a.t) + '</button><small>' + esc(a.role) + (a.layer ? ' · ' + (a.layer === 'lean' ? LEAN_LABEL : esc(LAYER_NAMES[a.layer])) : '') + (casesOf(a) ? ' · ' + casesOf(a) + ' cases' : '') + needsText(a) + '</small><button class="cp" data-acopy="' + a.id + '" aria-label="Copy prompt of ' + a.id + '">Copy prompt</button></li>';
const atomList = l => l.length ? '<ul class="ats">' + l.map(atomRow).join('') + '</ul>' : '<p class="empty">None.</p>';
const blockName = n => 'Block ' + n + ' · ' + BLOCKS[n];
const atomsByBlock = t => BLOCKS.map((n, i) => [i, t.atoms.filter(a => a.block === i)]).filter(x => x[1].length)
  .map(([i, l]) => '<h4 class="at-h">' + blockName(i) + ' <span class="mono small muted">' + l.length + '</span></h4>' + atomList(l)).join('');

function detailHtml(t) {
  const files = l => '<div class="filechips">' + (l.map(f => '<span>' + esc(f) + '</span>').join('') || '<span>-</span>') + '</div>';
  return '<dl class="kv dkv"><dt>Goal</dt><dd>' + esc(t.goal) + '</dd><dt>Done when</dt><dd>' + esc(t.dw) + '</dd>' +
    '<dt>See it</dt><dd><code class="mono-inline">' + esc(t.demo) + '</code></dd>' +
    '<dt>Issue</dt><dd>' + (issueLink(t.k, 'Issue #' + issueOf(t.k) + ' on GitHub') || 'not created yet') + '</dd>' +
    '<dt>Branch</dt><dd class="mono">' + esc(t.branch) + '</dd>' +
    '<dt>Test layers</dt><dd>' + (layerChips(t.layers) || 'no test of its own') + '</dd>' +
    '<dt>Writes</dt><dd>' + files(t.files) + '</dd><dt>Reads</dt><dd>' + files(t.reads) + '</dd>' +
    '<dt>Needs</dt><dd>' + (t.deps.map(chipGo).join(' ') || 'nothing') + '</dd><dt>Unblocks</dt><dd>' + (t.unblocks.map(chipGo).join(' ') || 'nothing') + '</dd>' +
    (t.surf.length ? '<dt>Interfaces</dt><dd>' + t.surf.map(apiChip).join(' ') + '</dd>' : '') +
    (t.tables.length ? '<dt>Tables</dt><dd class="mono">' + t.tables.map(esc).join('<br>') + '</dd>' : '') +
    (t.mocks.length ? '<dt>Mocks</dt><dd class="mono">' + t.mocks.map(esc).join('<br>') + '</dd>' : '') + '</dl>' + atomsByBlock(t);
}
function openTask(k) {
  const t = BYK[k]; if (!t) return;
  openModal(t.k + ' · ' + t.t, '<p>' + esc(t.d) + '</p><div class="a-meta"><span class="tier t-' + t.p + '">' + tierName(t) + '</span>' + roleChip(t.r) + '<span class="eff mono">' + t.e + 'h</span>' + statusBadge(t) + '<span class="badge b-ph">' + t.stage + ' · ' + t.ph + '</span>' + (t.agent ? '<span class="badge">' + esc(t.agent.name) + '</span>' : '') + '</div>' + detailHtml(t),
    { eyebrow: PHASE_BY[t.ph].n, wide: true, footer: '<button class="btn" data-roadmap="' + k + '">Show in roadmap</button><button class="btn primary" data-tprompt="' + k + '">Copy coordinator prompt</button>' });
}

/* An atom: its full prompt, and the original cases it writes or turns green, with their Rust tests. */
async function openAtom(id) {
  const a = ATOM_BY[id], t = BYK[a.task], wait = waitsFor(a);
  openModal(id + ' · ' + a.t, '<div class="a-meta">' + atomBadge(id) + '<span class="badge">' + blockName(a.block) + '</span><span class="badge">' + esc(a.role) + '</span>' + (a.needs !== 'small' ? '<span class="badge b-int">' + esc(needsText(a).slice(3)) + '</span>' : '') + (a.risk !== 'none' ? '<span class="badge b-should">risk ' + esc(a.risk) + '</span>' : '') + (a.layer ? layerChips([a.layer]) : '') + (issueLink(a.task, 'Tick it in issue #' + issueOf(a.task))) + '</div>' +
    (wait.length ? '<div class="hwarn"><b>Not yet.</b> First finish ' + wait.slice(0, 12).map(anyChip).join(' ') + (wait.length > 12 ? ' and ' + (wait.length - 12) + ' more' : '') + '.</div>' : '') +
    '<pre class="code a-prompt" id="a-prompt" tabindex="0" aria-label="Prompt">Loading…</pre><div id="a-cases"></div>',
    { eyebrow: a.task + ' · ' + t.t, wide: true, focus: '[data-acopy]', footer: '<button class="btn" data-go="' + a.task + '">All atoms of ' + a.task + '</button><button class="btn primary" data-acopy="' + id + '">Copy prompt</button>' });
  const box = $('#a-prompt'), cases = $('#a-cases');
  try {
    await loadTexts(); box.textContent = atomPrompt(id);
    const refs = (a.ports || []).concat(a.greenRefs || []);
    if (!refs.length) return;
    const rows = casesIn(await loadCases(), refs);
    cases.innerHTML = '<details class="pdet"><summary class="more">' + rows.length + ' original cases and their Rust tests</summary><div class="tblwrap">' + caseTable(rows) + '</div></details>';
  } catch (e) { box.textContent = 'The text of this atom could not be loaded (' + e.message + '). It is also in the issue of ' + a.task + '.'; }
}

document.addEventListener('click', e => {
  const hit = s => e.target.closest(s);
  if (hit('[data-close]') || e.target.id === 'modal') { closeModal(); return; }
  let b;
  if (b = hit('[data-go]')) { e.preventDefault(); openTask(b.dataset.go); }
  else if (b = hit('[data-api]')) { e.preventDefault(); openApi(b.dataset.api); }
  else if (b = hit('[data-roadmap]')) { closeModal(); goTask(b.dataset.roadmap); }
  else if (b = hit('[data-tprompt]')) copyText(b, promptFor(BYK[b.dataset.tprompt]), b.closest('.modal') ? $('#modal .mb') : b.closest('.tm'));
  else if (b = hit('[data-acopy]')) copyText(b, async () => { await loadTexts(); return atomPrompt(b.dataset.acopy); }, b.closest('.modal') ? $('#modal .mb') : b.closest('.at'));
  else if (b = hit('[data-atom]')) openAtom(b.dataset.atom);
  if (!hit('#more') && $('#more')) $('#more').open = false;
});
document.addEventListener('keydown', e => {
  if (e.key === 'Escape') { closeModal(); if ($('#more')) $('#more').open = false; }
  if (e.key !== 'Tab' || $('#modal').hidden) return;
  const l = $$('#modal button,#modal input,#modal textarea,#modal select,#modal a[href],#modal summary,#modal [tabindex="0"]').filter(x => x.offsetParent !== null), i = l.indexOf(document.activeElement);
  if (e.shiftKey ? i <= 0 : i === l.length - 1 || i < 0) { e.preventDefault(); l[e.shiftKey ? l.length - 1 : 0].focus(); }
});
