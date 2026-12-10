(function () {
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const api = window.api;
  const PRIO = { high: '#FF9F8A', medium: '#FFE27A', low: '#9EEBC0' };
  const SWATCHES = [['Peach', '#FF9F8A'], ['Butter', '#FFE27A'], ['Mint', '#9EEBC0'], ['Lavender', '#C3B5FF'], ['Sky', '#9FD8FF'], ['Pink', '#FFA8D9']];
  const ACCENTS = [['Lime', '#C6FF3D'], ['White', '#F5F5F5'], ['Sky', '#9FD8FF'], ['Lavender', '#C3B5FF'], ['Peach', '#FF9F8A']];
  const COLS = [['todo', 'To Do'], ['doing', 'Doing'], ['done', 'Done']];
  const CHECK = '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="M5 12l5 5 9-10"/></svg>';
  const CHEVRON = '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="M6 9l6 6 6-6"/></svg>';

  const state = {
    messages: [],
    tasks: [],
    images: new Map(), // mxc -> object/data URL
    acks: new Map(), // local message id -> real event id
    shown: new Set(), // replies already on screen (they animate only once)
    status: {},
    layouts: {},
    prefs: Object.assign({ accent: '#C6FF3D', celebrate: true, board: true, view: 'desk', showDone: false }, JSON.parse(localStorage.getItem('prefs') || '{}')),
  };
  // Desk became the default view in v2.
  if ((state.prefs.v || 1) < 2) { state.prefs.view = 'desk'; state.prefs.v = 2; }
  // Notes moved out of the board into their own side panel in v3.
  if (state.prefs.v < 3) { if (state.prefs.view === 'notes') { state.prefs.view = 'desk'; state.prefs.notes = true; } if (state.prefs.lastView === 'notes') state.prefs.lastView = 'desk'; state.prefs.v = 3; }
  let views = null;
  const V = () => views || (views = window.TodoViews({ state, esc, tileParts, rowHtml, dueLabel, moveTo, api, toast, renderBoard, taskById, live, CHECK }));
  const FREE = ['desk', 'orbit', 'house'];
  const savePrefs = () => localStorage.setItem('prefs', JSON.stringify(state.prefs));

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const isHex = (c) => /^#[0-9a-fA-F]{6}$/.test(c || '');
  const taskById = (id) => state.tasks.find((t) => t.id === id);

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
    const own = !ACCENTS.some(([, c]) => c === state.prefs.accent);
    box.innerHTML = ACCENTS.map(([n, c]) => `<button type="button" aria-label="${n}" style="--c:${c}" class="${c === state.prefs.accent ? 'on' : ''}" data-c="${c}"></button>`).join('') +
      `<label class="own-c${own ? ' on' : ''}" title="Pick your own color" style="--c:${own ? state.prefs.accent : '#333'}"><span class="sr-only">Your own color</span><input type="color" id="accent-pick" value="${state.prefs.accent}"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg></label>`;
    // Black text sits on the accent, so a very dark color is hard to read.
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(state.prefs.accent.slice(i, i + 2), 16) / 255);
    $('#accent-warn').hidden = 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.4;
  }
  $('#accent-swatches').addEventListener('input', (e) => {
    if (e.target.id === 'accent-pick') document.documentElement.style.setProperty('--accent', e.target.value); // live preview
  });
  $('#accent-swatches').addEventListener('change', (e) => {
    if (e.target.id === 'accent-pick' && /^#[0-9a-f]{6}$/i.test(e.target.value)) { state.prefs.accent = e.target.value; savePrefs(); applyAccent(); }
  });
  $('#accent-swatches').addEventListener('click', (e) => {
    const c = e.target.closest('button')?.dataset.c;
    if (c) { state.prefs.accent = c; savePrefs(); applyAccent(); }
  });

  // ---------- Search ----------
  const search = { q: '', hits: [], i: -1 };
  const escRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  // Escapes text and wraps search matches in <mark>.
  function hl(text, q = search.q) {
    text = String(text ?? '');
    if (!q) return esc(text);
    let out = '', last = 0;
    text.replace(new RegExp(escRe(q), 'gi'), (m, off) => { out += esc(text.slice(last, off)) + `<mark>${esc(m)}</mark>`; last = off + m.length; return m; });
    return out + esc(text.slice(last));
  }
  function matches(m, q) {
    const lc = q.toLowerCase();
    const r = m.reply || {};
    return [m.body, ...(r.added || []).map((a) => a.title), ...(r.moved || []).map((x) => x.title)]
      .some((s) => String(s || '').toLowerCase().includes(lc));
  }

  // ---------- Chat ----------
  function replyHtml(m) {
    const r = m.reply;
    let out = '';
    if (r && r.added && r.added.length) {
      const now = (a) => taskById(a.id) || a;
      const tasks = r.added.filter((a) => now(a).kind !== 'note');
      const notes = r.added.filter((a) => now(a).kind === 'note');
      const gone = (a) => (now(a).archived ? ' archived' : '');
      if (tasks.length) {
        const high = tasks.some((a) => a.priority === 'high');
        const head = `Added ${tasks.length} task${tasks.length > 1 ? 's' : ''} to To Do${high ? ' · High priority' : ''}`;
        out += `<div class="reply"><span class="head">${head}</span>${tasks.map((a) => `<span class="item${gone(a)}"><span>${hl(now(a).title)}</span><span>${esc(dueLabel(a.due))}${a.id ? `<button type="button" class="flip" data-kind="note" data-for="${esc(a.id)}" title="This was a note, not a to-do">Note?</button>` : ''}</span></span>`).join('')}</div>`;
      }
      if (notes.length) {
        out += `<div class="reply note-reply"><span class="head">Saved ${notes.length > 1 ? notes.length + ' notes' : 'a note'}</span>${notes.map((a) => `<span class="item${gone(a)}"><span>${hl(now(a).title)}</span><span>${a.id ? `<button type="button" class="flip" data-kind="task" data-for="${esc(a.id)}" title="This was a to-do">To-do?</button>` : ''}</span></span>`).join('')}</div>`;
      }
    }
    ((r && r.moved) || []).forEach((x) => {
      const col = COLS.find((c) => c[0] === x.column)?.[1] || x.column;
      out += `<div class="reply small">Moved <b>${hl(x.title)}</b> to ${col}</div>`;
    });
    ((r && r.not_found) || []).forEach((q) => { out += `<div class="reply small">No open task matches "${esc(q)}"</div>`; });
    if (m.pending && !out) {
      const smart = state.status.smart || {};
      const who = smart.enabled && smart.available ? 'AI is reading' : 'Reading';
      out += `<div class="reply small thinking" role="status"><span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>${who}…</div>`;
    }
    if (m.failed) {
      out += `<div class="reply small failed" role="alert">Not sent. ${m.image ? '' : `<button type="button" data-retry="${esc(m.id)}">Try again</button>`}</div>`;
    }
    const key = m.id + '|' + out.length;
    if (out && !state.shown.has(key)) {
      state.shown.add(key);
      out = out.replace(/class="reply/g, 'class="reply anim');
    }
    return out;
  }
  function messageHtml(m) {
    const cls = (m.own ? '' : ' other') + (m.local && !m.failed ? ' sending' : '');
    let body;
    if (m.image) {
      body = `<div class="bubble photo${cls}"><img alt="Photo" data-mxc="${esc(m.image.mxc)}">${m.body ? `<span>${hl(m.body)}</span>` : ''}</div>`;
    } else {
      body = `<p class="bubble${cls}">${hl(m.body)}</p>`;
    }
    const hit = search.q && matches(m, search.q);
    return `<div class="msg${hit ? ' hit' : ''}" data-id="${esc(m.id)}">${body}${replyHtml(m)}</div>`;
  }
  function renderMessages(toBottom) {
    const box = $('#messages');
    box.classList.toggle('searching', !!search.q);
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
    const top = box.scrollTop;
    box.innerHTML = html;
    fillImages(box);
    if (search.q) {
      search.hits = state.messages.filter((m) => matches(m, search.q)).map((m) => m.id);
      box.scrollTop = top;
      markCurrent();
    } else if (toBottom || atBottom || box.dataset.first !== '1') {
      box.scrollTop = box.scrollHeight;
      box.dataset.first = '1';
    }
  }
  const findMsg = (id) => state.messages.find((x) => x.id === (state.acks.get(id) || id));

  function upsertMessage(m) {
    let i = state.messages.findIndex((x) => x.id === m.id);
    // Our own message can come back from sync before its ack: match it by text.
    if (i < 0 && m.own) {
      i = state.messages.findIndex((x) => x.local && !state.acks.has(x.id) && x.body === m.body && !!x.image === !!m.image);
      if (i >= 0) state.acks.set(state.messages[i].id, m.id);
    }
    if (i >= 0) {
      const old = state.messages[i];
      // Keep the local photo so it does not load again.
      if (old.image && m.image && state.images.has(old.image.mxc)) state.images.set(m.image.mxc, state.images.get(old.image.mxc));
      state.messages[i] = Object.assign({}, m, { pending: old.pending, local: old.local });
    } else {
      state.messages.push(m);
    }
    renderMessages(!search.q && m.own);
  }

  // ---------- Board ----------
  let justDone = null;
  const isNote = (t) => t.kind === 'note';
  const live = () => state.tasks.filter((t) => !t.archived && !isNote(t));
  const byCol = (col) => live().filter((t) => t.column === col).sort((a, b) => (a.order || 0) - (b.order || 0));
  function tileParts(t) {
    const done = t.column === 'done';
    const c = isHex(t.color) ? t.color : PRIO[t.priority] || PRIO.low;
    const prio = { high: 'High', medium: 'Medium', low: 'Low' }[t.priority] || 'Low';
    const sub = [dueLabel(t.due), (t.tags || [])[0]].filter(Boolean).map((s) => s.charAt(0).toUpperCase() + s.slice(1)).join(' · ');
    const agent = t.origin && t.origin.kind === 'agent';
    // Long titles get smaller text, so the card stays tidy.
    const len = [...(t.title || '')].length;
    const size = len > 90 ? ' t-xl' : len > 45 ? ' t-l' : len > 24 ? ' t-m' : '';
    const cls = `tile${done ? ' done' : ''}${agent ? ' agent' : ''}${t.id === justDone ? ' justdone' : ''}${size}`;
    const check = done
      ? `<button type="button" class="done-mark" aria-label="Mark ${esc(t.title)} not done" title="Not done yet" data-undo="${esc(t.id)}">${CHECK}</button>`
      : `<button type="button" class="check" aria-label="Mark ${esc(t.title)} done" data-done="${esc(t.id)}"></button>`;
    const more = `<button type="button" class="tile-more" data-more="${esc(t.id)}" aria-label="Options for ${esc(t.title)}" title="Options"><svg aria-hidden="true" viewBox="0 0 24 24"><circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/></svg></button>`;
    return { c, prio, sub, cls, check, more, size };
  }
  function tileHtml(t) {
    const p = tileParts(t);
    return `<article class="${p.cls}" style="--c:${p.c}" data-id="${esc(t.id)}">
      ${t.image ? `<img alt="Photo for ${esc(t.title)}" data-mxc="${esc(t.image.mxc)}" draggable="false">` : ''}
      <div class="top"><span class="title">${esc(t.title)}</span>${p.more}${p.check}</div>
      <div class="meta"><span class="chip">${p.prio}</span>${p.sub ? `<span class="sub">${esc(p.sub)}</span>` : ''}</div>
    </article>`;
  }
  function rowHtml(t) {
    const p = tileParts(t);
    return `<article class="${p.cls} row" style="--c:${p.c}" data-id="${esc(t.id)}">
      ${p.check}
      <div class="row-main"><span class="title">${esc(t.title)}</span>${p.sub ? `<span class="sub">${esc(p.sub)}</span>` : ''}</div>
      ${t.image ? `<img alt="Photo for ${esc(t.title)}" data-mxc="${esc(t.image.mxc)}" draggable="false">` : ''}
      <span class="chip">${p.prio}</span>${p.more}
    </article>`;
  }
  function renderKanban() {
    return COLS.map(([key, label]) => {
      const list = byCol(key);
      const clear = key === 'done' && list.length ? '<button type="button" class="mini" data-archive-done>Archive all</button>' : '';
      return `<div class="col" data-col="${key}"><h3>${label} · ${list.length}${clear}</h3>${list.map(tileHtml).join('')}</div>`;
    }).join('');
  }
  function renderList() {
    const secs = [['doing', 'Doing now', 'Drag a task here when you start it.'], ['todo', 'To Do', 'Nothing to do. Text a task to add one.'], ['done', 'Done', '']];
    return '<div class="list">' + secs.map(([key, label, hint]) => {
      const list = byCol(key);
      const fold = key === 'done';
      const closed = fold && !state.prefs.showDone;
      const head = fold
        ? `<button type="button" class="fold" data-fold aria-expanded="${!closed}">${label} · ${list.length}${CHEVRON}</button>`
        : `${label} · ${list.length}`;
      const rows = list.map(rowHtml).join('') || (hint ? `<p class="hint">${hint}</p>` : '');
      return `<section class="list-sec${closed ? ' closed' : ''}" data-col="${key}"><h3>${head}</h3><div class="rows">${rows}</div></section>`;
    }).join('') + '</div>';
  }
  const NOTE_C = '#C3B5FF';
  function noteDate(t) {
    const m = t.source_event && state.messages.find((x) => x.id === t.source_event);
    return m ? new Date(m.ts).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }) : '';
  }
  function noteWhen(t) {
    const m = t.source_event && state.messages.find((x) => x.id === t.source_event);
    if (!m) return '';
    const d = new Date(m.ts);
    const time = d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
    const today = new Date().toDateString() === d.toDateString();
    return today ? `Today ${time}` : `${d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}, ${time}`;
  }
  function noteHtml(t) {
    const c = isHex(t.color) ? t.color : NOTE_C;
    const body = t.body && t.body.trim().replace(/\.$/, '').toLowerCase() !== t.title.toLowerCase() ? `<p class="note-body">${esc(t.body)}</p>` : '';
    const link = /^https?:\/\/\S+$/.test(t.body || t.title) ? `<a class="note-link" href="${esc(t.body || t.title)}" target="_blank" rel="noopener">Open link</a>` : '';
    return `<article class="tile note-card" style="--c:${c}" data-id="${esc(t.id)}">
      ${t.image ? `<img alt="Photo for ${esc(t.title)}" data-mxc="${esc(t.image.mxc)}" draggable="false">` : ''}
      ${noteWhen(t) ? `<span class="note-time">${esc(noteWhen(t))}</span>` : ''}
        <button type="button" class="note-more" data-note-menu="${esc(t.id)}" aria-label="Note options" aria-haspopup="menu" title="Options">
          <svg aria-hidden="true" viewBox="0 0 24 24"><circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/></svg></button>
      <span class="title">${esc(t.title)}</span>${body}${link}
    </article>`;
  }
  function renderNotes() {
    const notes = state.tasks.filter((t) => isNote(t) && !t.archived).reverse();
    if (!notes.length) return '<p class="hint wide">No notes yet. Send yourself something like "note: the wifi password is sunflower42", an idea, or a link.</p>';
    return `<div class="notes">${notes.map(noteHtml).join('')}</div>`;
  }
  function renderArchive() {
    const done = live().filter((t) => t.column === 'done').sort((a, b) => (b.order || 0) - (a.order || 0));
    const items = state.tasks.filter((t) => t.archived);
    const doneRows = done.map((t) => `<div class="arch-row"><span class="arch-kind done">Done</span><span class="arch-title">${esc(t.title)}</span><button type="button" class="mini" data-undo="${esc(t.id)}">Not done</button><button type="button" class="mini" data-archive="${esc(t.id)}">Archive</button></div>`).join('');
    const rows = items.map((t) => `<div class="arch-row"><span class="arch-kind">${isNote(t) ? 'Note' : t.column === 'done' ? 'Done' : 'Task'}</span><span class="arch-title">${esc(t.title)}</span><button type="button" class="mini" data-restore="${esc(t.id)}">Restore</button></div>`).join('');
    return `<div class="list">
      <div class="arch-head"><h3>Finished <span>${done.length}</span></h3>${done.length ? '<button type="button" class="mini" data-archive-done>Archive all</button>' : ''}</div>
      <p class="muted small-note">Done tasks still on the board. "Not done" puts one back in To Do.</p>
      ${doneRows || '<p class="hint">Nothing finished yet.</p>'}
      <div class="arch-head"><h3>Archived <span>${items.length}</span></h3></div>
      <p class="muted small-note">Hidden from the board and notes. They stay in your chat. Restore puts them back.</p>
      ${rows || '<p class="hint">Nothing archived.</p>'}
    </div>`;
  }
  let holdRender = false;
  function renderBoard() {
    if (holdRender) return;
    if (drag && drag.started) { drag.stale = true; return; } // do not pull the tile out from under the finger
    const view = state.prefs.view;
    const box = $('#columns');
    box.classList.toggle('list-mode', view !== 'kanban' && !FREE.includes(view));
    box.classList.toggle('free-mode', FREE.includes(view));
    box.innerHTML = V().has(view) ? V().render(view) : view === 'list' ? renderList() : view === 'archive' ? renderArchive() : renderKanban();
    justDone = null; // the pop plays once
    const items = live();
    const open = items.filter((t) => t.column !== 'done').length;
    const notes = state.tasks.filter((t) => isNote(t) && !t.archived).length;
    $('#task-count').textContent = `${open} open · ${items.length - open} done`;
    $('#note-count').textContent = notes ? `${notes}` : '';
    $('#toggle-notes').dataset.n = notes || '';
    const archived = state.tasks.filter((t) => t.archived).length;
    $('#open-archive').setAttribute('aria-pressed', String(view === 'archive'));
    const finished = live().filter((t) => t.column === 'done').length;
    $('#archive-count').textContent = archived + finished ? archived + finished : '';
    $('#view-btn').classList.toggle('dim', view === 'archive');
    $('#view-tools').innerHTML = V().tools(view);
    {
      [...sel].forEach((id) => { if (!box.querySelector(`.tile[data-id="${CSS.escape(id)}"]`)) sel.delete(id); });
      paintSel();
    }
    fillImages(box);
    renderNotesPanel();
  }
  function renderNotesPanel() {
    if (!state.prefs.notes) return; // drawn when the panel opens
    const box = $('#notes-list');
    box.innerHTML = renderNotes();
    fillImages(box);
  }
  function applyView() {
    const v = state.prefs.view === 'archive' ? (state.prefs.lastView || 'desk') : state.prefs.view;
    $$('#views [data-view]').forEach((b) => {
      const on = b.dataset.view === v;
      b.setAttribute('aria-checked', String(on));
      if (on) { $('#view-icon').innerHTML = b.querySelector('svg').outerHTML; $('#view-name').textContent = b.querySelector('b').textContent; }
    });
    renderBoard();
  }
  $('#open-archive').addEventListener('click', () => {
    state.prefs.view = state.prefs.view === 'archive' ? (state.prefs.lastView || 'desk') : 'archive';
    savePrefs(); applyView();
  });
  // View menu: a quick dropdown. Arrow keys move, Enter picks, Esc closes.
  const viewMenu = $('#views');
  function openViews(open) {
    viewMenu.hidden = !open;
    $('#view-btn').setAttribute('aria-expanded', String(open));
    if (open) (viewMenu.querySelector('[aria-checked="true"]') || viewMenu.querySelector('button')).focus();
  }
  $('#view-btn').addEventListener('click', () => openViews(viewMenu.hidden));
  viewMenu.addEventListener('click', (e) => {
    const v = e.target.closest('button')?.dataset.view;
    if (!v) return;
    state.prefs.view = v; state.prefs.lastView = v; savePrefs(); openViews(false); applyView();
    $('#view-btn').focus();
  });
  viewMenu.addEventListener('keydown', (e) => {
    const all = [...viewMenu.querySelectorAll('button')];
    const i = all.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') { e.preventDefault(); all[(i + 1) % all.length].focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); all[(i - 1 + all.length) % all.length].focus(); }
    else if (e.key === 'Escape') { openViews(false); $('#view-btn').focus(); }
    else if (e.key === 'Tab') openViews(false);
  });
  document.addEventListener('pointerdown', (e) => { if (!viewMenu.hidden && !e.target.closest('.viewpick')) openViews(false); });
  // Press V (outside a text field) to open the view menu.
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'v' || e.metaKey || e.ctrlKey || e.altKey || /INPUT|TEXTAREA/.test(document.activeElement.tagName)) return;
    if (!state.prefs.board || $('#main').hidden) return;
    e.preventDefault(); openViews(true);
  });

  function celebrate(title) {
    if (!state.prefs.celebrate) return;
    const col = $('#columns [data-col="done"]');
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
    const doneCount = Math.max(1, state.tasks.filter((t) => t.column === 'done').length);
    toast(`${title} done · ${doneCount} done. Keep going!`);
    if (navigator.vibrate) navigator.vibrate(30);
  }
  function toast(text) {
    const el = $('#toast');
    el.hidden = true;
    void el.offsetWidth; // restart the animation
    el.textContent = text;
    el.hidden = false;
    clearTimeout(toast.t);
    toast.t = setTimeout(() => { el.hidden = true; }, 2300);
  }

  $('#view-tools').addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) V().click(b); });
  // Name boxes in Edit desk / Edit rooms save when you leave them or press Enter.
  $('#columns').addEventListener('change', (e) => { if (e.target.matches('.name-in')) V().rename(e.target); });
  $('#columns').addEventListener('keydown', (e) => {
    if (!e.target.matches('.name-in')) return;
    if (e.key === 'Enter') e.target.blur();
    if (e.key === 'Escape') { e.target.value = e.target.defaultValue; e.target.blur(); }
  });
  $('#columns').addEventListener('dblclick', (e) => {
    const n = e.target.closest('[data-rename]');
    if (n) V().startRename(n.dataset.rename);
  });

  $('#columns').addEventListener('click', (e) => {
    if (e.target.closest('[data-fold]')) { state.prefs.showDone = !state.prefs.showDone; savePrefs(); renderBoard(); return; }
    const b = e.target.closest('button');
    if (!b) return;
    if (V().click(b)) return;
    if (b.dataset.more) { const r = b.getBoundingClientRect(); openPicker(b.dataset.more, r.left, r.bottom + 6); return; }
    if (b.dataset.done) moveTo(b.dataset.done, 'done');
    else if (b.dataset.undo) moveTo(b.dataset.undo, 'todo');
    else if (b.dataset.archive) archive(b.dataset.archive, true);
    else if (b.dataset.restore) archive(b.dataset.restore, false);
    else if (b.dataset.kind) setKind(b.dataset.for, b.dataset.kind);
    else if ('archiveDone' in b.dataset) byCol('done').forEach((t) => archive(t.id, true));
  });

  /** Archive hides an item but keeps it (the chat still shows the message). */
  function archive(id, on) {
    const t = taskById(id);
    if (!t) return;
    t.archived = on;
    renderBoard();
    renderMessages();
    if (on) toast(`Archived "${t.title}"`);
    api.setArchived(id, on).catch((err) => toast('Could not archive: ' + err));
  }
  function setKind(id, kind) {
    const t = taskById(id);
    if (!t) return;
    t.kind = kind;
    renderBoard();
    renderMessages();
    toast(kind === 'note' ? `"${t.title}" is now a note` : `"${t.title}" is now a task`);
    api.setKind(id, kind).catch((err) => toast('Could not change: ' + err));
  }

  /** Moves a task on screen now, then tells the backend. */
  function moveTo(id, column, order) {
    const t = taskById(id);
    if (!t) return;
    t.column = column;
    t.order = order != null ? order : Math.max(0, ...state.tasks.filter((x) => x.column === column && x !== t).map((x) => x.order || 0)) + 1;
    renderBoard();
    api.moveTask(id, column, t.order).catch((err) => toast('Could not move: ' + err));
  }

  // ---------- Drag tiles (mouse, pen and touch) ----------
  // HTML5 drag and drop does not work in the app window (the window takes file
  // drops) or on phones, so this uses pointer events. Mouse: press and move.
  // Touch: hold 0.35 s, then move. Hold and let go without moving: tile color.
  let drag = null;
  const colsBox = $('#columns');
  const tileSib = (el, dir) => { let s = el && el[dir]; while (s && !s.classList.contains('tile')) s = s[dir]; return s; };

  // ---------- Select many (box select like Finder, or Cmd/Shift-click) ----------
  const sel = new Set();
  function paintSel() {
    $$('#columns .tile[data-id]').forEach((t) => t.classList.toggle('selected', sel.has(t.dataset.id)));
    const n = sel.size;
    $('#sel-bar').hidden = n < 1;
    if (n) $('#sel-n').textContent = `${n} selected`;
  }
  function clearSel() { if (sel.size) { sel.clear(); paintSel(); } }
  let lasso = null;
  function startLasso(e) {
    const add = e.shiftKey || e.metaKey || e.ctrlKey;
    lasso = { x: e.clientX, y: e.clientY, pid: e.pointerId, base: add ? new Set(sel) : new Set(), el: null };
  }
  window.addEventListener('pointermove', (e) => {
    if (!lasso || e.pointerId !== lasso.pid) return;
    const x1 = Math.min(lasso.x, e.clientX), y1 = Math.min(lasso.y, e.clientY), x2 = Math.max(lasso.x, e.clientX), y2 = Math.max(lasso.y, e.clientY);
    if (!lasso.el) {
      if (x2 - x1 < 5 && y2 - y1 < 5) return;
      lasso.el = document.createElement('div');
      lasso.el.className = 'marquee';
      document.body.appendChild(lasso.el);
    }
    Object.assign(lasso.el.style, { left: x1 + 'px', top: y1 + 'px', width: x2 - x1 + 'px', height: y2 - y1 + 'px' });
    sel.clear();
    lasso.base.forEach((id) => sel.add(id));
    $$('#columns .tile[data-id]').forEach((t) => {
      const r = t.getBoundingClientRect();
      if (r.right > x1 && r.left < x2 && r.bottom > y1 && r.top < y2) sel.add(t.dataset.id);
    });
    paintSel();
  });
  window.addEventListener('pointerup', (e) => {
    if (!lasso || e.pointerId !== lasso.pid) return;
    if (lasso.el) lasso.el.remove(); else if (!lasso.base.size) clearSel(); // a plain click on empty space clears
    lasso = null;
  });
  document.addEventListener('keydown', (e) => {
    if (/INPUT|TEXTAREA/.test(document.activeElement.tagName) || $('#main').hidden) return;
    if (e.key === 'Escape' && sel.size) clearSel();
    else if ((e.key === 'Backspace' || e.key === 'Delete') && sel.size) { e.preventDefault(); archiveSel(); }
    else if (e.key === 'a' && (e.metaKey || e.ctrlKey) && state.prefs.board) {
      e.preventDefault();
      $$('#columns .tile[data-id]').forEach((t) => sel.add(t.dataset.id));
      paintSel();
    }
  });
  function archiveSel() {
    const ids = [...sel];
    clearSel();
    ids.forEach((id) => archive(id, true));
    toast(`Archived ${ids.length}. Restore them in the Archive.`);
  }
  $('#sel-bar').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const ids = [...sel];
    if (b.dataset.sel === 'done') ids.forEach((id) => moveTo(id, 'done'));
    else if (b.dataset.sel === 'note') ids.forEach((id) => setKind(id, 'note'));
    else if (b.dataset.sel === 'archive') { archiveSel(); return; }
    clearSel();
  });

  colsBox.addEventListener('pointerdown', (e) => {
    if (V().roomPointer(e)) return;
    if (e.button !== 0 || e.target.closest('button, input, a')) return;
    const tile = e.target.closest('.tile');
    // Empty space: start a selection box (mouse only; touch scrolls).
    if (!tile || !tile.dataset.id) { if (e.pointerType === 'mouse') startLasso(e); return; }
    if (tile.closest('.nodrag')) return;
    if (e.pointerType === 'mouse' && (e.metaKey || e.ctrlKey || e.shiftKey)) {
      const id = tile.dataset.id;
      if (sel.has(id)) sel.delete(id); else sel.add(id);
      paintSel();
      e.preventDefault();
      return;
    }
    // Pressing a card that is not selected drops the old selection.
    if (!sel.has(tile.dataset.id)) clearSel();
    const d = { free: tile.closest('.freeboard')?.dataset.view || null, tile, id: tile.dataset.id, pid: e.pointerId, x: e.clientX, y: e.clientY, px: e.clientX, py: e.clientY, touch: e.pointerType !== 'mouse', started: false, moved: false };
    if (d.touch) d.timer = setTimeout(() => { if (drag === d) beginDrag(d); }, 350);
    drag = d;
  });
  window.addEventListener('pointermove', (e) => {
    const d = drag;
    if (!d || e.pointerId !== d.pid) return;
    d.px = e.clientX; d.py = e.clientY;
    const dist = Math.hypot(d.px - d.x, d.py - d.y);
    if (!d.started) {
      if (d.touch) { if (dist > 10) { clearTimeout(d.timer); drag = null; } return; } // a scroll, not a drag
      if (dist < 6) return;
      beginDrag(d);
    }
    if (dist > 8) d.moved = true;
    placeGhost(d);
    hoverDrop(d);
  });
  window.addEventListener('pointerup', (e) => endDrag(e, false));
  window.addEventListener('pointercancel', (e) => endDrag(e, true));
  // Once a touch drag starts, stop the page from scrolling under the finger.
  document.addEventListener('touchmove', (e) => { if (drag && drag.started) e.preventDefault(); }, { passive: false });

  function beginDrag(d) {
    d.started = true;
    if (d.free) {
      // Free views: the card itself moves; there is no column to slot into.
      d.sx = d.tile.offsetLeft; d.sy = d.tile.offsetTop;
      d.tile.classList.add('lifted');
      d.group = sel.has(d.id) ? $$('#columns .tile.free.selected').filter((t) => t !== d.tile).map((el) => ({ el, sx: el.offsetLeft, sy: el.offsetTop })) : [];
      d.group.forEach((g) => g.el.classList.add('lifted'));
      document.body.classList.add('dragging-tile');
      if (d.touch && navigator.vibrate) navigator.vibrate(12);
      return;
    }
    const r = d.tile.getBoundingClientRect();
    d.ox = d.x - r.left; d.oy = d.y - r.top;
    d.from = { col: d.tile.closest('[data-col]')?.dataset.col, prev: tileSib(d.tile, 'previousElementSibling')?.dataset.id, next: tileSib(d.tile, 'nextElementSibling')?.dataset.id };
    const g = d.tile.cloneNode(true);
    g.classList.add('ghost');
    g.classList.remove('justdone');
    g.style.width = r.width + 'px';
    g.setAttribute('aria-hidden', 'true');
    d.many = sel.has(d.id) ? [...sel].filter((id) => id !== d.id) : [];
    if (d.many.length) { const n = document.createElement('b'); n.className = 'ghost-n'; n.textContent = '+' + d.many.length; g.appendChild(n); }
    document.body.appendChild(g);
    d.ghost = g;
    d.tile.classList.add('placeholder');
    document.body.classList.add('dragging-tile');
    if (d.touch && navigator.vibrate) navigator.vibrate(12);
    placeGhost(d);
    const loop = () => { autoScroll(d); d.raf = requestAnimationFrame(loop); };
    d.raf = requestAnimationFrame(loop);
  }
  function placeGhost(d) {
    if (d.free) {
      const dx = d.px - d.x, dy = d.py - d.y;
      d.tile.style.left = d.sx + dx + 'px'; d.tile.style.top = d.sy + dy + 'px';
      (d.group || []).forEach((g) => { g.el.style.left = g.sx + dx + 'px'; g.el.style.top = g.sy + dy + 'px'; });
      return;
    }
    if (d.ghost) d.ghost.style.transform = `translate(${d.px - d.ox}px, ${d.py - d.oy}px) rotate(${d.moved ? 2 : 0}deg) scale(1.03)`;
  }
  // Over the open Notes panel? Dropping there turns the card into a note.
  function overNotes(d) {
    const on = !!state.prefs.notes && !!document.elementFromPoint(d.px, d.py)?.closest('#notes-panel');
    $('#notes-panel').classList.toggle('drop', on);
    d.notes = on;
    return on;
  }
  function hoverDrop(d) {
    if (overNotes(d)) { $$('#columns .drop').forEach((z) => z.classList.toggle('drop', false)); return; }
    if (d.free) {
      const under = document.elementFromPoint(d.px, d.py);
      const zone = under && under.closest('#columns .zone, #columns .room, #columns .core');
      $$('#columns .drop').forEach((z) => z !== zone && z.classList.remove('drop'));
      if (zone) zone.classList.add('drop');
      return;
    }
    const el = document.elementFromPoint(d.px, d.py);
    const zone = el && el.closest('#columns [data-col]');
    $$('#columns [data-col].drop').forEach((z) => z !== zone && z.classList.remove('drop'));
    if (!zone) return;
    zone.classList.add('drop');
    const host = zone.querySelector('.rows') || zone;
    zone.querySelector('.hint')?.remove();
    const before = [...host.querySelectorAll(':scope > .tile:not(.placeholder)')].find((t) => {
      const r = t.getBoundingClientRect();
      return d.py < r.top + r.height / 2;
    });
    if (before) { if (d.tile.nextElementSibling !== before) host.insertBefore(d.tile, before); }
    else if (host.lastElementChild !== d.tile) host.appendChild(d.tile);
  }
  function autoScroll(d) {
    for (const el of [colsBox, ...colsBox.querySelectorAll('.col')]) {
      const r = el.getBoundingClientRect();
      if (d.px < r.left || d.px > r.right || d.py < r.top || d.py > r.bottom) continue;
      const before = el.scrollTop + el.scrollLeft;
      if (el.scrollHeight > el.clientHeight) {
        if (d.py < r.top + 48) el.scrollTop -= 10; else if (d.py > r.bottom - 48) el.scrollTop += 10;
      }
      if (el.scrollWidth > el.clientWidth) {
        if (d.px < r.left + 40) el.scrollLeft -= 14; else if (d.px > r.right - 40) el.scrollLeft += 14;
      }
      if (el.scrollTop + el.scrollLeft !== before) hoverDrop(d);
    }
  }
  function endDrag(e, cancelled) {
    const d = drag;
    if (!d || e.pointerId !== d.pid) return;
    clearTimeout(d.timer);
    drag = null;
    if (!d.started) return;
    $('#notes-panel').classList.toggle('drop', false);
    if (d.notes && !cancelled) { // dropped on the Notes panel
      cancelAnimationFrame(d.raf);
      if (d.ghost) d.ghost.remove();
      d.tile.classList.toggle('placeholder', false);
      document.body.classList.toggle('dragging-tile', false);
      const ids = [d.id, ...(d.many || []), ...(d.group || []).map((g) => g.el.dataset.id)];
      clearSel();
      ids.forEach((id) => setKind(id, 'note'));
      toast(ids.length > 1 ? `${ids.length} cards are notes now` : 'Saved as a note');
      renderBoard();
      return;
    }
    if (d.free) {
      d.tile.classList.remove('lifted');
      (d.group || []).forEach((g) => g.el.classList.toggle('lifted', false));
      document.body.classList.remove('dragging-tile');
      $$('#columns .drop').forEach((z) => z.classList.remove('drop'));
      if (cancelled) { renderBoard(); return; }
      if (d.touch && !d.moved) { renderBoard(); openPicker(d.id, d.px, d.py); return; }
      // Drop every lifted card, then draw the board once.
      holdRender = true;
      try { [d.tile, ...(d.group || []).map((g) => g.el)].forEach((el) => V().dropFree(d.free, el)); } finally { holdRender = false; }
      renderBoard();
      return;
    }
    cancelAnimationFrame(d.raf);
    d.ghost.remove();
    d.tile.classList.remove('placeholder');
    document.body.classList.remove('dragging-tile');
    $$('#columns [data-col].drop').forEach((z) => z.classList.remove('drop'));
    const t = taskById(d.id);
    if (cancelled || !t) { renderBoard(); return; }
    if (d.touch && !d.moved) { renderBoard(); openPicker(t.id, d.px, d.py); return; }
    const col = d.tile.closest('[data-col]')?.dataset.col;
    const prev = tileSib(d.tile, 'previousElementSibling')?.dataset.id;
    const next = tileSib(d.tile, 'nextElementSibling')?.dataset.id;
    if (!col || (col === d.from.col && prev === d.from.prev && next === d.from.next && !(d.many && d.many.length))) { renderBoard(); return; }
    const a = prev ? taskById(prev)?.order : null;
    const b = next ? taskById(next)?.order : null;
    const order = a != null && b != null ? (a + b) / 2 : a != null ? a + 1 : b != null ? b - 1 : 1;
    moveTo(t.id, col, order);
    // Selected cards come along, right after the dragged one.
    const many = d.many || [];
    const step = b != null ? (b - order) / (many.length + 1) : 1;
    many.forEach((id, i) => moveTo(id, col, order + step * (i + 1)));
    if (many.length) clearSel();
  }

  // Custom tile color: right-click on desktop, hold and let go on phones.
  const picker = $('#picker');
  function openPicker(id, x, y) {
    const t = taskById(id);
    if (!t) return;
    picker.innerHTML = '<div class="pick-row"><span>Color</span>' +
      SWATCHES.map(([n, c]) => `<button type="button" aria-label="${n}" data-c="${c}" style="background:${c}" class="${t.color === c ? 'on' : ''}"></button>`).join('') +
      `<button type="button" class="reset" data-c="">${isNote(t) ? 'Default' : 'Priority'}</button></div>` +
      '<div class="pick-row acts">' +
      (t.column === 'done' && !isNote(t) ? '<button type="button" class="act" data-act="undo">Not done</button>' : '') +
      `<button type="button" class="act" data-act="${isNote(t) ? 'task' : 'note'}">${isNote(t) ? 'Make it a task' : 'Make it a note'}</button>` +
      '<button type="button" class="act" data-act="archive">Archive</button>' +
      '<button type="button" class="act danger" data-act="delete">Delete</button></div>' +
      (noteWhen(t) ? `<div class="pick-when">Sent ${esc(noteWhen(t))}</div>` : '');
    picker.dataset.id = t.id;
    picker.hidden = false;
    const w = picker.offsetWidth, h = picker.offsetHeight;
    picker.style.left = Math.max(8, Math.min(x, innerWidth - w - 8)) + 'px';
    picker.style.top = Math.max(8, Math.min(y, innerHeight - h - 8)) + 'px';
    picker.querySelector('button').focus();
  }
  colsBox.addEventListener('contextmenu', (e) => {
    const tile = e.target.closest('.tile');
    if (!tile) return;
    e.preventDefault(); // on phones the picker opens on release instead
    if (drag || e.pointerType === 'touch') return;
    openPicker(tile.dataset.id, e.clientX, e.clientY);
  });
  picker.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const id = picker.dataset.id;
    if (b.dataset.act === 'delete' && !b.dataset.armed) { // ask twice; there is no pop-up in the app window
      b.dataset.armed = '1'; b.textContent = 'Click again to delete';
      return;
    }
    picker.hidden = true;
    const act = b.dataset.act;
    if (act === 'delete') {
      const t = taskById(id);
      if (t) { t.archived = true; renderBoard(); }
      api.deleteTask(id).then(() => toast('Deleted. The chat message stays.')).catch((err) => toast('Could not delete: ' + err));
      return;
    }
    if (act === 'undo') moveTo(id, 'todo');
    else if (act === 'archive') archive(id, true);
    else if (act === 'note' || act === 'task') setKind(id, act);
    else api.setColor(id, b.dataset.c || null);
  });
  document.addEventListener('pointerdown', (e) => { if (!picker.hidden && !picker.contains(e.target)) picker.hidden = true; });

  // ---------- Board toggle ----------
  function applyBoardPref() {
    if (typeof fitPanes === 'function') fitPanes();
    $('#app').classList.toggle('board-open', state.prefs.board);
    $('#toggle-board').setAttribute('aria-pressed', String(state.prefs.board));
  }
  $('#toggle-board').addEventListener('click', () => { state.prefs.board = !state.prefs.board; savePrefs(); applyBoardPref(); });
  $('#close-board').addEventListener('click', () => { state.prefs.board = false; savePrefs(); applyBoardPref(); });

  // ---------- Panel sizes (drag the edge of the board or notes) ----------
  const CHAT_MIN = 340;
  function fitPanes() {
    const app = $('#app');
    if (window.innerWidth <= 860) { app.style.removeProperty('--board-w'); app.style.removeProperty('--notes-w'); return; }
    const room = window.innerWidth - CHAT_MIN;
    let notes = state.prefs.notes ? clampN(state.prefs.notesW || 360, 240, 640) : 0;
    let board = state.prefs.board ? clampN(state.prefs.boardW || 800, 420, 1600) : 0;
    if (board + notes > room) { // shrink the board first, then the notes
      board = state.prefs.board ? Math.max(420, room - notes) : 0;
      if (board + notes > room) notes = state.prefs.notes ? Math.max(240, room - board) : 0;
    }
    if (board) app.style.setProperty('--board-w', board + 'px');
    if (notes) app.style.setProperty('--notes-w', notes + 'px');
  }
  function clampN(v, a, b) { return Math.max(a, Math.min(b, v)); }
  let fitT = 0;
  window.addEventListener('resize', () => { fitPanes(); clearTimeout(fitT); fitT = setTimeout(renderBoard, 200); });
  $$('.splitter').forEach((bar) => {
    const key = bar.dataset.split === 'board' ? 'boardW' : 'notesW';
    const pane = bar.dataset.split === 'board' ? '#board' : '#notes-panel';
    const save = () => { savePrefs(); renderBoard(); };
    bar.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      bar.setPointerCapture(e.pointerId);
      const start = { x: e.clientX, w: $(pane).getBoundingClientRect().width };
      $('#app').classList.add('resizing');
      const move = (ev) => { state.prefs[key] = Math.round(start.w + (start.x - ev.clientX)); fitPanes(); };
      const up = () => {
        bar.removeEventListener('pointermove', move); bar.removeEventListener('pointerup', up); bar.removeEventListener('pointercancel', up);
        state.prefs[key] = Math.round($(pane).getBoundingClientRect().width);
        $('#app').classList.remove('resizing'); save();
      };
      bar.addEventListener('pointermove', move); bar.addEventListener('pointerup', up); bar.addEventListener('pointercancel', up);
    });
    bar.addEventListener('dblclick', () => { delete state.prefs[key]; fitPanes(); save(); }); // back to the normal size
    bar.addEventListener('keydown', (e) => {
      const step = e.key === 'ArrowLeft' ? 24 : e.key === 'ArrowRight' ? -24 : 0;
      if (!step) return;
      e.preventDefault();
      state.prefs[key] = Math.round($(pane).getBoundingClientRect().width + step); fitPanes(); clearTimeout(fitT); fitT = setTimeout(save, 250);
    });
  });

  // ---------- Notes panel (its own page on the right) ----------
  function applyNotesPref() {
    fitPanes();
    $('#app').classList.toggle('notes-open', !!state.prefs.notes);
    $('#toggle-notes').setAttribute('aria-pressed', String(!!state.prefs.notes));
    renderNotesPanel();
    // Free views measure the board, so draw them again once it has its new width.
    clearTimeout(applyNotesPref.t);
    applyNotesPref.t = setTimeout(renderBoard, 380);
  }
  $('#toggle-notes').addEventListener('click', () => { state.prefs.notes = !state.prefs.notes; savePrefs(); applyNotesPref(); });
  $('#close-notes').addEventListener('click', () => { state.prefs.notes = false; savePrefs(); applyNotesPref(); });
  // Note options menu ("..." on a note).
  const noteMenu = $('#note-menu');
  function openNoteMenu(id, anchor) {
    const t = taskById(id);
    if (!t) return;
    const c = isHex(t.color) ? t.color : NOTE_C;
    noteMenu.innerHTML = `<div class="nm-when">${esc(noteWhen(t) || 'Sent from the chat')}</div>
      <button type="button" role="menuitem" data-nm="copy">Copy text</button>
      ${t.source_event ? '<button type="button" role="menuitem" data-nm="chat">Show in chat</button>' : ''}
      <button type="button" role="menuitem" data-nm="task">Make it a task</button>
      <div class="nm-colors">${SWATCHES.map(([n, col]) => `<button type="button" aria-label="${n}" data-nm-color="${col}" style="background:${col}" class="${c === col ? 'on' : ''}"></button>`).join('')}</div>
      <button type="button" role="menuitem" data-nm="archive">Archive</button>
      <button type="button" role="menuitem" class="danger" data-nm="delete">Delete</button>`;
    noteMenu.dataset.id = id;
    noteMenu.hidden = false;
    const r = anchor.getBoundingClientRect();
    const w = noteMenu.offsetWidth, h = noteMenu.offsetHeight;
    noteMenu.style.left = Math.max(8, Math.min(r.right - w, window.innerWidth - w - 8)) + 'px';
    noteMenu.style.top = (r.bottom + 6 + h > window.innerHeight ? Math.max(8, r.top - h - 6) : r.bottom + 6) + 'px';
    noteMenu.querySelector('[data-nm]').focus();
  }
  function closeNoteMenu() { noteMenu.hidden = true; }
  noteMenu.addEventListener('click', async (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const id = noteMenu.dataset.id;
    const t = taskById(id);
    if (!t) { closeNoteMenu(); return; }
    if (b.dataset.nmColor) { api.setColor(id, b.dataset.nmColor === NOTE_C ? null : b.dataset.nmColor); closeNoteMenu(); return; }
    const act = b.dataset.nm;
    if (act === 'delete' && !b.dataset.armed) { // ask twice; there is no pop-up in the app window
      b.dataset.armed = '1'; b.textContent = 'Click again to delete for good';
      return;
    }
    closeNoteMenu();
    if (act === 'copy') {
      try { await navigator.clipboard.writeText([t.title, t.body].filter(Boolean).join('\n')); toast('Copied'); } catch { toast('Could not copy'); }
    } else if (act === 'chat') {
      if (window.innerWidth <= 860) { state.prefs.notes = false; savePrefs(); applyNotesPref(); }
      const el = $(`#messages .msg[data-id="${CSS.escape(t.source_event)}"]`);
      if (el) {
        el.firstElementChild.scrollIntoView({ block: 'center', behavior: 'smooth' });
        el.classList.toggle('flash', false); void el.offsetWidth; el.classList.add('flash');
      } else toast('That message is not loaded');
    } else if (act === 'task') setKind(id, 'task');
    else if (act === 'archive') archive(id, true);
    else if (act === 'delete') {
      t.archived = true; renderBoard(); // hide it at once
      api.deleteTask(id).then(() => toast('Note deleted. The chat message stays.')).catch((err) => toast('Could not delete: ' + err));
    }
  });
  document.addEventListener('pointerdown', (e) => { if (!noteMenu.hidden && !noteMenu.contains(e.target) && !e.target.closest('[data-note-menu]')) closeNoteMenu(); });
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !noteMenu.hidden) closeNoteMenu(); });

  $('#notes-list').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.noteMenu) { noteMenu.hidden || noteMenu.dataset.id !== b.dataset.noteMenu ? openNoteMenu(b.dataset.noteMenu, b) : closeNoteMenu(); return; }
    if (b.dataset.archive) archive(b.dataset.archive, true);
    else if (b.dataset.kind) setKind(b.dataset.for, b.dataset.kind);
  });

  // ---------- Search UI ----------
  function markCurrent() {
    const n = search.hits.length;
    $('#q-count').textContent = !search.q ? '' : n ? `${search.i + 1} of ${n}` : 'No matches';
    $('#q-prev').disabled = $('#q-next').disabled = n < 2;
    $$('#messages .msg.current').forEach((el) => el.classList.remove('current'));
    const id = search.hits[search.i];
    if (id != null) $(`#messages .msg[data-id="${CSS.escape(id)}"]`)?.classList.add('current');
  }
  function goHit(i) {
    const n = search.hits.length;
    if (!n) { search.i = -1; markCurrent(); return; }
    search.i = ((i % n) + n) % n;
    markCurrent();
    const el = $('#messages .msg.current');
    if (!el) return;
    el.firstElementChild.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    el.classList.remove('flash');
    void el.offsetWidth;
    el.classList.add('flash');
  }
  function openSearch() {
    $('#search').hidden = false;
    $('#open-search').setAttribute('aria-expanded', 'true');
    $('#q').focus();
    $('#q').select();
  }
  function closeSearch() {
    $('#search').hidden = true;
    $('#open-search').setAttribute('aria-expanded', 'false');
    $('#q').value = '';
    search.q = ''; search.hits = []; search.i = -1;
    renderMessages(true);
  }
  $('#open-search').addEventListener('click', () => ($('#search').hidden ? openSearch() : closeSearch()));
  $('#q-close').addEventListener('click', closeSearch);
  $('#q-prev').addEventListener('click', () => goHit(search.i - 1));
  $('#q-next').addEventListener('click', () => goHit(search.i + 1));
  $('#q').addEventListener('input', () => {
    search.q = $('#q').value.trim();
    renderMessages();
    goHit(search.hits.length - 1); // newest match first
  });
  $('#q').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); goHit(search.i + (e.shiftKey ? 1 : -1)); }
    if (e.key === 'Escape') { e.stopPropagation(); closeSearch(); }
  });
  document.addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f' && !$('#main').hidden) { e.preventDefault(); openSearch(); }
    if (e.key === 'Escape') picker.hidden = true;
  });

  // ---------- Composer ----------
  const input = $('#text');
  let localN = 0;
  function syncComposer() {
    const typing = input.value.trim().length > 0;
    $('#send').hidden = !typing;
    $('#camera').hidden = typing;
    $('#attach').hidden = typing;
  }
  input.addEventListener('input', syncComposer);

  /** Shows the message at once, then sends it. "Reading…" shows until the board is updated. */
  function sendNow(text, image, retry) {
    const m = retry || { id: `local-${Date.now()}-${++localN}`, body: text, own: true, ts: Date.now(), reply: null, local: true, image: image ? { mxc: image.preview } : null };
    m.pending = true;
    m.failed = null;
    if (!retry) state.messages.push(m);
    if (image) state.images.set(m.image.mxc, image.url);
    renderMessages(true);
    const job = image ? api.sendImage(image.name, image.mime, image.b64, text || null, m.id) : api.sendText(text, m.id);
    job.then(() => {
      const x = findMsg(m.id);
      if (x) { x.pending = false; x.local = false; }
      renderMessages();
    }).catch((err) => {
      const x = findMsg(m.id);
      if (x) { x.pending = false; x.failed = String(err); }
      renderMessages();
    });
  }
  $('#composer').addEventListener('submit', (e) => {
    e.preventDefault();
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    syncComposer();
    sendNow(text);
  });
  $('#messages').addEventListener('click', (e) => {
    const flip = e.target.closest('[data-kind]');
    if (flip) { setKind(flip.dataset.for, flip.dataset.kind); return; }
    const id = e.target.closest('[data-retry]')?.dataset.retry;
    const m = id && state.messages.find((x) => x.id === id);
    if (m) sendNow(m.body, null, m);
  });
  $('#attach').addEventListener('click', () => $('#file-pick').click());
  $('#camera').addEventListener('click', () => $('#file-camera').click());
  async function sendFile(file) {
    if (!file) return;
    const buf = new Uint8Array(await file.arrayBuffer());
    let bin = '';
    for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode.apply(null, buf.subarray(i, i + 0x8000));
    const caption = input.value.trim();
    input.value = '';
    syncComposer();
    const preview = 'local:' + Date.now() + '-' + (++localN);
    sendNow(caption, { name: file.name || 'photo.jpg', mime: file.type || 'image/jpeg', b64: btoa(bin), preview, url: URL.createObjectURL(file) });
  }
  $('#file-pick').addEventListener('change', (e) => { sendFile(e.target.files[0]); e.target.value = ''; });
  $('#file-camera').addEventListener('change', (e) => { sendFile(e.target.files[0]); e.target.value = ''; });
  // Paste or drop an image into the chat.
  document.addEventListener('paste', (e) => {
    const f = [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (f) { e.preventDefault(); sendFile(f); }
  });
  $('#inbox').addEventListener('dragover', (e) => { if ([...(e.dataTransfer?.types || [])].includes('Files')) e.preventDefault(); });
  $('#inbox').addEventListener('drop', (e) => {
    const f = [...(e.dataTransfer?.files || [])].find((f) => f.type.startsWith('image/'));
    if (f) { e.preventDefault(); sendFile(f); }
  });

  // ---------- Settings ----------
  function show(screen) {
    ['login', 'main', 'settings'].forEach((s) => { $('#' + s).hidden = s !== screen; });
  }
  $('#open-settings').addEventListener('click', () => show('settings'));
  $('#close-settings').addEventListener('click', () => show('main'));
  $$('#settings .tab').forEach((tab) => tab.addEventListener('click', () => {
    $$('#settings .tab').forEach((t) => t.classList.toggle('active', t === tab));
    $$('#settings .pane').forEach((p) => { p.hidden = p.dataset.pane !== tab.dataset.tab; });
  }));
  function setSwitch(el, on) { el.setAttribute('aria-checked', String(!!on)); }
  const isOn = (el) => el.getAttribute('aria-checked') === 'true';
  // Type right away: focus the message box when the app opens (if the
  // setting is on) or when opened from the "New task" home-screen shortcut.
  // On Android the app's Java side opens the keyboard.
  function typeNow() {
    if ($('#main').hidden) return;
    if (state.prefs.phoneStart !== 'chat' && window.innerWidth <= 860 && (state.prefs.board || state.prefs.notes)) {
      state.prefs.board = false; state.prefs.notes = false; applyBoardPref(); applyNotesPref();
    }
    const box = $('#text');
    box.focus({ preventScroll: true });
    if (window.TodoAndroid) window.TodoAndroid.showKeyboard();
  }
  function readyToType(resumed) {
    const shortcut = !!(window.TodoAndroid && window.TodoAndroid.takeCompose());
    if (shortcut || (state.prefs.openKeyboard && (!resumed || window.innerWidth <= 860))) setTimeout(typeNow, resumed ? 50 : 250);
  }
  window.__todoCompose = () => setTimeout(typeNow, 50);
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') readyToType(true); });
  setSwitch($('#open-keyboard'), !!state.prefs.openKeyboard);
  $('#open-keyboard').addEventListener('click', () => { state.prefs.openKeyboard = !state.prefs.openKeyboard; savePrefs(); setSwitch($('#open-keyboard'), state.prefs.openKeyboard); });
  function paintStart() {
    $$('#phone-start button').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.start === (state.prefs.phoneStart || 'chat'))));
  }
  $('#phone-start').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-start]');
    if (!b) return;
    state.prefs.phoneStart = b.dataset.start; savePrefs(); paintStart();
  });
  paintStart();
  $('#celebrate').addEventListener('click', () => { state.prefs.celebrate = !state.prefs.celebrate; savePrefs(); setSwitch($('#celebrate'), state.prefs.celebrate); });

  function applyStatus(st) {
    state.status = st;
    $('#sync-user').textContent = st.user || '–';
    $('#sync-device').textContent = st.device || '–';
    const smart = st.smart || {};
    setSwitch($('#smart'), smart.enabled);
    setSwitch($('#external'), st.external !== false);
    paintVault(st.vault || 'off');
    $('#model-status').textContent = smart.built_in === false
      ? 'This is the Lite build, with no AI model. Lite rules read dates, times and "urgent".'
      : smart.enabled
        ? (smart.available ? 'On. Uses the small model on this device, with the lite rules as backup.' : 'On, but the model file is not downloaded yet. Lite rules are used until it is.')
        : 'Off. Lite rules read dates, times and "urgent" with no model.';
    const style = st.style || {};
    setSwitch($('#st-tidy'), style.tidy !== false);
    setSwitch($('#st-emojis'), !!style.emojis);
    if (document.activeElement !== $('#st-custom')) $('#st-custom').value = style.custom || '';
    $('#st-custom-note').textContent = smart.enabled && smart.available
      ? 'The on-device model follows these rules.'
      : 'Your own rules need Smart parsing. Clear titles and emojis also work without it.';
    stylePreview();
  }
  // The optional extra lock.
  const VAULT_TEXT = {
    off: 'Off. Matrix encryption only.',
    on: '🔒 On. New tasks and messages are sealed on this device.',
    paused: 'Paused. New items use Matrix encryption only. Old sealed items still open here.',
    locked: '🔒 On, but this device is locked. Type the passphrase to read sealed items.',
  };
  function paintVault(v) {
    $('#vault-state').textContent = VAULT_TEXT[v] || VAULT_TEXT.off;
    $('#vault-state').dataset.v = v;
    $('#vault-on').hidden = !(v === 'off' || v === 'paused');
    $('#vault-pass2').hidden = v === 'paused';
    $('#vault-go').textContent = v === 'paused' ? 'Turn on again' : 'Turn on';
    $('#vault-pass').placeholder = v === 'paused' ? 'Your passphrase' : 'Passphrase (8 or more characters)';
    $('#vault-unlock').hidden = v !== 'locked';
    $('#vault-pause').hidden = v !== 'on';
    $('#vault-pause').dataset.armed = '';
    $('#vault-pause').textContent = 'Pause the extra lock';
    $('#locked-banner').hidden = v !== 'locked';
  }
  function vaultErr(e) { const el = $('#vault-err'); el.textContent = e ? String(e.message || e) : ''; el.hidden = !e; }
  async function vaultDo(fn) {
    vaultErr(null);
    $$('#vault-card button').forEach((b) => { b.disabled = true; });
    try { applyStatus(await fn()); $$('#vault-card input').forEach((i) => { i.value = ''; }); }
    catch (e) { vaultErr(e); }
    finally { $$('#vault-card button').forEach((b) => { b.disabled = false; }); }
  }
  $('#vault-on').addEventListener('submit', (e) => {
    e.preventDefault();
    const p = $('#vault-pass').value;
    const again = state.status && state.status.vault === 'paused';
    if (p.length < 8) return vaultErr('The passphrase needs 8 or more characters');
    if (!again && p !== $('#vault-pass2').value) return vaultErr('The two passphrases are not the same');
    vaultDo(() => api.vaultEnable(p));
  });
  $('#vault-unlock').addEventListener('submit', (e) => { e.preventDefault(); vaultDo(() => api.vaultUnlock($('#vault-key').value)); });
  $('#vault-pause').addEventListener('click', (e) => {
    const b = e.currentTarget;
    if (b.dataset.armed !== '1') { b.dataset.armed = '1'; b.textContent = 'Click again to pause'; return; }
    vaultDo(() => api.vaultPause());
  });
  $('#locked-banner').addEventListener('click', () => {
    show('settings');
    const tab = $('#settings .tab[data-tab="sync"]');
    if (tab) tab.click();
  });
  $('#external').addEventListener('click', async () => applyStatus(await api.setExternal(!isOn($('#external')))));
  $('#smart').addEventListener('click', async () => applyStatus(await api.setSmart(!isOn($('#smart')))));

  // Title style: clear titles, emojis, your own rules.
  function currentStyle() {
    return { tidy: isOn($('#st-tidy')), emojis: isOn($('#st-emojis')), custom: $('#st-custom').value.trim() };
  }
  function stylePreview() {
    const s = currentStyle();
    $('#st-preview-title').textContent = (s.emojis ? '🦷 ' : '') + (s.tidy ? 'Call the dentist' : 'i need to call the dentist pls');
  }
  async function saveStyle() {
    stylePreview();
    try {
      applyStatus(await api.setStyle(currentStyle()));
      $('#st-saved').textContent = 'Saved';
      clearTimeout(saveStyle.t);
      saveStyle.t = setTimeout(() => { $('#st-saved').textContent = ''; }, 1500);
    } catch (err) { $('#st-saved').textContent = 'Not saved: ' + err; }
  }
  ['#st-tidy', '#st-emojis'].forEach((sel) => $(sel).addEventListener('click', () => { setSwitch($(sel), !isOn($(sel))); saveStyle(); }));
  $('#st-custom').addEventListener('input', () => { clearTimeout(saveStyle.d); saveStyle.d = setTimeout(saveStyle, 700); });
  $('#st-presets').addEventListener('click', (e) => {
    const rule = e.target.closest('button')?.dataset.rule;
    const box = $('#st-custom');
    if (!rule || box.value.includes(rule)) return;
    box.value = (box.value.trim() ? box.value.trim().replace(/\.?$/, '. ') : '') + rule;
    saveStyle();
  });

  // Click twice to log out (the app window has no confirm pop-up).
  $('#logout').addEventListener('click', async (e) => {
    const b = e.currentTarget;
    if (!b.dataset.armed) {
      b.dataset.armed = '1'; b.dataset.was = b.textContent; b.textContent = 'Click again to log out';
      setTimeout(() => { delete b.dataset.armed; b.textContent = b.dataset.was; }, 3500);
      return;
    }
    delete b.dataset.armed; b.textContent = b.dataset.was;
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
    readyToType(false);
    if (!listening) {
      listening = true;
      api.on('chat-ack', ({ local_id, id }) => {
        state.acks.set(local_id, id);
        const m = state.messages.find((x) => x.id === local_id);
        const dup = state.messages.find((x) => x.id === id);
        if (m && dup) { dup.pending = m.pending; dup.local = m.local; state.messages.splice(state.messages.indexOf(m), 1); }
        else if (m) m.id = id;
        renderMessages();
      });
      api.on('chat', upsertMessage);
      api.on('reload', () => location.reload());
      api.on('board', (tasks) => { state.tasks = tasks; renderBoard(); });
      api.on('layouts', (layouts) => { state.layouts = layouts || {}; renderBoard(); });
      api.on('completed', ({ id, title }) => { justDone = id; renderBoard(); celebrate(title); });
      api.on('sync', ({ online }) => {
        $('.sync').classList.toggle('offline', !online);
        $('#sync-label').textContent = online ? 'Synced' : 'Offline · changes wait';
      });
    }
    const data = await api.load();
    state.messages = data.messages;
    state.tasks = data.tasks;
    state.layouts = data.layouts || {};
    renderMessages(true);
    renderBoard();
    if (api.demo) $('#sync-label').textContent = 'Demo mode · not synced';
  }

  applyAccent();
  // On a phone, one page fills the screen. Open on the page picked in
  // Settings > Appearance (the chat by default), not the last one open.
  if (window.innerWidth <= 860) {
    const start = state.prefs.phoneStart || 'chat';
    state.prefs.board = start === 'board';
    state.prefs.notes = start === 'notes';
  }
  applyBoardPref();
  applyNotesPref();
  // Turn slides back on once the first page is drawn.
  requestAnimationFrame(() => requestAnimationFrame(() => $('#app').classList.remove('booting')));
  applyView();
  setSwitch($('#celebrate'), state.prefs.celebrate);
  syncComposer();
  function startNotes(st) {
    if (st.last_crash) setTimeout(() => toast('The app stopped last time: ' + st.last_crash), 800);
  }
  api.status().then((st) => {
    startNotes(st);
    if (st.logged_in) return start(st);
    show('login');
    if (st.restore_error) $('#login-error').textContent = 'Your saved login could not be opened, so please log in again. (' + st.restore_error + ')';
  }).catch((e) => { show('login'); $('#login-error').textContent = String(e); });
})();
