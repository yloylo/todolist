(function () {
  const $ = (s, el = document) => el.querySelector(s);
  const api = window.api;
  const PRIO = { high: '#FF9F8A', medium: '#FFE27A', low: '#9EEBC0' };
  const SWATCHES = [['Peach', '#FF9F8A'], ['Butter', '#FFE27A'], ['Mint', '#9EEBC0'], ['Lavender', '#C3B5FF'], ['Sky', '#9FD8FF'], ['Pink', '#FFA8D9']];
  const ACCENTS = [['Lime', '#C6FF3D'], ['White', '#F5F5F5'], ['Sky', '#9FD8FF'], ['Lavender', '#C3B5FF'], ['Peach', '#FF9F8A']];
  const COLS = [['todo', 'To Do'], ['doing', 'Doing'], ['done', 'Done']];
  const CHECK = '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="M5 12l5 5 9-10"/></svg>';

  const state = {
    messages: [],
    tasks: [],
    images: new Map(), // mxc -> object/data URL
    prefs: Object.assign({ accent: '#C6FF3D', celebrate: true, board: true }, JSON.parse(localStorage.getItem('prefs') || '{}')),
  };
  const savePrefs = () => localStorage.setItem('prefs', JSON.stringify(state.prefs));

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const isHex = (c) => /^#[0-9a-fA-F]{6}$/.test(c || '');

  // ---------- Dates ----------
  function dueLabel(due) {
    if (!due || !due.date) return '';
    const [y, m, d] = due.date.split('-').map(Number);
    const date = new Date(y, m - 1, d);
    const today = new Date(); today.setHours(0, 0, 0, 0);
    const diff = Math.round((date - today) / 864e5);
    let label;
    if (diff === 0) label = 'Today';
    else if (diff === 1) label = 'Tomorrow';
    else if (diff === -1) label = 'Yesterday';
    else if (diff > 1 && diff < 7) label = date.toLocaleDateString(undefined, { weekday: 'short' });
    else label = date.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    if (due.time) label += ' ' + due.time.slice(0, 5);
    return label;
  }

  // ---------- Images ----------
  async function imageUrl(img) {
    if (!img || !img.mxc) return null;
    if (state.images.has(img.mxc)) return state.images.get(img.mxc);
    const p = api.image(img.mxc).catch(() => null);
    state.images.set(img.mxc, p);
    const url = await p;
    state.images.set(img.mxc, url);
    return url;
  }
  function fillImages(root) {
    root.querySelectorAll('img[data-mxc]').forEach(async (el) => {
      const url = await imageUrl({ mxc: el.dataset.mxc });
      if (url) el.src = url;
    });
  }

  // ---------- Accent ----------
  function applyAccent() {
    document.documentElement.style.setProperty('--accent', state.prefs.accent);
    const box = $('#accent-swatches');
    box.innerHTML = ACCENTS.map(([n, c]) => `<button type="button" aria-label="${n}" style="--c:${c}" class="${c === state.prefs.accent ? 'on' : ''}" data-c="${c}"></button>`).join('');
  }
  $('#accent-swatches').addEventListener('click', (e) => {
    const c = e.target.closest('button')?.dataset.c;
    if (c) { state.prefs.accent = c; savePrefs(); applyAccent(); }
  });

  // ---------- Chat ----------
  function replyHtml(r) {
    if (!r) return '';
    let out = '';
    if (r.added && r.added.length) {
      const high = r.added.some((a) => a.priority === 'high');
      const head = `Added ${r.added.length} task${r.added.length > 1 ? 's' : ''} to To Do${high ? ' · High priority' : ''}`;
      out += `<div class="reply"><span class="head">${head}</span>${r.added.map((a) => `<span class="item"><span>${esc(a.title)}</span><span>${esc(dueLabel(a.due))}</span></span>`).join('')}</div>`;
    }
    (r.moved || []).forEach((m) => {
      const col = COLS.find((c) => c[0] === m.column)?.[1] || m.column;
      out += `<div class="reply small">Moved <b>${esc(m.title)}</b> to ${col}</div>`;
    });
    (r.not_found || []).forEach((q) => { out += `<div class="reply small">No open task matches "${esc(q)}"</div>`; });
    return out;
  }
  function messageHtml(m) {
    const cls = m.own ? '' : ' other';
    let body;
    if (m.image) {
      body = `<div class="bubble photo${cls}"><img alt="Photo" data-mxc="${esc(m.image.mxc)}">${m.body ? `<span>${esc(m.body)}</span>` : ''}</div>`;
    } else {
      body = `<p class="bubble${cls}">${esc(m.body)}</p>`;
    }
    return `<div class="msg" data-id="${esc(m.id)}" style="display:contents">${body}${replyHtml(m.reply)}</div>`;
  }
  function renderMessages() {
    const box = $('#messages');
    if (!state.messages.length) {
      box.innerHTML = '<p class="empty">Text a task to start.<br>Try "buy eggs tomorrow".</p>';
      return;
    }
    let html = '';
    let lastDay = '';
    for (const m of state.messages) {
      const d = new Date(m.ts || Date.now());
      const key = d.toDateString();
      if (key !== lastDay) {
        const diff = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
        html += `<span class="day">${diff === 0 ? 'Today' : diff === 1 ? 'Yesterday' : d.toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric' })}</span>`;
        lastDay = key;
      }
      html += messageHtml(m);
    }
    const atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 80;
    box.innerHTML = html;
    fillImages(box);
    if (atBottom || box.dataset.first !== '1') { box.scrollTop = box.scrollHeight; box.dataset.first = '1'; }
  }
  function upsertMessage(m) {
    const i = state.messages.findIndex((x) => x.id === m.id);
    if (i >= 0) state.messages[i] = m; else state.messages.push(m);
    renderMessages();
    $('#messages').scrollTop = $('#messages').scrollHeight;
  }

  // ---------- Board ----------
  let justDone = null;
  function tileHtml(t) {
    const done = t.column === 'done';
    const c = isHex(t.color) ? t.color : PRIO[t.priority] || PRIO.low;
    const prio = { high: 'High', medium: 'Medium', low: 'Low' }[t.priority] || 'Low';
    const sub = [dueLabel(t.due), (t.tags || [])[0]].filter(Boolean).map((s) => s.charAt(0).toUpperCase() + s.slice(1)).join(' · ');
    const agent = t.origin && t.origin.kind === 'agent';
    return `<article class="tile${done ? ' done' : ''}${agent ? ' agent' : ''}${t.id === justDone ? ' justdone' : ''}" style="--c:${c}" draggable="true" data-id="${esc(t.id)}">
      ${t.image ? `<img alt="Photo for ${esc(t.title)}" data-mxc="${esc(t.image.mxc)}">` : ''}
      <div class="top"><span class="title">${esc(t.title)}</span>
        ${done ? `<span class="done-mark" role="img" aria-label="Done">${CHECK}</span>` : `<button type="button" class="check" aria-label="Mark ${esc(t.title)} done" data-done="${esc(t.id)}"></button>`}
      </div>
      <div class="meta"><span class="chip">${prio}</span>${sub ? `<span class="sub">${esc(sub)}</span>` : ''}</div>
    </article>`;
  }
  function renderBoard() {
    const byCol = (col) => state.tasks.filter((t) => t.column === col).sort((a, b) => (a.order || 0) - (b.order || 0));
    $('#columns').innerHTML = COLS.map(([key, label]) => {
      const list = byCol(key);
      return `<div class="col" data-col="${key}"><h3>${label} · ${list.length}</h3>${list.map(tileHtml).join('')}</div>`;
    }).join('');
    $('#task-count').textContent = `${state.tasks.length} task${state.tasks.length === 1 ? '' : 's'}`;
    fillImages($('#columns'));
  }

  function celebrate(title) {
    if (!state.prefs.celebrate) return;
    const col = $('.col[data-col="done"]');
    if (col) {
      const burst = document.createElement('div');
      burst.className = 'burst';
      const colors = ['#FF9F8A', '#C6FF3D', '#C3B5FF', '#FFE27A', '#9EEBC0', '#9FD8FF', '#FFA8D9'];
      for (let i = 0; i < 14; i++) {
        const a = (i / 14) * Math.PI * 2 + Math.random() * 0.4;
        const r = 80 + Math.random() * 60;
        const s = document.createElement('span');
        s.className = 'bit';
        s.style.cssText = `--dx:${Math.cos(a) * r}px;--dy:${Math.sin(a) * r}px;background:${colors[i % colors.length]}`;
        burst.appendChild(s);
      }
      col.appendChild(burst);
      setTimeout(() => burst.remove(), 1300);
    }
    const doneToday = Math.max(1, state.tasks.filter((t) => t.column === 'done').length);
    const toast = $('#toast');
    toast.hidden = true;
    void toast.offsetWidth; // restart the animation
    toast.textContent = `${title} done · ${doneToday} done. Keep going!`;
    toast.hidden = false;
    clearTimeout(celebrate.t);
    celebrate.t = setTimeout(() => { toast.hidden = true; justDone = null; }, 2300);
    if (navigator.vibrate) navigator.vibrate(30);
  }

  $('#columns').addEventListener('click', (e) => {
    const id = e.target.closest('[data-done]')?.dataset.done;
    if (id) api.moveTask(id, 'done');
  });

  // Drag and drop between columns (desktop).
  let dragId = null;
  $('#columns').addEventListener('dragstart', (e) => {
    const tile = e.target.closest('.tile');
    if (!tile) return;
    dragId = tile.dataset.id;
    tile.classList.add('dragging');
    e.dataTransfer.effectAllowed = 'move';
  });
  $('#columns').addEventListener('dragend', () => { dragId = null; document.querySelectorAll('.dragging,.drop').forEach((el) => el.classList.remove('dragging', 'drop')); });
  $('#columns').addEventListener('dragover', (e) => {
    const col = e.target.closest('.col');
    if (!col || !dragId) return;
    e.preventDefault();
    document.querySelectorAll('.col.drop').forEach((c) => c !== col && c.classList.remove('drop'));
    col.classList.add('drop');
  });
  $('#columns').addEventListener('drop', (e) => {
    const col = e.target.closest('.col');
    if (!col || !dragId) return;
    e.preventDefault();
    const t = state.tasks.find((x) => x.id === dragId);
    if (t && t.column !== col.dataset.col) api.moveTask(dragId, col.dataset.col);
  });

  // Custom tile color: right-click on desktop, long-press on phones.
  const picker = $('#picker');
  function openPicker(tile, x, y) {
    const t = state.tasks.find((x) => x.id === tile.dataset.id);
    if (!t) return;
    picker.innerHTML = '<span>Tile color</span>' +
      SWATCHES.map(([n, c]) => `<button type="button" aria-label="${n}" data-c="${c}" style="background:${c}" class="${t.color === c ? 'on' : ''}"></button>`).join('') +
      '<button type="button" class="reset" data-c="">Priority</button>';
    picker.dataset.id = t.id;
    picker.hidden = false;
    const w = picker.offsetWidth, h = picker.offsetHeight;
    picker.style.left = Math.min(x, innerWidth - w - 8) + 'px';
    picker.style.top = Math.min(y, innerHeight - h - 8) + 'px';
    picker.querySelector('button').focus();
  }
  $('#columns').addEventListener('contextmenu', (e) => {
    const tile = e.target.closest('.tile:not(.done)');
    if (!tile) return;
    e.preventDefault();
    openPicker(tile, e.clientX, e.clientY);
  });
  let press;
  $('#columns').addEventListener('touchstart', (e) => {
    const tile = e.target.closest('.tile:not(.done)');
    if (!tile) return;
    const p = e.touches[0];
    press = setTimeout(() => openPicker(tile, p.clientX, p.clientY), 450);
  }, { passive: true });
  ['touchend', 'touchmove', 'touchcancel'].forEach((ev) => $('#columns').addEventListener(ev, () => clearTimeout(press), { passive: true }));
  picker.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    api.setColor(picker.dataset.id, b.dataset.c || null);
    picker.hidden = true;
  });
  document.addEventListener('pointerdown', (e) => { if (!picker.hidden && !picker.contains(e.target)) picker.hidden = true; });
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') picker.hidden = true; });

  // ---------- Board toggle ----------
  function applyBoardPref() {
    $('#app').classList.toggle('board-open', state.prefs.board);
    $('#toggle-board').setAttribute('aria-pressed', String(state.prefs.board));
  }
  $('#toggle-board').addEventListener('click', () => { state.prefs.board = !state.prefs.board; savePrefs(); applyBoardPref(); });
  $('#close-board').addEventListener('click', () => { state.prefs.board = false; savePrefs(); applyBoardPref(); });

  // ---------- Composer ----------
  const input = $('#text');
  function syncComposer() {
    const typing = input.value.trim().length > 0;
    $('#send').hidden = !typing;
    $('#camera').hidden = typing;
    $('#attach').hidden = typing;
  }
  input.addEventListener('input', syncComposer);
  $('#composer').addEventListener('submit', async (e) => {
    e.preventDefault();
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    syncComposer();
    try { await api.sendText(text); } catch (err) { input.value = text; syncComposer(); alert('Could not send: ' + err); }
  });
  $('#attach').addEventListener('click', () => $('#file-pick').click());
  $('#camera').addEventListener('click', () => $('#file-camera').click());
  async function sendFile(file) {
    if (!file) return;
    const buf = new Uint8Array(await file.arrayBuffer());
    let bin = '';
    for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode.apply(null, buf.subarray(i, i + 0x8000));
    const caption = input.value.trim() || null;
    input.value = '';
    syncComposer();
    await api.sendImage(file.name || 'photo.jpg', file.type || 'image/jpeg', btoa(bin), caption);
  }
  $('#file-pick').addEventListener('change', (e) => { sendFile(e.target.files[0]); e.target.value = ''; });
  $('#file-camera').addEventListener('change', (e) => { sendFile(e.target.files[0]); e.target.value = ''; });
  // Paste or drop an image into the chat.
  document.addEventListener('paste', (e) => {
    const f = [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (f) { e.preventDefault(); sendFile(f); }
  });
  $('#inbox').addEventListener('dragover', (e) => { if (!dragId) e.preventDefault(); });
  $('#inbox').addEventListener('drop', (e) => {
    if (dragId) return;
    const f = [...(e.dataTransfer?.files || [])].find((f) => f.type.startsWith('image/'));
    if (f) { e.preventDefault(); sendFile(f); }
  });

  // ---------- Settings ----------
  function show(screen) {
    ['login', 'main', 'settings'].forEach((s) => { $('#' + s).hidden = s !== screen; });
  }
  $('#open-settings').addEventListener('click', () => show('settings'));
  $('#close-settings').addEventListener('click', () => show('main'));
  document.querySelectorAll('#settings .tab').forEach((tab) => tab.addEventListener('click', () => {
    document.querySelectorAll('#settings .tab').forEach((t) => t.classList.toggle('active', t === tab));
    document.querySelectorAll('#settings .pane').forEach((p) => { p.hidden = p.dataset.pane !== tab.dataset.tab; });
  }));
  function setSwitch(el, on) { el.setAttribute('aria-checked', String(!!on)); }
  $('#celebrate').addEventListener('click', () => { state.prefs.celebrate = !state.prefs.celebrate; savePrefs(); setSwitch($('#celebrate'), state.prefs.celebrate); });
  function applyStatus(st) {
    $('#sync-user').textContent = st.user || '–';
    $('#sync-device').textContent = st.device || '–';
    const smart = st.smart || {};
    setSwitch($('#smart'), smart.enabled);
    $('#model-status').textContent = smart.built_in === false
      ? 'This is the Lite build, with no AI model. Lite rules read dates, times and "urgent".'
      : smart.enabled
        ? (smart.available ? 'On. Uses the small model on this device, with the lite rules as backup.' : 'On, but the model file is not downloaded yet. Lite rules are used until it is.')
        : 'Off. Lite rules read dates, times and "urgent" with no model.';
  }
  $('#smart').addEventListener('click', async () => {
    const on = $('#smart').getAttribute('aria-checked') !== 'true';
    applyStatus(await api.setSmart(on));
  });
  $('#logout').addEventListener('click', async () => {
    if (!confirm('Log out of this device? Your tasks stay in your Matrix account.')) return;
    await api.logout();
    show('login');
  });

  // ---------- Login ----------
  $('#login-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const f = e.target;
    $('#login-error').textContent = '';
    f.querySelector('button').disabled = true;
    try {
      const st = await api.login(f.homeserver.value.trim(), f.user.value.trim(), f.password.value);
      f.password.value = '';
      await start(st);
    } catch (err) {
      $('#login-error').textContent = String(err);
    } finally {
      f.querySelector('button').disabled = false;
    }
  });

  // ---------- Start ----------
  let listening = false;
  async function start(st) {
    applyStatus(st);
    show('main');
    if (!listening) {
      listening = true;
      api.on('chat', upsertMessage);
      api.on('board', (tasks) => { state.tasks = tasks; renderBoard(); });
      api.on('completed', ({ id, title }) => { justDone = id; renderBoard(); celebrate(title); });
      api.on('sync', ({ online }) => {
        $('.sync').classList.toggle('offline', !online);
        $('#sync-label').textContent = online ? 'Synced' : 'Offline · changes wait';
      });
    }
    const data = await api.load();
    state.messages = data.messages;
    state.tasks = data.tasks;
    renderMessages();
    renderBoard();
    if (api.demo) $('#sync-label').textContent = 'Demo mode · not synced';
  }

  applyAccent();
  applyBoardPref();
  setSwitch($('#celebrate'), state.prefs.celebrate);
  syncComposer();
  api.status().then((st) => (st.logged_in ? start(st) : show('login'))).catch((e) => { show('login'); $('#login-error').textContent = String(e); });
})();
