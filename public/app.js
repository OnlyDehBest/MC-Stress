const $ = (id) => document.getElementById(id);
const SVGNS = 'http://www.w3.org/2000/svg';
const MAX_SAMPLES = 3600;
const MAX_LOG_ROWS = 300;
const STORE = 'mc-stress';

const TEXT = {
  en: {
    start: 'Start', stop: 'Stop', idle: 'idle', running: 'running', tabSetup: 'Setup', tabMonitor: 'Monitor',
    secTarget: 'Target', secRamp: 'Ramp', secBehaviour: 'Behaviour', secModules: 'Stress modules',
    host: 'Host', port: 'Port', nickname: 'Nickname', protocolMode: 'Protocol', protocolAuto: 'detect automatically', protocolManual: 'set manually', protocol: 'Protocol number',
    bots: 'Bots', batch: 'Per batch', interval: 'Every ms', viewDistance: 'View distance', spread: 'Dispersal s',
    model: 'Bot model', modeIdle: 'idle: connect and stay at spawn', modeSentry: 'sentry: disperse, then hold (light)', modeSpread: 'spread: disperse wide, then hold', modeWanderer: 'wanderer: disperse, then wander', modeMovement: 'movement: move in place', modeRunner: 'runner: roam constantly, streams chunks', modeVoyager: 'voyager: fast travel, most chunk load',
    swing: 'Swing arm', interact: 'Interact', attack: 'Attack', mine: 'Mine', attackEvery: 'Attack every s', mineEvery: 'Mine every s',
    command: 'Commands (separate with ;)', chat: 'Chat message', actionsEvery: 'Every s', same: 'same', none: 'off',
    modulesNote: 'Heavier than a real player. Teleport, flight, build and throw need an operator and change the world: use a test copy.',
    churn: 'Join/quit every s (0 = off)', teleport: 'Teleport every s', range: 'Teleport range', flight: 'Creative flight', build: 'Build', buildEvery: 'Build every s',
    throw: 'Throw', off: 'off', snowballs: 'snowballs', eggs: 'eggs', throwEvery: 'Throw every s',
    opNeeded: 'Waiting for operator rights. Run this on the server console:', botsOnline: 'Bots online',
    breakingPoint: 'Breaking point', kicksErrors: 'Kicks / errors', moving: 'Moving', rejoins: 'Rejoins / reconnects', reconnect: 'Auto reconnect', reconnectDelay: 'Reconnect after s', chunks: 'Chunks received', onServer: 'Online on server', version: 'Server version',
    csv: 'Download CSV', breakingShort: 'breaks', ready: 'Set the target and press Start.', time: 'Time',
    good: 'Good', high: 'High', over: 'Over budget', low: 'Low', veryLow: 'Very low',
    budget: 'Tick budget 50 ms', nominal: 'Nominal 20', target: 'of {n}', peak: 'peak {n} ms',
    folia: 'Not available on Folia', needsOp: 'Needs operator rights', needsVersion: 'Needs a 1.20.5+ server', pingHint: 'Server list ping', tpsHint: 'From server time updates',
    foot: 'The server must run with <code>online-mode=false</code> and, for fast ramps, <code>connection-throttle: -1</code> (<code>bukkit.yml</code>, or <code>paper-global.yml</code> on 26.4+). MSPT is sent only to operators by 1.20.5+ servers. In offline mode anyone can join with an operator nickname, so <code>deop</code> it after the test.',
  },
  it: {
    start: 'Avvia', stop: 'Ferma', idle: 'fermo', running: 'in corso', tabSetup: 'Configura', tabMonitor: 'Monitor',
    secTarget: 'Bersaglio', secRamp: 'Rampa', secBehaviour: 'Comportamento', secModules: 'Moduli di stress',
    host: 'Host', port: 'Porta', nickname: 'Nickname', protocolMode: 'Protocollo', protocolAuto: 'rileva da solo', protocolManual: 'scelta manuale', protocol: 'Numero di protocollo',
    bots: 'Bot', batch: 'Per ondata', interval: 'Ogni ms', viewDistance: 'View distance', spread: 'Dispersione s',
    model: 'Modello di bot', modeIdle: 'idle: entra e resta allo spawn', modeSentry: 'sentry: si disperde e si ferma (leggero)', modeSpread: 'spread: si disperde lontano e si ferma', modeWanderer: 'wanderer: si disperde e gironzola', modeMovement: 'movement: si muove sul posto', modeRunner: 'runner: corre di continuo, carica chunk', modeVoyager: 'voyager: viaggio veloce, massimo carico chunk',
    swing: 'Muovi braccio', interact: 'Interagisci', attack: 'Attacca', mine: 'Scava', attackEvery: 'Attacco ogni s', mineEvery: 'Scavo ogni s',
    command: 'Comandi (separati da ;)', chat: 'Messaggio in chat', actionsEvery: 'Ogni s', same: 'uguale', none: 'nessuno',
    modulesNote: 'Più pesanti di un giocatore vero. Teletrasporto, volo, costruzione e lancio richiedono un operatore e modificano il mondo: usa una copia di prova.',
    churn: 'Esci/rientra ogni s (0 = no)', teleport: 'Teletrasporto ogni s', range: 'Raggio', flight: 'Volo in creativa', build: 'Costruisci', buildEvery: 'Blocco ogni s',
    throw: 'Lancia', off: 'niente', snowballs: 'palle di neve', eggs: 'uova', throwEvery: 'Lancio ogni s',
    opNeeded: 'In attesa dei permessi operatore. Esegui nella console del server:', botsOnline: 'Bot online',
    breakingPoint: 'Punto di rottura', kicksErrors: 'Kick / errori', moving: 'In movimento', rejoins: 'Rientri / riconnessioni', reconnect: 'Riconnetti i kickati', reconnectDelay: 'Riconnetti dopo s', chunks: 'Chunk ricevuti', onServer: 'Online sul server', version: 'Versione server',
    csv: 'Scarica CSV', breakingShort: 'rottura', ready: 'Imposta il bersaglio e premi Avvia.', time: 'Tempo',
    good: 'Ok', high: 'Alto', over: 'Oltre il limite', low: 'Basso', veryLow: 'Molto basso',
    budget: 'Limite per tick 50 ms', nominal: 'Nominale 20', target: 'su {n}', peak: 'picco {n} ms',
    folia: 'Non disponibile su Folia', needsOp: 'Serve un operatore', needsVersion: 'Serve un server 1.20.5+', pingHint: 'Ping di lista server', tpsHint: 'Dagli aggiornamenti orari del server',
    foot: 'Il server deve avere <code>online-mode=false</code> e, per rampe veloci, <code>connection-throttle: -1</code> (<code>bukkit.yml</code>, oppure <code>paper-global.yml</code> dalla 26.4). Gli MSPT arrivano solo agli operatori, dai server 1.20.5+. In offline chiunque può entrare con il nickname operatore: fai <code>deop</code> a fine test.',
  },
};

const METRICS = {
  mspt: { floor: 50, limit: 50, unit: ' ms', digits: 1, pick: Math.max },
  tps: { floor: 20, limit: 20, unit: '', digits: 1, pick: Math.min },
  bots: { floor: 10, limit: null, unit: '', digits: 0, pick: Math.max },
  ping: { floor: 50, limit: null, unit: ' ms', digits: 0, pick: Math.max },
};

const prefs = JSON.parse(localStorage.getItem(STORE) || '{}');
let lang = prefs.lang || (navigator.language.startsWith('it') ? 'it' : 'en');
let samples = [];
let startedAt = 0;
let breakingPoint = null;
let last = null;
let hover = null;
let running = false;

const t = (key, value) => (TEXT[lang][key] ?? key).replace('{n}', value);
const clockText = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;
const number = (value) => new Intl.NumberFormat(lang).format(value);
const nickname = () => $('nickname').value.trim() || 'Bot';

function save() {
  const form = {};
  for (const field of document.querySelectorAll('#form input, #form select')) {
    form[field.id] = field.type === 'checkbox' ? field.checked : field.value;
  }
  localStorage.setItem(STORE, JSON.stringify({ ...prefs, lang, form }));
}

function restore() {
  for (const [id, value] of Object.entries(prefs.form ?? {})) {
    const field = $(id);
    if (!field) continue;
    if (field.type === 'checkbox') field.checked = value;
    else field.value = value;
  }
}

function syncForm() {
  const shown = { manual: $('protocolMode').value === 'manual', attack: $('attack').checked, mine: $('mine').checked, reconnect: $('reconnect').checked };
  for (const node of document.querySelectorAll('[data-show]')) node.hidden = !shown[node.dataset.show];
  const active = [
    Number($('churnSeconds').value) > 0,
    Number($('teleportSeconds').value) > 0,
    $('flight').checked,
    $('build').checked,
    $('throw').value !== 'off',
  ].filter(Boolean).length;
  $('moduleCount').textContent = active;
  $('moduleCount').hidden = active === 0;
  $('opCommand').textContent = `op ${nickname()}_1`;
}

function translate() {
  document.documentElement.lang = lang;
  for (const node of document.querySelectorAll('[data-i18n]')) {
    const key = node.dataset.i18n;
    if (key === 'foot') node.innerHTML = t(key);
    else node.textContent = t(key);
  }
  $('attackSeconds').placeholder = t('same');
  $('mineSeconds').placeholder = t('same');
  $('chatMessage').placeholder = t('none');
  $('lang').textContent = lang === 'it' ? 'EN' : 'IT';
  const idle = $('log').querySelector('.idle');
  if (idle) idle.textContent = t('ready');
  render(last);
}

function setTheme(theme) {
  document.documentElement.dataset.theme = theme;
}

function appendLog(line, kind) {
  const log = $('log');
  log.querySelector('.idle')?.remove();
  const row = document.createElement('div');
  if (kind) row.className = kind;
  row.textContent = line;
  log.appendChild(row);
  while (log.childElementCount > MAX_LOG_ROWS) log.firstElementChild.remove();
  log.scrollTop = log.scrollHeight;
}

function tile(key, html, hint, badge) {
  const card = document.querySelector(`[data-metric="${key}"]`);
  card.querySelector('.value').innerHTML = html;
  card.querySelector('.hint').textContent = hint;
  const node = card.querySelector('.badge');
  node.hidden = !badge;
  if (badge) {
    node.className = `badge ${badge[0]}`;
    node.textContent = t(badge[1]);
  }
}

function msptHint(s) {
  if (!s?.running || !s.alive) return t('budget');
  if (s.mspt != null) return `${t('budget')} · ${t('peak', Math.round(s.msptMax))}`;
  if (/folia/i.test(s.server?.name ?? '')) return t('folia');
  return t(s.msptAvailable ? 'needsOp' : 'needsVersion');
}

function render(s) {
  const mspt = s?.mspt ?? null;
  const tps = s?.tps ?? null;
  const ping = s?.server?.latency ?? null;
  tile('mspt', mspt == null ? '—' : `${mspt.toFixed(1)}<small> ms</small>`, msptHint(s),
    mspt == null ? null : mspt < 40 ? ['ok', 'good'] : mspt < 50 ? ['warn', 'high'] : ['crit', 'over']);
  tile('tps', tps == null ? '—' : tps.toFixed(1), `${t('nominal')} · ${t('tpsHint')}`,
    tps == null ? null : tps >= 19 ? ['ok', 'good'] : tps >= 15 ? ['warn', 'low'] : ['crit', 'veryLow']);
  tile('bots', s ? `${s.alive ?? 0}<small> ${t('target', s.target ?? 0)}</small>` : '—', '', null);
  tile('ping', ping == null ? '—' : `${ping}<small> ms</small>`, t('pingHint'), null);

  $('k-bp').textContent = breakingPoint == null ? '—' : `~${breakingPoint}`;
  $('k-bp').className = breakingPoint == null ? '' : 'crit';
  $('k-err').textContent = s ? `${s.kicks ?? 0} / ${s.errors ?? 0}` : '—';
  $('k-err').className = (s?.kicks ?? 0) + (s?.errors ?? 0) > 0 ? 'crit' : '';
  $('k-moving').textContent = s ? number(s.moving ?? 0) : '—';
  $('k-rejoins').textContent = s ? `${number(s.rejoins ?? 0)} / ${number(s.reconnects ?? 0)}` : '—';
  $('k-chunks').textContent = s ? number(s.chunks ?? 0) : '—';
  $('k-online').textContent = s?.server?.online ?? '—';
  const version = s?.version ? s.version.split(' (')[0] : null;
  $('k-version').textContent = version ?? '—';
  $('k-version').title = s?.version ?? '';
  $('engine').textContent = s?.version ?? 'multi-proto';

  $('status').className = `status${running ? ' live' : ''}`;
  $('statusTxt').textContent = t(running ? 'running' : 'idle');
  $('clock').textContent = samples.length ? clockText(samples[samples.length - 1].time) : '';
  $('start').disabled = running;
  $('stop').disabled = !running;
  $('form').disabled = running;
  $('csv').disabled = samples.length === 0;
  $('opBanner').hidden = !(running && s?.operator === false);
  drawCharts();
}

function update(s) {
  const live = !!s.running;
  if (live && !running) {
    samples = [];
    startedAt = Date.now();
  }
  running = live;
  breakingPoint = s.breakingPoint ?? (live ? null : breakingPoint);
  last = s;
  if (live) {
    samples.push({
      time: (Date.now() - startedAt) / 1000,
      mspt: s.mspt ?? null,
      tps: s.tps ?? null,
      bots: s.alive ?? 0,
      ping: s.server?.latency ?? null,
    });
    if (samples.length > MAX_SAMPLES) samples.shift();
  }
  render(s);
}

function make(parent, tag, attrs, text) {
  const node = document.createElementNS(SVGNS, tag);
  for (const key in attrs) node.setAttribute(key, attrs[key]);
  if (text != null) node.textContent = text;
  parent.appendChild(node);
  return node;
}

function condense(key, size) {
  const count = samples.length;
  if (count <= size) return samples.map((sample, index) => [index, sample[key]]);
  const points = [];
  for (let bucket = 0; bucket < size; bucket++) {
    const from = Math.floor(bucket * count / size);
    const to = Math.floor((bucket + 1) * count / size);
    let value = null;
    for (let i = from; i < to; i++) {
      const next = samples[i][key];
      if (next != null) value = value == null ? next : METRICS[key].pick(value, next);
    }
    points.push([(from + to - 1) / 2, value]);
  }
  return points;
}

function niceMax(value) {
  const unit = 10 ** Math.floor(Math.log10(value));
  for (const step of [1, 2, 4, 5, 10]) if (value <= step * unit) return step * unit;
  return value;
}

function drawChart(card) {
  const key = card.dataset.metric;
  const spec = METRICS[key];
  const svg = card.querySelector('svg');
  const width = svg.clientWidth;
  const height = svg.clientHeight;
  svg.replaceChildren();
  if (!width) return;
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
  const left = 34, right = 6, top = 6, bottom = 18;
  const plotWidth = width - left - right;
  const plotHeight = height - top - bottom;
  const count = samples.length;
  let peak = spec.floor;
  for (const sample of samples) peak = Math.max(peak, sample[key] ?? 0);
  const max = key === 'tps' ? 20 : niceMax(peak);
  const x = (index) => left + (count <= 1 ? plotWidth : plotWidth * index / (count - 1));
  const y = (value) => top + plotHeight * (1 - Math.min(value, max) / max);

  for (const tick of [0, max / 2, max]) {
    make(svg, 'line', { class: 'gridline', x1: left, x2: width - right, y1: y(tick), y2: y(tick) });
    make(svg, 'text', { x: left - 6, y: y(tick) + 3.5, 'text-anchor': 'end' }, Math.round(tick));
  }
  if (spec.limit != null && spec.limit < max) {
    make(svg, 'line', { class: 'limit', x1: left, x2: width - right, y1: y(spec.limit), y2: y(spec.limit) });
  }
  make(svg, 'text', { x: left, y: height - 4 }, clockText(count ? samples[0].time : 0));
  make(svg, 'text', { x: width - right, y: height - 4, 'text-anchor': 'end' }, clockText(count ? samples[count - 1].time : 0));
  if (!count) return;

  let run = [];
  const flush = () => {
    if (run.length > 1) {
      const path = run.map(([px, py]) => `${px},${py}`).join(' ');
      make(svg, 'polygon', { class: 'area', points: `${run[0][0]},${y(0)} ${path} ${run[run.length - 1][0]},${y(0)}` });
      make(svg, 'polyline', { class: 'series', points: path });
    } else if (run.length === 1) {
      make(svg, 'circle', { class: 'point', cx: run[0][0], cy: run[0][1], r: 4 });
    }
    run = [];
  };
  for (const [index, value] of condense(key, Math.max(2, Math.floor(plotWidth / 2)))) {
    if (value == null) flush();
    else run.push([x(index), y(value)]);
  }
  flush();

  if (breakingPoint != null) {
    const index = samples.findIndex((sample) => sample.bots >= breakingPoint);
    if (index >= 0) {
      make(svg, 'line', { class: 'breaking', x1: x(index), x2: x(index), y1: top, y2: y(0) });
      if (key === 'mspt') {
        const flip = x(index) > width - 110;
        make(svg, 'text', { x: x(index) + (flip ? -5 : 5), y: top + 9, 'text-anchor': flip ? 'end' : 'start' }, `${t('breakingShort')} ~${breakingPoint}`);
      }
    }
  }
  if (hover != null && hover < count) {
    make(svg, 'line', { class: 'cross', x1: x(hover), x2: x(hover), y1: top, y2: y(0) });
    const value = samples[hover][key];
    if (value != null) make(svg, 'circle', { class: 'point', cx: x(hover), cy: y(value), r: 4.5 });
  }
}

function drawCharts() {
  for (const card of document.querySelectorAll('[data-metric]')) drawChart(card);
}

function showTip(event) {
  if (!samples.length) return;
  const box = event.currentTarget.getBoundingClientRect();
  const ratio = (event.clientX - box.left - 34) / (box.width - 40);
  hover = Math.round(Math.min(1, Math.max(0, ratio)) * (samples.length - 1));
  const sample = samples[hover];
  const tip = $('tip');
  const rows = [[t('time'), clockText(sample.time)]];
  for (const [key, spec] of Object.entries(METRICS)) {
    const value = sample[key];
    rows.push([key === 'bots' ? t('bots') : key === 'ping' ? 'Ping' : key.toUpperCase(), value == null ? '—' : value.toFixed(spec.digits) + spec.unit]);
  }
  tip.replaceChildren(...rows.flat().map((text) => {
    const cell = document.createElement('span');
    cell.textContent = text;
    return cell;
  }));
  tip.hidden = false;
  tip.style.left = `${Math.min(event.clientX + 14, window.innerWidth - tip.offsetWidth - 8)}px`;
  tip.style.top = `${Math.max(8, event.clientY - tip.offsetHeight - 12)}px`;
  drawCharts();
}

function hideTip() {
  hover = null;
  $('tip').hidden = true;
  drawCharts();
}

function downloadCsv() {
  const lines = ['elapsed_s,bots,mspt_ms,tps,ping_ms'];
  for (const s of samples) lines.push([s.time.toFixed(0), s.bots, s.mspt?.toFixed(2) ?? '', s.tps?.toFixed(2) ?? '', s.ping ?? ''].join(','));
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([lines.join('\n') + '\n'], { type: 'text/csv' }));
  link.download = `mc-stress-${new Date(startedAt).toISOString().slice(0, 19).replaceAll(':', '-')}.csv`;
  link.click();
  URL.revokeObjectURL(link.href);
}

function millis(id) {
  return Math.round((Number($(id).value) || 0) * 1000);
}

function readModules() {
  return {
    churnSeconds: Math.max(0, Math.round(Number($('churnSeconds').value) || 0)),
    teleportSeconds: Math.max(0, Math.round(Number($('teleportSeconds').value) || 0)),
    teleportRange: Math.max(100, Math.round(Number($('teleportRange').value) || 3000)),
    flight: $('flight').checked,
    build: $('build').checked,
    buildIntervalMs: millis('buildSeconds') || 1500,
    throw: $('throw').value,
    throwIntervalMs: millis('throwSeconds') || 1000,
  };
}

function readConfig() {
  const config = {
    host: $('host').value.trim(),
    port: Number($('port').value),
    nickname: $('nickname').value.trim(),
    target: Number($('target').value),
    step: Number($('step').value),
    intervalMs: Number($('intervalMs').value),
    viewDistance: Number($('viewDistance').value),
    spreadSeconds: Number($('spreadSeconds').value),
    mode: $('mode').value,
    actionIntervalMs: Math.max(500, millis('actionSeconds') || 5000),
    attackIntervalMs: millis('attackSeconds'),
    mineIntervalMs: millis('mineSeconds'),
    modules: readModules(),
    reconnect: $('reconnect').checked,
    reconnectDelaySeconds: Math.max(1, Math.round(Number($('reconnectDelaySeconds').value) || 5)),
  };
  if ($('protocolMode').value === 'manual') {
    const protocol = $('protocol').value.trim();
    if (protocol) config.protocol = Number(protocol);
  }
  const chat = $('chatMessage').value.trim();
  if (chat) config.chatMessage = chat;
  const command = $('command').value.trim();
  if (command) config.command = command;
  for (const action of ['swing', 'mine', 'attack', 'interact']) {
    if ($(action).checked) config[action] = true;
  }
  return config;
}

function showTab(tab) {
  document.body.dataset.view = tab;
  for (const button of document.querySelectorAll('[data-tab]')) button.setAttribute('aria-selected', button.dataset.tab === tab);
  drawCharts();
}

function reportError(message) {
  appendLog(`${new Date().toLocaleTimeString()}  ERROR: ${message}`, 'err');
}

function connect() {
  const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
  const ws = new WebSocket(`${scheme}://${location.host}/ws`);
  ws.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.type === 'log') appendLog(message.line, /ERROR/.test(message.line) ? 'err' : '');
    else if (message.type === 'stats') update(message.stats);
  };
  ws.onclose = () => setTimeout(connect, 1500);
}

$('start').onclick = async () => {
  $('start').disabled = true;
  showTab('monitor');
  try {
    const response = await fetch('/api/start', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(readConfig()) });
    const data = await response.json().catch(() => ({ ok: false, error: `HTTP ${response.status}` }));
    if (!data.ok) throw new Error(data.error);
    breakingPoint = null;
  } catch (error) {
    reportError(error.message);
    $('start').disabled = false;
  }
};

$('stop').onclick = () => fetch('/api/stop', { method: 'POST' }).catch((error) => reportError(error.message));
$('csv').onclick = downloadCsv;
$('lang').onclick = () => {
  lang = lang === 'it' ? 'en' : 'it';
  translate();
  save();
};
$('theme').onclick = () => {
  prefs.theme = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
  setTheme(prefs.theme);
  save();
};
$('form').addEventListener('input', () => { syncForm(); save(); });
for (const button of document.querySelectorAll('[data-tab]')) button.onclick = () => showTab(button.dataset.tab);
for (const svg of document.querySelectorAll('.metric svg')) {
  svg.addEventListener('pointermove', showTip);
  svg.addEventListener('pointerdown', showTip);
  svg.addEventListener('pointerleave', hideTip);
}
window.addEventListener('resize', drawCharts);

const idle = document.createElement('div');
idle.className = 'idle';
$('log').appendChild(idle);
setTheme(prefs.theme || (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'));
restore();
syncForm();
translate();
showTab('setup');
connect();
