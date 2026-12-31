/* ==== prompts: the text a worker gets ==== */
const section = (name, lines) => [].concat(lines).flatMap(x => String(x).split('\n')).map((x, i) => (i ? '' : name).padEnd(10) + x);
const skillText = id => { const s = TEXTS.skills[id]; return s ? ['[' + id + '] Use when: ' + s.useWhen, ...s.steps.map((x, i) => '  ' + (i + 1) + ') ' + x), '  Right: ' + s.right, '  Wrong: ' + s.wrong, '  Proof: ' + s.proof] : []; };
const testLines = a => [
  ...(a.ports || []).map(x => 'Write the cases ' + x),
  ...(a.newTests || []).map(x => 'Write ' + x[0] + ': ' + x[1]),
  ...(a.greenRefs || []).map(x => 'Turn green ' + x),
  ...(a.greensNew || []).map(x => 'Turn green ' + x)];
/* Needs loadTexts() first. */
function atomPrompt(id) {
  const a = ATOM_BY[id], t = BYK[a.task], tests = testLines(a);
  return ['ATOM ' + id + ' | role: ' + a.role,
    ...section('GOAL', a.goal), ...section('WHY', a.why),
    ...section('READ', a.read.length ? a.read.map(r => r[0] + ' (' + r[1] + ')').concat('Nothing else.') : 'Nothing in the project.'),
    ...section('FACTS', a.facts.length ? a.facts.map(f => f + ': ' + (TEXTS.facts[f] || {}).text) : 'None beyond this prompt.'),
    ...section('SKILLS', a.skills.length ? a.skills.flatMap(skillText) : 'None.'),
    ...section('DO', a.do.map((x, i) => (i + 1) + '. ' + x)),
    ...(tests.length ? section('TESTS', tests.concat('The Rust names are in blueprint/ledger.csv.')) : []),
    ...section('WRITE', a.write.concat('No other file.', 'Branch: ' + t.branch)),
    ...section('INSTEAD', a.instead.length ? a.instead.map(x => 'Not ' + x[0] + ', but ' + x[1] + '.') : 'Not a guess, but NEED with one question.'),
    ...section('PROOF', [a.proof.cmd, 'Success: ' + a.proof.success]),
    ...section('ANSWER', 'DONE with the output of the proof, NEED: <question> or FAIL: <reason>. Then stop.')].join('\n');
}
const promptFor = t => ['You coordinate task ' + t.k + ': ' + t.t + '. You do not write code and do not judge results.',
  'Its issue is ' + (issueOf(t.k) ? REPO_URL + '/issues/' + issueOf(t.k) : 'the one with ' + t.k + ' in its title in ' + BLUEPRINT.repository) + '.', 'Repeat:',
  '1. Take the first atom whose box is open and whose earlier atoms are ticked.',
  '2. Give its text, unchanged, to a fresh session with the role it names. The tester of a task never builds it, and neither audits it.',
  '3. Run its proof yourself. Only when the output matches, run: python3 blueprint/tools/sync.py tick <atom id>',
  '4. On a failure, give the exact error to the same session once. After a second failure, stop and report.',
  'When every box is ticked and the gates are green: merge, then run python3 blueprint/tools/sync.py complete ' + t.k + ', write the state file to the page, and read it back.'].join('\n');
const globalRulesBlock = () => ['GLOBAL RULES, for every task:', ...GLOBAL_RULES.map((r, i) => (i + 1) + '. ' + r)].join('\n');
const withRules = body => body + '\n\n' + globalRulesBlock();
const agentPromptFor = a => {
  const owns = (a.owns || []).map(k => BYK[k]).filter(Boolean);
  return ['You are the ' + a.name + ' of ' + META.project + '.', '', 'YOUR MANDATE', a.mandate, '', 'WHEN YOU ARE USED', a.when, '',
    'GUARDRAILS', ...(a.guardrails || []).map(x => '  - ' + x), '', 'TOOLS: ' + ((a.tools || []).join(', ') || 'read only'), '',
    'OUTPUT', a.output, '', 'ESCALATE WHEN', a.escalate, '', 'TASKS YOU OWN (' + owns.length + ' · ' + agentHours(a) + ' h)', ...owns.map(t => '  ' + t.k + ' [' + t.e + 'h] ' + t.t), '',
    'DEFINITION OF DONE', ...(BLUEPRINT.dod || []).map(x => '  - ' + x), '', globalRulesBlock()].join('\n');
};
/* Gaps of a saved prompt. The first two fill themselves, the others need a choice. */
const HOLES = { project: () => META.project, agents_root: () => ((BLUEPRINT.agentFiles || {}).root || 'agents/'), task_id: c => c.task, task_prompt: c => BYK[c.task] ? promptFor(BYK[c.task]) : '', mock_id: c => c.mock };
const holesOf = body => [...String(body).matchAll(/\{\{\s*([\w]+)\s*\}\}/g)].map(m => m[1]);
const fillVars = (body, c) => String(body).replace(/\{\{\s*([\w]+)\s*\}\}/g, (all, n) => (HOLES[n] && HOLES[n](c || {})) || all);
