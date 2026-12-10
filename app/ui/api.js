// Bridge to the Rust backend (Tauri). In a normal browser there is no backend,
// so a small demo backend runs instead. That makes the UI easy to try and test.
(function () {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) {
    const { invoke } = tauri.core;
    const { listen } = tauri.event;
    window.api = {
      demo: false,
      status: () => invoke('status'),
      login: (homeserver, user, password) => invoke('login', { homeserver, user, password }),
      logout: () => invoke('logout'),
      load: () => invoke('load'),
      sendText: (text, localId) => invoke('send_text', { text, localId }),
      sendImage: (name, mime, bytesB64, caption, localId) => invoke('send_image', { name, mime, bytesB64, caption, localId }),
      moveTask: (id, column, order) => invoke('move_task', { id, column, order }),
      setColor: (id, color) => invoke('set_color', { id, color }),
      image: (mxc) => invoke('image', { mxc }),
      setSmart: (enabled) => invoke('set_smart', { enabled }),
      setExternal: (on) => invoke('set_external', { on }),
      vaultEnable: (passphrase) => invoke('vault_enable', { passphrase }),
      vaultUnlock: (passphrase) => invoke('vault_unlock', { passphrase }),
      vaultPause: () => invoke('vault_pause'),
      setStyle: (style) => invoke('set_style', { style }),
      setArchived: (id, archived) => invoke('set_archived', { id, archived }),
      setKind: (id, kind) => invoke('set_kind', { id, kind }),
      deleteTask: (id) => invoke('delete_task', { id }),
      placeTask: (id, view, at, progress, column) => invoke('place_task', { id, view, at, progress, column }),
      setLayout: (view, layout) => invoke('set_layout', { view, layout }),
      on: (name, fn) => listen(name, (e) => fn(e.payload)),
    };
    return;
  }

  // ---------- Demo backend ----------
  const handlers = {};
  const layouts = {};
  let demoExternal = true;
  let demoVault = 'off';
  let demoPass = null;
  const emit = (name, payload) => (handlers[name] || []).forEach((fn) => fn(payload));
  const iso = (d) => d.toISOString().slice(0, 10);
  const day = (n) => { const d = new Date(); d.setDate(d.getDate() + n); return iso(d); };
  let n = 0;
  const id = () => 'demo-' + (++n);
  const tasks = [
    { id: id(), title: 'Call dentist', column: 'todo', priority: 'high', due: { date: day(2), time: '15:00:00' }, tags: ['health'], order: 1 },
    { id: id(), title: 'Buy oat milk', column: 'todo', priority: 'medium', due: { date: day(1) }, tags: ['errands'], order: 2 },
    { id: id(), title: 'Buy eggs', column: 'todo', priority: 'medium', due: { date: day(1) }, tags: ['errands'], order: 3 },
    { id: id(), title: 'Write project brief', column: 'doing', priority: 'medium', due: { date: day(0) }, tags: ['work'], color: '#C3B5FF', order: 1, progress: 45 },
    { id: id(), title: 'Fix bike brakes', column: 'doing', priority: 'low', tags: ['home'], order: 2, progress: 70 },
    { id: id(), title: 'Tax form', column: 'done', priority: 'high', tags: ['finance'], order: 1 },
  ];
  tasks.push(
    { id: id(), title: 'Wifi at mom\'s is sunflower42', kind: 'note', column: 'todo', priority: 'low', tags: [], order: 9 },
    { id: id(), title: 'Gift idea for Sam', body: 'Gift idea for Sam. Blue tulips and that ceramic mug from the market. Her birthday is in May.', kind: 'note', column: 'todo', priority: 'low', tags: [], color: '#FFA8D9', order: 10 },
  );
  const messages = [
    { id: '$1', body: 'buy oat milk and eggs tomorrow', own: true, ts: Date.now() - 3e6,
      reply: { added: [{ title: 'Buy oat milk', due: tasks[1].due }, { title: 'Buy eggs', due: tasks[2].due }], moved: [], not_found: [] } },
    { id: '$2', body: 'call dentist friday 3pm, its urgent', own: true, ts: Date.now() - 2e6,
      reply: { added: [{ title: 'Call dentist', due: tasks[0].due, priority: 'high' }], moved: [], not_found: [] } },
    { id: '$3', body: 'done with the tax form', own: true, ts: Date.now() - 1e6,
      reply: { added: [], moved: [{ title: 'Tax form', column: 'done' }], not_found: [] } },
  ];
  let style = { tidy: true, emojis: false, custom: '' };
  const EMOJI = [[/dentist|teeth/, '🦷'], [/milk|eggs|bread|grocer|coffee/, '🛒'], [/call|phone/, '📞'], [/email|mail/, '📧'], [/write|brief|report/, '📝'],
    [/pay|bill|tax|rent/, '💸'], [/fix|repair|bike|car/, '🔧'], [/clean|laundry|dishes/, '🧹'], [/gym|run|yoga/, '🏃'], [/buy|order|shop/, '🛍️']];
  function styled(title) {
    if (style.tidy) {
      title = title.replace(/^(i need to|i have to|need to|remember to|don'?t forget to|gotta|please|pls)\s+/i, '').replace(/\s+(please|pls)$/i, '').replace(/[.!?,]+$/, '');
      title = title.charAt(0).toUpperCase() + title.slice(1);
    }
    if (style.emojis) title = ((EMOJI.find(([re]) => re.test(title.toLowerCase())) || [0, '📌'])[1]) + ' ' + title;
    return title;
  }
  const VERBS = ['buy', 'get', 'call', 'email', 'fix', 'clean', 'book', 'pay', 'send', 'write', 'pick'];
  function demoParse(text) {
    const t = text.trim();
    const note = t.match(/^(note to self|note|idea|thought|fyi)\s*[:\-]?\s+(.+)$/is);
    if (note || /^https?:\/\/\S+$/.test(t) || (/\s(is|are|was)\s/i.test(t) && !/^(buy|call|fix|clean|pay|get|send|book|email|write)\b/i.test(t) && !/(done|finished)\.?$/i.test(t))) {
      const body = note ? note[2] : t;
      return { note: { title: body.split(/\.\s|\n/)[0].replace(/^./, (c) => c.toUpperCase()).slice(0, 60), body } };
    }
    const done = t.match(/^(done with|finished|did|completed)\s+(the\s+)?(.+)$/i);
    if (done) return { done: done[3].split(/\s+and\s+|,/).map((s) => s.trim()) };
    let rest = t.replace(/,?\s*(it'?s\s+)?(urgent|asap)!?/i, '');
    const high = rest !== t || /!/.test(t);
    let due = null;
    if (/\btomorrow\b/i.test(rest)) { due = { date: day(1) }; rest = rest.replace(/\s*\btomorrow\b/i, ''); }
    if (/\btoday\b/i.test(rest)) { due = { date: day(0) }; rest = rest.replace(/\s*\btoday\b/i, ''); }
    let parts = rest.split(/\s+and\s+|,\s*/).map((s) => s.trim()).filter(Boolean);
    // Like the app: only a list of short things splits; a long sentence stays one task.
    if (parts.length > 1 && parts.some((x) => x.split(/\s+/).length > 4)) parts = [rest.trim().replace(/[.!]+$/, '')];
    const verb = (parts[0] || '').split(' ')[0].toLowerCase();
    return {
      add: parts.map((p, i) => {
        let title = i > 0 && VERBS.includes(verb) && !VERBS.includes(p.split(' ')[0].toLowerCase()) ? verb + ' ' + p : p;
        title = styled(title.charAt(0).toUpperCase() + title.slice(1));
        return { title, priority: high ? 'high' : due ? 'medium' : 'low', due };
      }),
    };
  }
  const nextOrder = (col) => Math.max(0, ...tasks.filter((t) => t.column === col).map((t) => t.order)) + 1;
  const board = () => emit('board', tasks.map((t) => ({ ...t })));

  window.api = {
    demo: true,
    status: async () => ({ logged_in: true, user: '@demo:example.org', device: 'Demo (browser)', smart: { enabled: false, available: false }, style: { ...style }, external: demoExternal, vault: demoVault }),
    login: async () => window.api.status(),
    vaultEnable: async (p) => {
      if (p.length < 8) throw 'The passphrase needs 8 or more characters';
      if (demoPass && p !== demoPass) throw 'That passphrase is not right';
      demoPass = p; demoVault = 'on'; return window.api.status();
    },
    vaultUnlock: async (p) => { if (p !== demoPass) throw 'That passphrase is not right'; demoVault = 'on'; return window.api.status(); },
    vaultPause: async () => { demoVault = 'paused'; return window.api.status(); },
    logout: async () => {},
    load: async () => ({ messages: messages.slice(), tasks: tasks.map((t) => ({ ...t })), layouts: { ...layouts } }),
    // Like the app: the UI shows the message first; the send is acked, then
    // the parse finishes a bit later.
    sendText: async (text, localId) => {
      const m = { id: id(), body: text, own: true, ts: Date.now(), reply: null };
      await new Promise((r) => setTimeout(r, 120));
      messages.push(m);
      if (localId) emit('chat-ack', { local_id: localId, id: m.id });
      emit('chat', { ...m });
      await new Promise((r) => setTimeout(r, 900));
      const p = demoParse(text);
      const reply = { added: [], moved: [], not_found: [] };
      if (p.note) {
        const nid = id();
        tasks.push({ id: nid, title: p.note.title, body: p.note.body, kind: 'note', column: 'todo', priority: 'low', tags: [], order: nextOrder('todo'), source_event: m.id });
        reply.added.push({ id: nid, kind: 'note', title: p.note.title });
      }
      (p.add || []).forEach((d) => {
        const tid = id();
        tasks.push({ id: tid, title: d.title, column: 'todo', priority: d.priority, due: d.due, tags: [], order: nextOrder('todo'), source_event: m.id });
        reply.added.push({ ...d, id: tid, kind: 'task' });
      });
      (p.done || []).forEach((q) => {
        const words = q.toLowerCase().split(/\W+/).filter((w) => w.length > 2);
        const t = tasks.find((t) => t.column !== 'done' && words.some((w) => t.title.toLowerCase().includes(w)));
        if (t) { t.column = 'done'; t.order = nextOrder('done'); reply.moved.push({ title: t.title, column: 'done' }); setTimeout(() => emit('completed', { id: t.id, title: t.title }), 0); }
        else reply.not_found.push(q);
      });
      m.reply = reply;
      emit('chat', { ...m });
      board();
    },
    sendImage: async (name, mime, b64, caption, localId) => {
      const url = 'data:' + mime + ';base64,' + b64;
      const m = { id: id(), body: caption || '', own: true, ts: Date.now(), image: { mxc: url }, reply: null };
      await new Promise((r) => setTimeout(r, 300));
      messages.push(m);
      if (localId) emit('chat-ack', { local_id: localId, id: m.id });
      emit('chat', { ...m });
      if (caption) await new Promise((r) => setTimeout(r, 700));
      if (caption) {
        const p = demoParse(caption);
        m.reply = { added: [], moved: [], not_found: [] };
        (p.add || []).forEach((d) => {
          tasks.push({ id: id(), title: d.title, column: 'todo', priority: d.priority, due: d.due, tags: [], image: { mxc: url }, order: nextOrder('todo') });
          m.reply.added.push(d);
        });
        emit('chat', { ...m });
        board();
      }
    },
    moveTask: async (tid, column, order) => {
      const t = tasks.find((x) => x.id === tid);
      if (!t) return;
      const was = t.column;
      t.column = column;
      t.order = order != null ? order : nextOrder(column);
      board();
      if (column === 'done' && was !== 'done') emit('completed', { id: t.id, title: t.title });
    },
    setColor: async (tid, color) => { const t = tasks.find((x) => x.id === tid); if (t) { t.color = color || undefined; board(); } },
    image: async (mxc) => mxc,
    setSmart: async () => window.api.status(),
    setExternal: async (on) => { demoExternal = on; return window.api.status(); },
    setArchived: async (tid, on) => { const t = tasks.find((x) => x.id === tid); if (t) { t.archived = on; board(); } },
    setKind: async (tid, kind) => { const t = tasks.find((x) => x.id === tid); if (t) { t.kind = kind; board(); } },
    deleteTask: async (tid) => { const i = tasks.findIndex((x) => x.id === tid); if (i >= 0) { tasks.splice(i, 1); board(); } },
    placeTask: async (tid, view, at, progress, column) => {
      const t = tasks.find((x) => x.id === tid);
      if (!t) return;
      if (view && at) t.places = { ...(t.places || {}), [view]: at };
      if (progress != null) t.progress = progress;
      const was = t.column;
      if (column) { t.column = column; t.order = nextOrder(column); }
      board();
      if (column === 'done' && was !== 'done') emit('completed', { id: t.id, title: t.title });
    },
    setLayout: async (view, layout) => { layouts[view] = layout; emit('layouts', { ...layouts }); },
    setStyle: async (s) => { style = { ...style, ...s }; return window.api.status(); },
    on: (name, fn) => { (handlers[name] = handlers[name] || []).push(fn); setTimeout(() => name === 'sync' && fn({ online: true }), 300); },
  };
})();
