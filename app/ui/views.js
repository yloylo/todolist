// Extra board views: Desk (default), Orbit, House, Agenda and Focus.
// app.js passes in its state and helpers; this file only renders and handles drops.
window.TodoViews = function (ctx) {
  const { state, esc, tileParts, rowHtml, dueLabel, moveTo, api, toast, renderBoard, taskById, live, CHECK } = ctx;
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const hash = (s) => { let h = 2166136261; for (const c of String(s)) h = Math.imul(h ^ c.charCodeAt(0), 16777619); return (h >>> 0) / 4294967295; };
  const placeOf = (t, view) => (t.places || {})[view];
  const progressOf = (t) => (t.column === 'done' ? 100 : Math.max(t.progress || 0, t.column === 'doing' ? 15 : 0));
  const ROOM_COLORS = ['#C3B5FF', '#FFE27A', '#FFA8D9', '#9EEBC0', '#9FD8FF', '#FF9F8A', 'accent'];
  // 'accent' (and the old lime default) follow your accent color.
  const colorOf = (c) => (c === 'accent' || c === '#C6FF3D' || !/^#[0-9a-fA-F]{6}$/.test(c || '') ? 'var(--accent)' : c);
  const ringHtml = (t, c) => {
    const p = progressOf(t);
    return `<span class="pring" style="--p:${p};--c:${c}" title="${p}% done"><b>${p}</b></span>`;
  };

  // ---------------- Desk ----------------
  // Areas side by side: the pile (new), one or more work areas (doing) and a
  // slim out tray (done). Edit desk: rename, recolor, resize, add, delete.
  const DEFAULT_DESK = { zones: [
    { id: 'pile', name: '📥 The pile', w: 0.36, role: 'pile', color: '#C3B5FF' },
    { id: 'desk', name: '🖐️ On my desk', w: 0.53, role: 'work', color: '#FFE27A' },
    { id: 'tray', name: '📤 Done', w: 0.11, role: 'tray', color: '#C6FF3D' },
  ] };
  let editDesk = false;
  const ZONE_HINT = { pile: 'New things land here.', work: 'Slide right as you get further.' };
  // A saved desk can be broken (for example an area with no width, saved by
  // an older version). Repair it here so the desk always draws: valid roles
  // and colors, a real width for every area, and one Done tray at the end.
  const ROLE_W = { pile: 0.36, work: 0.53, tray: 0.11 };
  function cleanZones(raw) {
    if (!Array.isArray(raw)) return null;
    const seen = new Set();
    let zones = raw.filter((z) => z && typeof z === 'object').map((z, i) => {
      const role = ['pile', 'work', 'tray'].includes(z.role) ? z.role : 'work';
      let id = typeof z.id === 'string' && z.id ? z.id : role + i;
      if (seen.has(id)) id += '-' + i;
      seen.add(id);
      const w = Number(z.w);
      return {
        id, role,
        name: typeof z.name === 'string' && z.name.trim() ? z.name : (DEFAULT_DESK.zones.find((d) => d.role === role) || DEFAULT_DESK.zones[1]).name,
        w: Number.isFinite(w) && w > 0.01 ? Math.min(w, 5) : ROLE_W[role],
        color: z.color === 'accent' ? '#C6FF3D' : /^#[0-9a-fA-F]{6}$/.test(z.color || '') ? z.color : (DEFAULT_DESK.zones.find((d) => d.role === role) || {}).color || '#FFE27A',
      };
    });
    // One pile at most (first), one tray (last), and at least one work area.
    const pile = zones.find((z) => z.role === 'pile');
    const tray = zones.find((z) => z.role === 'tray') || { ...DEFAULT_DESK.zones[2] };
    const works = zones.filter((z) => z.role === 'work');
    if (!works.length) works.push({ ...DEFAULT_DESK.zones[1] });
    zones = [...(pile ? [pile] : []), ...works, tray];
    return zones;
  }
  let repairedFrom = null;
  function deskZones() {
    const l = state.layouts && state.layouts.desk;
    const zones = (l && cleanZones(l.zones)) || DEFAULT_DESK.zones;
    if (l && !editDesk) {
      const raw = JSON.stringify(l);
      const fixed = { ...l, zones: zones.map(({ id, name, w, role, color }) => ({ id, name, w: +(+w).toFixed(4), role, color })) };
      const broken = !Array.isArray(l.zones) || l.zones.length !== zones.length
        || l.zones.some((z, i) => !z || +z.w !== fixed.zones[i].w || z.color !== fixed.zones[i].color || z.role !== fixed.zones[i].role || z.id !== fixed.zones[i].id);
      if (broken && repairedFrom !== raw) {
        repairedFrom = raw;
        setTimeout(() => api.setLayout('desk', fixed).catch(() => {}), 0);
      }
    }
    const total = zones.reduce((n, z) => n + (+z.w || 0), 0) || 1;
    let x = 0;
    return zones.map((z) => { const w = (+z.w || 0) / total; const out = { ...z, x, w }; x += w; return out; });
  }
  const zoneAt = (zones, x) => zones.find((z) => x < z.x + z.w) || zones[zones.length - 1];
  // A saved spot is the note's left edge; look a little to its right so
  // rounding never drops it into the area before.
  const zoneOfSpot = (zones, p) => zoneAt(zones, p[0] + 0.01);
  const workSpan = (zones) => {
    const work = zones.filter((z) => z.role === 'work');
    return work.length ? [work[0].x, work[work.length - 1].x + work[work.length - 1].w] : [0, 1];
  };
  function deskSpot(t, i, z, zones) {
    const p = placeOf(t, 'desk');
    if (p && zoneOfSpot(zones, p).id === z.id) return p;
    // Auto layout: a loose grid in the area, a bit messy like a real desk.
    // Spacing comes from the real board size so notes do not overlap.
    const box = document.getElementById('columns');
    const W = Math.max(300, (box && box.clientWidth) || 900), H = Math.max(400, (box && box.clientHeight) || 700);
    const noteW = (W < 700 ? 118 : 146) / W, noteH = (W < 700 ? 100 : 118) / H;
    const per = Math.max(1, Math.floor((z.w - 0.01) / noteW));
    const w = z.w / per;
    const x = z.x + w * (i % per) + Math.max(0, w - noteW) * (0.3 + hash(t.id) * 0.4);
    return [Math.max(z.x, Math.min(x, z.x + z.w - noteW)), 0.1 + Math.floor(i / per) * noteH * 1.12 + hash(t.id + 'y') * 0.02];
  }
  function stickyHtml(t, at) {
    const p = tileParts(t);
    const rot = ((hash(t.id + 'r') * 6) - 3).toFixed(1);
    return `<article class="tile sticky free${p.size}" style="--c:${p.c};left:${(at[0] * 100).toFixed(2)}%;top:${(at[1] * 100).toFixed(2)}%;--rot:${rot}deg" data-id="${esc(t.id)}">
      <i class="tape" aria-hidden="true"></i>
      <div class="top"><span class="title">${esc(t.title)}</span>${p.more}${p.check}</div>
      ${p.sub ? `<span class="sub">${esc(p.sub)}</span>` : ''}
      <span class="strip" aria-label="${progressOf(t)}% done"><i style="width:${progressOf(t)}%"></i></span>
    </article>`;
  }
  const nameIn = (kind, id, name) => `<input class="name-in" data-name-for="${kind}:${esc(id)}" value="${esc(name)}" maxlength="40" aria-label="Name" enterkeyhint="done">`;
  const armBtn = (attr, id, label) => `<button type="button" class="rt" ${attr}="${esc(id)}" aria-label="${label}" title="${label}">×</button>`;
  function renderDesk() {
    const zones = deskZones();
    const items = live();
    const pileZ = zones.find((z) => z.role === 'pile');
    const works = zones.filter((z) => z.role === 'work');
    const done = items.filter((t) => t.column === 'done');
    const inZone = {}; // zone id -> tasks
    for (const t of items) {
      if (t.column === 'done') continue;
      let z;
      if (t.column === 'todo') z = pileZ || works[0];
      else {
        const p = placeOf(t, 'desk');
        const at = p && zoneOfSpot(zones, p);
        z = at && at.role === 'work' ? at : works[0] || pileZ;
      }
      if (z) (inZone[z.id] = inZone[z.id] || []).push(t);
    }
    const zoneHtml = zones.map((z, i) => {
      const style = `--c:${colorOf(z.color)};left:${z.x * 100}%;width:calc(${z.w * 100}% - ${i < zones.length - 1 ? 8 : 0}px)`;
      const tools = editDesk ? `<span class="room-tools"><button type="button" class="rt" data-zone-color="${esc(z.id)}" aria-label="Change color" style="background:${colorOf(z.color)}"></button>${z.role === 'work' && works.length > 1 ? armBtn('data-zone-delete', z.id, 'Delete area') : ''}</span>` : '';
      const name = editDesk ? nameIn('zone', z.id, z.name) : `<span class="zname" data-rename="zone:${esc(z.id)}" title="Double-click to rename">${esc(z.name)}</span>`;
      const split = editDesk && i < zones.length - 1 ? `<span class="zsplit" data-zsplit="${i}" style="left:calc(${(z.x + z.w) * 100}% - 8px)" aria-label="Drag to resize" title="Drag to resize"></span>` : '';
      if (z.role === 'tray') {
        return `<section class="zone tray" style="${style}" data-col="done" title="Drop here to finish">
          ${editDesk ? `<div class="zone-edit">${name}${tools}</div>` : ''}
          <h3 aria-hidden="true">${esc([...z.name][0] || '📤')}</h3><b class="tray-n">${done.length}</b><span class="tray-l">${esc(z.name.replace(/^\S+\s/, '') || 'done')}</span>
          <div class="tray-stack">${done.slice(-3).map((t, k) => `<i style="--i:${k}" title="${esc(t.title)}"></i>`).join('')}</div></section>${split}`;
      }
      const n = (inZone[z.id] || []).length;
      return `<section class="zone ${z.role === 'pile' ? 'pile' : 'deskz'}" style="${style}">
        <h3>${name} <span>${n}</span>${tools}</h3>${editDesk ? '' : `<p>${ZONE_HINT[z.role] || ''}</p>`}</section>${split}`;
    }).join('');
    const notes = editDesk ? '' : zones.filter((z) => z.role !== 'tray').map((z) => (inZone[z.id] || []).map((t, i) => stickyHtml(t, deskSpot(t, i, z, zones))).join('')).join('');
    return `<div class="freeboard desk-board${editDesk ? ' editing' : ''}" data-view="desk">${zoneHtml}${notes}</div>`;
  }
  function dropDesk(t, x, y, w) {
    const zones = deskZones();
    const cx = x + w / 2; // the area is decided by the middle of the note
    const z = zoneAt(zones, cx);
    if (z.role === 'tray') { place(t, 'desk', null, 100, 'done'); return; }
    if (z.role === 'pile') { place(t, 'desk', [Math.min(x, z.x + z.w - 0.02), y], 0, 'todo'); return; }
    const [a, b] = workSpan(zones);
    const progress = Math.round(clamp(5 + ((cx - a) / (b - a)) * 90, 5, 95));
    place(t, 'desk', [Math.max(x, z.x + 0.002), y], progress, 'doing');
  }
  function saveDesk(d) {
    d = { ...d, zones: cleanZones(d.zones) || DEFAULT_DESK.zones };
    state.layouts = Object.assign({}, state.layouts, { desk: d });
    renderBoard();
    api.setLayout('desk', d).catch((err) => toast('Could not save the desk: ' + err));
  }
  const copyDesk = () => ({ zones: deskZones().map(({ x, ...z }) => ({ ...z, w: +z.w.toFixed(4) })) });
  function focusName(key) {
    const el = document.querySelector(`[data-name-for="${CSS.escape(key)}"]`);
    if (el) { el.focus(); el.select(); }
  }
  function deskClick(b) {
    if ('editDesk' in b.dataset) { editDesk = !editDesk; renderBoard(); return true; }
    if ('addZone' in b.dataset) {
      const d = copyDesk();
      const id = 'z' + Date.now().toString(36);
      const tray = d.zones.findIndex((z) => z.role === 'tray');
      const at = tray < 0 ? d.zones.length : tray;
      // Make room: every area gives a little.
      d.zones.forEach((z) => { z.w *= 0.8; });
      d.zones.splice(at, 0, { id, name: '✨ New area', w: 0.2, role: 'work', color: ROOM_COLORS[d.zones.length % ROOM_COLORS.length] });
      saveDesk(d); focusName('zone:' + id); return true;
    }
    if ('resetDesk' in b.dataset) { if (arm(b, 'Sure?')) saveDesk(JSON.parse(JSON.stringify(DEFAULT_DESK))); return true; }
    if (b.dataset.zoneColor) {
      const d = copyDesk(); const z = d.zones.find((x) => x.id === b.dataset.zoneColor);
      if (z) { z.color = ROOM_COLORS[(ROOM_COLORS.indexOf(z.color) + 1) % ROOM_COLORS.length]; saveDesk(d); }
      return true;
    }
    if (b.dataset.zoneDelete) {
      if (!arm(b, 'Delete?')) return true;
      const d = copyDesk(); d.zones = d.zones.filter((x) => x.id !== b.dataset.zoneDelete); saveDesk(d);
      return true;
    }
    return false;
  }
  // Ask twice instead of a pop-up (the app window has no confirm dialog).
  function arm(b, label) {
    if (b.dataset.armed) return true;
    b.dataset.armed = '1'; b.dataset.was = b.textContent; b.textContent = label; b.classList.add('armed');
    setTimeout(() => { if (b.isConnected) { delete b.dataset.armed; b.textContent = b.dataset.was; b.classList.remove('armed'); } }, 3000);
    return false;
  }
  // Drag the bar between two areas to change their widths.
  function zonePointer(e) {
    const bar = e.target.closest('.zsplit');
    if (!bar || e.button !== 0) return false;
    const i = +bar.dataset.zsplit;
    const board = bar.parentElement.getBoundingClientRect();
    if (!(board.width > 0)) return true;
    const d = copyDesk();
    const [l, r] = [d.zones[i], d.zones[i + 1]];
    const start = { x: e.clientX, l: l.w, r: r.w };
    const els = [...bar.parentElement.querySelectorAll('.zone')];
    const move = (ev) => {
      const dx = (ev.clientX - start.x) / board.width;
      if (!Number.isFinite(dx)) return;
      const pair = start.l + start.r;
      l.w = Math.round(clamp(start.l + dx, 0.06, pair - 0.06) * 100) / 100; r.w = +(pair - l.w).toFixed(4);
      let x = 0; const total = d.zones.reduce((n, z) => n + z.w, 0);
      d.zones.forEach((z, k) => { const el = els[k]; if (el) { el.style.left = (x / total) * 100 + '%'; el.style.width = `calc(${(z.w / total) * 100}% - ${k < d.zones.length - 1 ? 8 : 0}px)`; } x += z.w; if (k === i) bar.style.left = `calc(${(x / total) * 100}% - 8px)`; });
    };
    const up = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); saveDesk(d); };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    e.preventDefault();
    return true;
  }

  // ---------------- Orbit ----------------
  // Done is the glowing core. Closer to the middle = further along.
  const R0 = 0.2, R1 = 0.92; // radius range for 95% … 0%
  function orbitAngle(t, i) {
    const p = placeOf(t, 'orbit');
    if (p) return p[0] * 360;
    const land = (t.tags || [])[0] || 'other';
    return hash(land) * 360 + (i % 5) * 9;
  }
  function renderOrbit() {
    const items = live();
    const open = items.filter((t) => t.column !== 'done');
    const done = items.length - open.length;
    const rings = [[1, 'Just ideas'], [0.66, 'On it'], [0.38, 'Almost']].map(([r, l]) =>
      `<div class="oring" style="--r:${r}"><span>${l}</span></div>`).join('');
    // Nudge nodes around their ring so pills do not cover each other.
    const taken = [];
    const nodes = open.map((t, i) => {
      const p = tileParts(t);
      const r = R0 + (1 - progressOf(t) / 100) * (R1 - R0);
      let deg = orbitAngle(t, i), x = 0, y = 0;
      for (let k = 0; k < 36; k++) {
        const a = (deg * Math.PI) / 180;
        x = clamp(50 + Math.cos(a) * r * 50, 10, 90); y = clamp(50 + Math.sin(a) * r * 50, 4, 96);
        if (!taken.some(([tx, ty]) => Math.abs(tx - x) < 26 && Math.abs(ty - y) < 6.5)) break;
        deg += 11;
      }
      taken.push([x, y]);
      return `<article class="tile orb free${p.size}" style="--c:${p.c};--x:${x.toFixed(2)}%;--y:${y.toFixed(2)}%" data-id="${esc(t.id)}">${ringHtml(t, p.c)}<span class="title">${esc(t.title)}</span></article>`;
    }).join('');
    return `<div class="freeboard orbit-board" data-view="orbit"><div class="orbit">${rings}
      <div class="core" data-col="done" title="Drop here to finish">${CHECK}<b>Done · ${done}</b></div>${nodes}</div></div>`;
  }
  function dropOrbit(t, el) {
    const o = document.querySelector('.orbit').getBoundingClientRect();
    const r = el.getBoundingClientRect();
    const dx = (r.left + r.width / 2 - (o.left + o.width / 2)) / (o.width / 2);
    const dy = (r.top + r.height / 2 - (o.top + o.height / 2)) / (o.height / 2);
    const dist = Math.hypot(dx, dy);
    if (dist < R0 * 0.9) { place(t, 'orbit', null, 100, 'done'); return; }
    const progress = Math.round(clamp((1 - (dist - R0) / (R1 - R0)) * 100, 0, 95));
    const angle = ((Math.atan2(dy, dx) * 180) / Math.PI + 360) % 360;
    place(t, 'orbit', [angle / 360, 0], progress, progress >= 5 ? 'doing' : 'todo');
  }

  // ---------------- House ----------------
  // Rooms are lands. You can move, resize, rename, recolor, add and delete
  // them (Edit rooms). The layout syncs like tasks do.
  const DEFAULT_HOUSE = { rooms: [
    { id: 'office', name: '💼 Office', x: 0, y: 0, w: 0.36, h: 0.5, color: '#C3B5FF' },
    { id: 'kitchen', name: '🍳 Kitchen', x: 0.36, y: 0, w: 0.32, h: 0.5, color: '#FFE27A' },
    { id: 'bedroom', name: '🛏️ Bedroom · ideas', x: 0, y: 0.5, w: 0.3, h: 0.5, color: '#FFA8D9', role: 'ideas' },
    { id: 'garage', name: '🔧 Garage', x: 0.3, y: 0.5, w: 0.38, h: 0.5, color: '#9EEBC0' },
    { id: 'hall', name: '🚪 Hallway · almost', x: 0.68, y: 0, w: 0.2, h: 1, color: '#FF9F8A', role: 'almost' },
    { id: 'door', name: '🌤️ Out the door', x: 0.88, y: 0.32, w: 0.12, h: 0.36, color: 'accent', role: 'door' },
  ] };
  let editRooms = false;
  const house = () => {
    const l = state.layouts && state.layouts.house;
    return l && Array.isArray(l.rooms) ? l : DEFAULT_HOUSE;
  };
  const roomAt = (x, y) => [...house().rooms].reverse().find((r) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);
  function roomFor(t) {
    const rooms = house().rooms.filter((r) => r.role !== 'door');
    if (t.column === 'doing' && (t.progress || 0) >= 80) return rooms.find((r) => r.role === 'almost') || rooms[0];
    const tag = ((t.tags || [])[0] || '').toLowerCase();
    const byTag = { work: 'office', errands: 'kitchen', food: 'kitchen', shopping: 'kitchen', home: 'garage', health: 'bedroom', personal: 'bedroom' }[tag];
    return rooms.find((r) => r.id === byTag) || rooms.find((r) => !r.role) || rooms[0];
  }
  function houseSpot(t, counts) {
    const p = placeOf(t, 'house');
    const inRoom = p && roomAt(p[0], p[1]);
    if (inRoom && inRoom.role !== 'door') return p;
    const r = roomFor(t);
    if (!r) return [0.5, 0.5];
    const i = (counts[r.id] = (counts[r.id] || 0) + 1) - 1;
    const rows = Math.max(1, Math.floor((r.h - 0.1) / 0.075));
    return [r.x + 0.02 + Math.floor(i / rows) * r.w * 0.5, r.y + 0.09 + (i % rows) * 0.075];
  }
  function renderHouse() {
    const h = house();
    const items = live();
    const open = items.filter((t) => t.column !== 'done');
    const done = items.length - open.length;
    const counts = {};
    const rooms = h.rooms.map((r) => `<section class="room${r.role === 'door' ? ' door' : ''}" style="--c:${colorOf(r.color)};left:${r.x * 100}%;top:${r.y * 100}%;width:${r.w * 100}%;height:${r.h * 100}%" data-room="${esc(r.id)}" ${r.role === 'door' ? 'data-col="done"' : ''}>
        <header class="room-head">${editRooms ? nameIn('room', r.id, r.name) : `<span class="room-name" data-rename="room:${esc(r.id)}" title="Double-click to rename">${esc(r.name)}</span>`}${r.role === 'door' ? `<span class="room-n">${done} done</span>` : ''}
        ${editRooms ? `<span class="room-tools"><button type="button" class="rt" data-room-color="${esc(r.id)}" aria-label="Change color" style="background:${colorOf(r.color)}"></button>${r.role === 'door' ? '' : armBtn('data-room-delete', r.id, 'Delete room')}</span>` : ''}</header>
        ${editRooms ? '<span class="room-size" aria-label="Resize room"></span>' : ''}
      </section>`).join('');
    const nodes = editRooms ? '' : open.map((t) => {
      const p = tileParts(t);
      const at = houseSpot(t, counts);
      return `<article class="tile hpill free${p.size}" style="--c:${p.c};left:${(at[0] * 100).toFixed(2)}%;top:${(at[1] * 100).toFixed(2)}%" data-id="${esc(t.id)}">${ringHtml(t, p.c)}<span class="title">${esc(t.title)}</span></article>`;
    }).join('');
    return `<div class="freeboard house-board${editRooms ? ' editing' : ''}" data-view="house">${rooms}${nodes}</div>`;
  }
  function dropHouse(t, x, y, w, h) {
    const cx = x + w / 2, cy = y + h / 2;
    const r = roomAt(cx, cy);
    if (!r) { renderBoard(); return; }
    if (r.role === 'door') { place(t, 'house', null, 100, 'done'); return; }
    if (r.role === 'almost') { place(t, 'house', [x, y], Math.max(80, t.progress || 0), 'doing'); return; }
    if (r.role === 'ideas') { place(t, 'house', [x, y], 0, 'todo'); return; }
    place(t, 'house', [x, y], null, t.column === 'done' ? 'todo' : t.column);
  }
  // Room editing.
  function saveHouse(h) {
    state.layouts = Object.assign({}, state.layouts, { house: h });
    renderBoard();
    api.setLayout('house', h).catch((err) => toast('Could not save rooms: ' + err));
  }
  const copyHouse = () => JSON.parse(JSON.stringify(house()));
  function houseClick(b) {
    if ('editRooms' in b.dataset) { editRooms = !editRooms; renderBoard(); return true; }
    if ('addRoom' in b.dataset) {
      const h = copyHouse();
      const id = 'r' + Date.now().toString(36);
      h.rooms.push({ id, name: '🛋️ New room', x: 0.3, y: 0.3, w: 0.3, h: 0.3, color: ROOM_COLORS[h.rooms.length % ROOM_COLORS.length] });
      saveHouse(h); focusName('room:' + id); return true;
    }
    if ('resetRooms' in b.dataset) { if (arm(b, 'Sure?')) saveHouse(JSON.parse(JSON.stringify(DEFAULT_HOUSE))); return true; }
    const h = copyHouse();
    const find = (id) => h.rooms.find((r) => r.id === id);
    if (b.dataset.roomColor) {
      const r = find(b.dataset.roomColor);
      if (r) { r.color = ROOM_COLORS[(ROOM_COLORS.indexOf(r.color) + 1) % ROOM_COLORS.length]; saveHouse(h); }
      return true;
    }
    if (b.dataset.roomDelete) {
      if (!arm(b, 'Delete?')) return true;
      h.rooms = h.rooms.filter((x) => x.id !== b.dataset.roomDelete); saveHouse(h);
      return true;
    }
    return false;
  }
  // Move (by the name bar) or resize (by the corner) a room while editing.
  function roomPointer(e) {
    if (editDesk && zonePointer(e)) return true;
    if (!editRooms || e.button !== 0) return false;
    const head = e.target.closest('.room-head');
    const size = e.target.closest('.room-size');
    if ((!head && !size) || e.target.closest('button, input')) return false;
    const el = e.target.closest('.room');
    const board = el.parentElement.getBoundingClientRect();
    const h = copyHouse();
    const r = h.rooms.find((x) => x.id === el.dataset.room);
    const start = { x: e.clientX, y: e.clientY, r: { ...r } };
    const snap = (v) => Math.round(v * 100) / 100;
    const move = (ev) => {
      const dx = (ev.clientX - start.x) / board.width, dy = (ev.clientY - start.y) / board.height;
      if (head) { r.x = snap(clamp(start.r.x + dx, 0, 1 - r.w)); r.y = snap(clamp(start.r.y + dy, 0, 1 - r.h)); }
      else { r.w = snap(clamp(start.r.w + dx, 0.08, 1 - r.x)); r.h = snap(clamp(start.r.h + dy, 0.1, 1 - r.y)); }
      Object.assign(el.style, { left: r.x * 100 + '%', top: r.y * 100 + '%', width: r.w * 100 + '%', height: r.h * 100 + '%' });
    };
    const up = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); saveHouse(h); };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    e.preventDefault();
    return true;
  }

  // ---------------- Agenda ----------------
  function renderAgenda() {
    const today = new Date(); today.setHours(0, 0, 0, 0);
    const dayDiff = (t) => {
      if (!t.due || !t.due.date) return null;
      const [y, m, d] = t.due.date.split('-').map(Number);
      return Math.round((new Date(y, m - 1, d) - today) / 864e5);
    };
    const open = live().filter((t) => t.column !== 'done');
    const sorted = open.slice().sort((a, b) => (dayDiff(a) ?? 1e9) - (dayDiff(b) ?? 1e9) || String(a.due?.time || '').localeCompare(String(b.due?.time || '')));
    const groups = [
      ['Overdue', (d) => d != null && d < 0, '#FF9F8A'],
      ['Today', (d) => d === 0],
      ['Tomorrow', (d) => d === 1],
      ['This week', (d) => d > 1 && d < 7],
      ['Later', (d) => d >= 7],
      ['No date', (d) => d == null, '#8A8A8A'],
    ];
    const strip = [...Array(7)].map((_, i) => {
      const day = new Date(today); day.setDate(day.getDate() + i);
      const dots = open.filter((t) => dayDiff(t) === i).slice(0, 3).map((t) => `<i style="background:${tileParts(t).c}"></i>`).join('');
      return `<div class="wday${i === 0 ? ' today' : ''}"><span>${day.toLocaleDateString(undefined, { weekday: 'short' })}</span><b>${day.getDate()}</b><em>${dots}</em></div>`;
    }).join('');
    const body = groups.map(([label, test, color]) => {
      const list = sorted.filter((t) => test(dayDiff(t)));
      if (!list.length) return '';
      return `<section class="list-sec"><h3 ${color ? `style="color:${color}"` : ''}>${label} · ${list.length}</h3><div class="rows">${list.map((t) => `<div class="arow"><span class="atime">${esc(t.due && t.due.time ? t.due.time.slice(0, 5) : t.due ? dueLabel({ date: t.due.date }) : '')}</span>${rowHtml(t)}</div>`).join('')}</div></section>`;
    }).join('');
    return `<div class="list nodrag"><div class="week">${strip}</div>${body || '<p class="hint">Nothing planned. Try "clean the car on monday".</p>'}<p class="muted small-note">Tip: say a day or time in your message, like "call mom friday 5pm", and it shows up here.</p></div>`;
  }

  // ---------------- Focus ----------------
  // One task at a time. "Not now" skips it for this session.
  const skipped = new Set();
  let timer = null;
  function focusQueue() {
    const prio = { high: 0, medium: 1, low: 2 };
    const due = (t) => (t.due && t.due.date ? t.due.date + (t.due.time || '') : '9999');
    return live().filter((t) => t.column !== 'done')
      .sort((a, b) => (a.column === 'doing' ? 0 : 1) - (b.column === 'doing' ? 0 : 1) || due(a).localeCompare(due(b)) || prio[a.priority] - prio[b.priority]);
  }
  function renderFocus() {
    let q = focusQueue().filter((t) => !skipped.has(t.id));
    if (!q.length && skipped.size) { skipped.clear(); q = focusQueue(); }
    const t = q[0];
    if (!t) return '<div class="focus nodrag"><p class="hint wide">All clear. Nothing to focus on. 🎉</p></div>';
    const p = tileParts(t);
    const left = Math.max(0, timer ? Math.round((timer.end - Date.now()) / 1000) : 25 * 60);
    const mm = String(Math.floor(left / 60)).padStart(2, '0') + ':' + String(left % 60).padStart(2, '0');
    const src = t.source_event && state.messages.find((m) => m.id === t.source_event);
    const dots = q.slice(0, 6).map((_, i) => `<i class="${i === 0 ? 'on' : ''}"></i>`).join('');
    return `<div class="focus nodrag">
      <div class="focus-top"><span class="muted">Up next · 1 of ${q.length}</span><span class="fdots">${dots}</span></div>
      <article class="focus-card" style="--c:${p.c}" data-id="${esc(t.id)}">
        <div class="meta"><span class="chip">${p.prio}</span>${p.sub ? `<span class="sub">${esc(p.sub)}</span>` : ''}${t.column === 'doing' ? '<span class="sub">· Doing</span>' : ''}</div>
        <h2>${esc(t.title)}</h2>
        ${src ? `<p class="from">From your message: "${esc(src.body)}"</p>` : ''}
        <div class="timer"><span class="tring" style="--p:${timer ? (1 - left / (25 * 60)) * 100 : 0};--c:${p.c}"><b id="focus-time">${mm}</b></span>
          <button type="button" class="mini" data-timer>${timer ? 'Stop timer' : 'Start 25 min timer'}</button></div>
      </article>
      <div class="focus-acts">
        <button type="button" class="ghostbtn" data-skip="${esc(t.id)}">Not now</button>
        ${t.column === 'todo' ? `<button type="button" class="ghostbtn" data-start="${esc(t.id)}">Start it</button>` : ''}
        <button type="button" class="primary focus-done" data-done="${esc(t.id)}">${CHECK}Done</button>
      </div></div>`;
  }
  function focusClick(b) {
    if (b.dataset.skip) { skipped.add(b.dataset.skip); renderBoard(); return true; }
    if (b.dataset.start) { moveTo(b.dataset.start, 'doing'); return true; }
    if ('timer' in b.dataset) {
      if (timer) { clearInterval(timer.iv); timer = null; }
      else {
        timer = { end: Date.now() + 25 * 60 * 1000 };
        timer.iv = setInterval(() => {
          const left = Math.round((timer.end - Date.now()) / 1000);
          const el = document.getElementById('focus-time');
          if (left <= 0) { clearInterval(timer.iv); timer = null; toast('Focus time is up. Nice work!'); renderBoard(); return; }
          if (el) el.textContent = String(Math.floor(left / 60)).padStart(2, '0') + ':' + String(left % 60).padStart(2, '0');
        }, 1000);
      }
      renderBoard();
      return true;
    }
    return false;
  }

  // ---------------- Shared ----------------
  /** Saves where an item was dropped, how far along it is, and its column. */
  function place(t, view, at, progress, column) {
    if (at) t.places = Object.assign({}, t.places, { [view]: at.map((v) => +clamp(v, 0, 1).toFixed(4)) });
    if (progress != null) t.progress = progress;
    const was = t.column;
    if (column) t.column = column;
    renderBoard();
    api.placeTask(t.id, at ? view : null, at ? t.places[view] : null, progress, column && column !== was ? column : null)
      .catch((err) => toast('Could not move: ' + err));
  }
  /** Called by the drag code when a free card is dropped. */
  function dropFree(view, el) {
    const t = taskById(el.dataset.id);
    const board = el.closest('.freeboard');
    if (!t || !board) return;
    const b = board.getBoundingClientRect(), r = el.getBoundingClientRect();
    const x = clamp((r.left - b.left) / b.width, 0, 1), y = clamp((r.top - b.top) / b.height, 0, 0.97);
    const w = r.width / b.width, h = r.height / b.height;
    if (view === 'desk') dropDesk(t, x, y, w);
    else if (view === 'orbit') dropOrbit(t, el);
    else if (view === 'house') dropHouse(t, x, y, w, h);
  }

  // Buttons for the board header (next to Archive), so they take no row.
  const PEN = '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13 7l4 4"/></svg>';
  function tools(view) {
    if (view === 'desk') {
      return editDesk
        ? '<button type="button" class="mini on" data-edit-desk title="Type to rename. Drag the bars between areas to resize.">Done</button><button type="button" class="mini" data-add-zone>+ Area</button><button type="button" class="mini" data-reset-desk>Reset</button>'
        : `<button type="button" class="icon-btn small" data-edit-desk aria-label="Edit desk" title="Edit desk: rename, resize, add areas">${PEN}</button>`;
    }
    if (view === 'house') {
      return editRooms
        ? '<button type="button" class="mini on" data-edit-rooms title="Type to rename. Drag a room by its top bar. Drag the corner to resize.">Done</button><button type="button" class="mini" data-add-room>+ Room</button><button type="button" class="mini" data-reset-rooms>Reset</button>'
        : `<button type="button" class="icon-btn small" data-edit-rooms aria-label="Edit rooms" title="Edit rooms: rename, resize, add rooms">${PEN}</button>`;
    }
    return '';
  }

  const renderers = { desk: renderDesk, orbit: renderOrbit, house: renderHouse, agenda: renderAgenda, focus: renderFocus };
  return {
    has: (v) => v in renderers,
    tools,
    render: (v) => renderers[v](),
    dropFree,
    click: (b) => deskClick(b) || houseClick(b) || focusClick(b),
    roomPointer,
    // A name box was changed (Edit desk / Edit rooms).
    rename(input) {
      const [kind, id] = (input.dataset.nameFor || '').split(':');
      const name = input.value.trim().slice(0, 40);
      if (!name) { input.value = input.defaultValue; return; }
      if (kind === 'zone') { const d = copyDesk(); const z = d.zones.find((x) => x.id === id); if (z && z.name !== name) { z.name = name; saveDesk(d); } }
      if (kind === 'room') { const h = copyHouse(); const r = h.rooms.find((x) => x.id === id); if (r && r.name !== name) { r.name = name; saveHouse(h); } }
    },
    // Double-click a name outside edit mode: open edit mode on that name.
    startRename(key) {
      if (key.startsWith('zone:')) editDesk = true; else editRooms = true;
      renderBoard(); focusName(key);
    },
  };
};
