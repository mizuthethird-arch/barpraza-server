/* ==== boot: tabs, theme, first view ==== */
const has = l => (Array.isArray(l) ? l.length : Object.keys(l || {}).length);
const B = BLUEPRINT, tables = sum(Object.values(B.schema || {}).map(s => Object.keys(s.t).length));
/* [id, name, count]. A view without data gets no tab. */
const MAIN = [['overview', 'Overview', ''], ['roadmap', 'Roadmap', ALL.length], ['parity', 'Parity', sum(SERVICES.map(s => sum(Object.values(PARITY[s])))).toLocaleString('en-GB')], ['layers', 'Test layers', Object.keys(LAYERS).length], ['pipeline', 'Pipeline', NSTEPS], ['parallel', 'Parallel work', ''], ['review', 'Risks', has(B.risks)]];
const MORE = [['tracks', 'Role tracks', has(ROLES)], ['roles', 'Roles', has(ROLES)], ['agents', 'Agents', has(AGENTS)], ['prompts', 'Prompts', has(B.prompts)], ['trace', 'Traceability', has(API) + tables], ['architecture', 'Architecture', has(B.stack)], ['modules', 'Modules', has(B.modules)], ['schema', 'Data', tables], ['surfaces', 'Interfaces', has(API)], ['screens', 'Screens', has(B.screens)], ['design', 'Design', has((B.design || {}).sections)], ['integrations', 'Integrations', has(B.integrations)], ['mocks', 'Mocks', has(B.mocks)], ['playbooks', 'Playbooks', has(B.journeys) + has(B.flows) + has(B.playbooks)], ['plan', 'Plan lab', Math.round(HOURS) + 'h'], ['compliance', 'Compliance', has(B.comp)]].filter(v => v[2]);
const VIEWS = MAIN.concat(MORE);
const tab = ([k, name, n]) => '<a class="tab" href="#' + k + '" data-view="' + k + '">' + name + (n === '' ? '' : '<span>' + n + '</span>') + '</a>';
$('#tabs').innerHTML = MAIN.map(tab).join('') + '<details class="more-tabs" id="more"><summary class="tab" id="more-name">Reference</summary><div>' + MORE.map(tab).join('') + '</div></details>';
$('#views').innerHTML = VIEWS.map(([k, name]) => '<section class="view" id="v-' + k + '" aria-label="' + name + '" hidden></section>').join('');

const DRAWN = {}; // view -> true when it shows the newest progress
let NOW = '';
function refreshView(k) {
  try { if (!(k in DRAWN)) RENDER[k]($('#v-' + k)); else if (!DRAWN[k] && REFRESH[k]) REFRESH[k](); }
  catch (e) { console.error('view ' + k, e); $('#v-' + k).innerHTML = '<div class="hbad"><b>This view could not be drawn.</b> ' + esc(e.message) + '</div>'; }
  DRAWN[k] = true;
}
/* Progress changed: draw the open view again, the others when they are opened. */
function refreshAll() { Object.keys(DRAWN).forEach(k => { DRAWN[k] = false; }); refreshView(NOW); $$('.ast[data-ast]').forEach(b => { b.outerHTML = atomBadge(b.dataset.ast); }); }
function show() {
  const h = location.hash.slice(1), task = h.match(/^task-(T\d{3})$/);
  if (task) { goTask(task[1]); return; }
  NOW = VIEWS.some(v => v[0] === h) ? h : 'overview';
  VIEWS.forEach(([k]) => { $('#v-' + k).hidden = k !== NOW; });
  $$('.tab[data-view]').forEach(a => a.dataset.view === NOW ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current'));
  const inMore = MORE.find(v => v[0] === NOW), more = $('#more-name');
  more.textContent = inMore ? 'Reference: ' + inMore[1] : 'Reference'; inMore ? more.setAttribute('aria-current', 'page') : more.removeAttribute('aria-current');
  $('#more').open = false; refreshView(NOW);
}
$('#subtitle').textContent = META.subtitle || ''; $('#title').textContent = META.title || 'Bar Praza Server blueprint'; $('#pitch').textContent = META.pitch || '';
const THEMES = [null, 'light', 'dark'];
function setTheme(mode) {
  if (mode) document.documentElement.dataset.theme = mode; else if (lsGet('theme', null)) delete document.documentElement.dataset.theme;
  $('#theme-toggle').textContent = 'Theme: ' + (mode || 'auto'); lsSet('theme', mode);
}
setTheme(THEMES.includes(lsGet('theme', null)) ? lsGet('theme', null) : null);
$('#theme-toggle').addEventListener('click', () => setTheme(THEMES[(THEMES.indexOf(lsGet('theme', null)) + 1) % 3]));
startLive(); drawLive(); show();
addEventListener('hashchange', () => { show(); scrollTo(0, 0); });
