/* ==== model: the plan, what is done, what is ready ==== */
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = s => String(s == null ? '' : s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const pad2 = n => String(n).padStart(2, '0');
const sum = l => l.reduce((a, b) => a + b, 0);
const round1 = n => Math.round(n * 10) / 10;

const BLUEPRINT = JSON.parse($('#plan-data').textContent);
const RENDER = {};   // view id -> draws the view once, on its first visit
const REFRESH = {};  // view id -> draws again what progress changes

/* The page works without storage: it then forgets the theme and nothing else. */
const NS = 'barpraza-blueprint:';
const lsGet = (k, d) => { try { const v = localStorage.getItem(NS + k); return v == null ? d : JSON.parse(v); } catch (e) { return d; } };
const lsSet = (k, v) => { try { localStorage.setItem(NS + k, JSON.stringify(v)); } catch (e) { /* no storage here */ } };

const META = BLUEPRINT.meta;
const ROLES = BLUEPRINT.roles || {}, TIERS = BLUEPRINT.tiers || {};
const STAGES = BLUEPRINT.stages || [], PHASES = BLUEPRINT.phases || [];
const API = BLUEPRINT.api || [], API_BY = Object.fromEntries(API.map(a => [a.id, a]));
const AGENTS = BLUEPRINT.agents || [], GLOBAL_RULES = BLUEPRINT.globalRules || [];
const REPO_URL = 'https://github.com/' + BLUEPRINT.repository;
const BLOCKS = ['Entry', 'Research', 'Council', 'Contract', 'Temporary skills', 'Test design', 'Tests first', 'Build', 'Harden', 'Integrate', 'Audit', 'Learn', 'Close'];
const LAYER_NAMES = { unit: 'Unit', integration: 'Integration', smoke: 'Smoke', e2e: 'End to end', security: 'Security', speed: 'Speed', lean: 'Lean' };
const LEAN_LABEL = 'Local lean checks, not committed';
const rc = r => (ROLES[r] && ROLES[r].c) || '--r-leg';
const safeUrl = u => /^https:\/\//i.test(String(u || '')) ? String(u) : '';

/* Tasks and atoms, in plan order. */
const ALL = [], BYK = Object.create(null), ATOMS = [], ATOM_BY = Object.create(null);
PHASES.forEach(p => (p.tasks || []).forEach(line => {
  const t = Object.assign({ unblocks: [] }, BLUEPRINT.tasks[line.k], line, { ph: p.id, stage: p.stage });
  t.atoms.forEach(a => { a.task = t.k; a.key = a.id; ATOMS.push(a); ATOM_BY[a.id] = a; });
  t.keys = t.atoms.map(a => a.id);
  ALL.push(t); BYK[t.k] = t;
}));
ALL.forEach(t => t.deps.forEach(k => BYK[k].unblocks.push(t.k)));
const PHASE_BY = Object.fromEntries(PHASES.map(p => [p.id, p]));
const AGENT_OF = {};
AGENTS.forEach(a => (a.owns || []).forEach(k => { AGENT_OF[k] = AGENT_OF[k] || a; }));
ALL.forEach(t => { t.agent = AGENT_OF[t.k] || null; });
const agentHours = a => sum((a.owns || []).map(k => BYK[k] ? BYK[k].e : 0));

/* Done comes from the GitHub issues only: a closed issue, or a ticked atom in an open one. */
let STATE = { updatedAt: '', tasks: {} };
const DONE = Object.create(null);
function useState(state) {
  STATE = state;
  ALL.forEach(t => {
    const s = state.tasks[t.k] || { state: 'open', atoms: [] };
    t.closed = s.state === 'closed';
    t.keys.forEach(k => { DONE[k] = t.closed || s.atoms.includes(k); });
  });
}
const frac = t => t.closed ? 1 : t.keys.filter(k => DONE[k]).length / t.keys.length;
const isD = t => t.closed;
const blockers = t => t.deps.filter(k => !isD(BYK[k]));
const status = t => isD(t) ? 'done' : frac(t) > 0 ? 'progress' : blockers(t).length ? 'blocked' : 'idle';
const STATUS_LABEL = { done: 'done', progress: 'in progress', blocked: 'blocked', idle: 'ready' };
const statusBadge = t => '<span class="badge ' + ({ done: 'b-ph', progress: 'b-fk', blocked: 'b-should', idle: '' }[status(t)]) + '">' + STATUS_LABEL[status(t)] + '</span>';
const waitsFor = a => a.after.flatMap(x => BYK[x] ? (isD(BYK[x]) ? [] : [x]) : DONE[x] ? [] : [x]);
const atomStatus = a => DONE[a.id] ? 'done' : waitsFor(a).length ? 'locked' : 'ready';

/* The issue number comes from the live state, or from the map made when the issues were created. */
const issueOf = k => { const s = STATE.tasks[k]; return (s && s.issue) || (BLUEPRINT.issues || {})[k] || 0; };
const issueLink = (k, text) => issueOf(k) ? '<a class="ghl" href="' + REPO_URL + '/issues/' + issueOf(k) + '" target="_blank" rel="noopener" title="Open the GitHub issue of ' + k + '">' + (text || '#' + issueOf(k)) + '</a>' : '';

/* Original test cases, counted on the atom that turns them green: { service: [same, adapted] } */
const PARITY = BLUEPRINT.parity;  // service -> { same, adapted, retired }
const SERVICES = Object.keys(PARITY);
function casesDone() {
  const done = Object.fromEntries(SERVICES.map(s => [s, [0, 0]]));
  ATOMS.forEach(a => { if (DONE[a.id]) Object.entries(a.greens || {}).forEach(([s, n]) => { done[s][0] += n[0]; done[s][1] += n[1]; }); });
  return done;
}

/* Hours, waves and the longest chain */
const HOURS = sum(ALL.map(t => t.e)), NSTEPS = ATOMS.length;
const hpDay = META.hoursPerDay || 8, dpWeek = META.daysPerWeek || 5;
const phaseHours = p => sum((p.tasks || []).map(t => t.e));
const stageTasks = s => ALL.filter(t => t.stage === s.id);
/* Tasks sorted so that every task comes after the tasks it needs. */
const ORDER = (function () {
  const out = [], seen = new Set();
  const visit = t => { if (seen.has(t.k)) return; seen.add(t.k); t.deps.forEach(k => visit(BYK[k])); out.push(t); };
  ALL.forEach(visit); return out;
})();
const CP = (function () {
  const length = {}, from = {}; let end = null;
  ORDER.forEach(t => {
    const best = t.deps.reduce((a, k) => a === null || length[k] > length[a] ? k : a, null);
    from[t.k] = best; length[t.k] = t.e + (best ? length[best] : 0);
    if (!end || length[t.k] > length[end]) end = t.k;
  });
  const set = new Set(); for (let k = end; k; k = from[k]) set.add(k);
  return { set, hours: end ? length[end] : 0, tasks: set.size };
})();
const WAVE = {};
ORDER.forEach(t => { WAVE[t.k] = Math.max(0, ...t.deps.map(k => WAVE[k] + 1)); });
const PHASE_NEEDS = Object.fromEntries(PHASES.map(p => [p.id, new Set()]));
ALL.forEach(t => t.deps.forEach(k => { if (BYK[k].ph !== t.ph) PHASE_NEEDS[t.ph].add(BYK[k].ph); }));

/* Two paths conflict when they are equal or one is a folder that holds the other. */
const pathsConflict = (a, b) => a === b || (a.endsWith('/') && b.startsWith(a)) || (b.endsWith('/') && a.startsWith(b));
const fileConflicts = (t1, t2) => t1.files.flatMap(a => t2.files.filter(b => pathsConflict(a, b)).map(b => a === b ? a : a + ' ~ ' + b));
/* A batch is a set of tasks of one wave that share no file. */
function conflictFree(tasks) {
  const groups = [];
  tasks.forEach(t => { const g = groups.find(g => g.every(x => !fileConflicts(x, t).length)); g ? g.push(t) : groups.push([t]); });
  return groups;
}
function batchesFor(tasks) {
  const waves = [...new Set(tasks.map(t => WAVE[t.k]))].sort((a, b) => a - b);
  return waves.flatMap(w => conflictFree(tasks.filter(t => WAVE[t.k] === w)).map((g, i) => ({ wave: w, part: i, tasks: g })));
}

/* When each open task runs with this many workers: the same rules as tools/schedule.py. A task starts when the
   tasks it needs are done and nobody writes one of its files. The longest remaining chain goes first. */
function schedule(workers) {
  const left = ALL.filter(t => !isD(t)), hours = t => t.e * (1 - frac(t)), tail = {};
  [...ORDER].reverse().forEach(t => { tail[t.k] = hours(t) + Math.max(0, ...t.unblocks.map(k => tail[k])); });
  const sharedFile = (a, b) => a.files.some(f => !f.endsWith('/') && b.files.includes(f));
  const done = new Set(ALL.filter(isD).map(t => t.k)), rows = [];
  let waiting = left.slice().sort((a, b) => tail[b.k] - tail[a.k] || (a.k < b.k ? -1 : 1)), running = [], now = 0;
  while (waiting.length || running.length) {
    waiting = waiting.filter(t => {
      if (running.length >= workers || !t.deps.every(k => done.has(k)) || running.some(r => sharedFile(t, r.t))) return true;
      const row = { t, start: now, end: now + hours(t) }; running.push(row); rows.push(row); return false;
    });
    now = Math.min(...running.map(r => r.end));
    running = running.filter(r => { if (r.end > now) return true; done.add(r.t.k); return false; });
  }
  return { rows, hours: now, chain: Math.max(0, ...left.map(t => tail[t.k])), work: sum(left.map(hours)) };
}

/* Larger data lies beside the page and is read once, when a view needs it. */
const FILES = {};
function load(name) {
  return FILES[name] = FILES[name] || fetch('data/' + name + '.json').then(r => { if (!r.ok) throw new Error('data/' + name + '.json answered ' + r.status); return r.json(); })
    .catch(e => { delete FILES[name]; throw e; });
}
/* The full text of every atom, with the facts and skills it names. */
let TEXTS = null;
async function loadTexts() {
  if (TEXTS) return;
  const [atoms, notes] = await Promise.all([load('atoms'), load('facts')]);
  atoms.forEach(a => { if (ATOM_BY[a.id]) Object.assign(ATOM_BY[a.id], a); });
  TEXTS = notes;
}
