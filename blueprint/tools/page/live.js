/* ==== live: the state of the GitHub issues, from the page's database ==== */
/* Everything here is text from outside: only known ids, whole numbers and known words get through. */
function cleanState(raw) {
  const tasks = {}, from = raw && typeof raw.tasks === 'object' && raw.tasks ? raw.tasks : {};
  ALL.forEach(t => {
    const s = from[t.k]; if (!s || typeof s !== 'object') return;
    tasks[t.k] = { issue: Number.isInteger(s.issue) && s.issue > 0 ? s.issue : 0, state: s.state === 'closed' ? 'closed' : 'open',
      closedAt: String(s.closedAt || ''), atoms: (Array.isArray(s.atoms) ? s.atoms : []).filter(k => t.keys.includes(k)) };
  });
  return { updatedAt: String(raw && raw.updatedAt || ''), tasks };
}
const LIVE = { word: 'waiting' }; // waiting, live, empty, off
function syncText() {
  const at = Date.parse(STATE.updatedAt);
  if (!at) return 'Never synced';
  const min = Math.max(0, Math.round((Date.now() - at) / 60000));
  const ago = min < 1 ? 'just now' : min < 60 ? min + ' min ago' : min < 2880 ? Math.round(min / 60) + ' h ago' : Math.round(min / 1440) + ' days ago';
  return 'Last synced ' + new Date(at).toLocaleString('en-GB', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }) + ', ' + ago;
}
function drawLive() {
  const note = { live: 'Live. Every completed issue shows here at once.', waiting: 'Looking for live progress.', empty: 'No live progress is stored yet.', off: 'Live progress is not available in this view. This is the state saved with the page.' }[LIVE.word];
  const bar = $('#livebar'); bar.className = 'livebar ' + LIVE.word;
  bar.innerHTML = '<i></i><b>' + esc(syncText()) + '</b><span>' + esc(note) + '</span>';
}
async function startLive() {
  useState(cleanState(BLUEPRINT.savedState));
  setInterval(drawLive, 60000);
  const off = setTimeout(() => { if (LIVE.word === 'waiting') { LIVE.word = 'off'; drawLive(); } }, 10000);
  const stop = () => { clearTimeout(off); if (LIVE.word !== 'live') LIVE.word = 'off'; drawLive(); };
  try {
    const db = window.claude && typeof window.claude.use === 'function' ? await window.claude.use('db') : null;
    if (!db) { stop(); return; }
    db.doc('progress/state').onSnapshot(snap => {
      clearTimeout(off);
      if (snap.exists) { LIVE.word = 'live'; useState(cleanState(snap.data())); } else if (LIVE.word !== 'live') LIVE.word = 'empty';
      drawLive(); refreshAll();
    }, stop);
  } catch (e) { stop(); }
}
