/* Software Auto Installer 21 — lõi giao diện: gọi backend, dựng DOM, hộp thoại, thông báo. */
'use strict';
window.SAI = window.SAI || {};
(function (S) {
  const T = window.__TAURI__;

  // ---------- backend ----------
  S.call = function (cmd, args) {
    if (!T || !T.core) return Promise.reject('Không có kết nối tới backend.');
    return T.core.invoke(cmd, args || {});
  };
  S.on = function (event, fn) {
    if (T && T.event) T.event.listen(event, (e) => fn(e.payload));
  };
  /** Gọi backend, báo lỗi bằng toast; trả undefined khi lỗi. */
  S.run = async function (cmd, args, okMessage) {
    try {
      const out = await S.call(cmd, args);
      if (okMessage) S.toast(typeof okMessage === 'function' ? okMessage(out) : okMessage);
      return out;
    } catch (e) {
      S.toast(String(e), 'error');
      return undefined;
    }
  };
  S.op = (op, args, okMessage) => S.run('winop', { op, args: args || {} }, okMessage);

  // ---------- DOM ----------
  /** h('div.class#id', {attrs, on:{click}}, ...children) */
  S.h = function (tag, attrs, ...kids) {
    const m = /^([a-z0-9-]+)?((?:[.#][\w-]+)*)$/i.exec(tag) || [];
    const el = document.createElement(m[1] || 'div');
    (m[2] || '').replace(/([.#])([\w-]+)/g, (_, t, v) => { if (t === '.') el.classList.add(v); else el.id = v; });
    if (attrs !== null && attrs !== undefined && (typeof attrs !== 'object' || attrs instanceof Node || Array.isArray(attrs))) { kids.unshift(attrs); attrs = null; }
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === 'on') for (const [ev, fn] of Object.entries(v)) el.addEventListener(ev, fn);
      else if (k === 'class') el.className += ' ' + v;
      else if (k === 'style' && typeof v === 'object') Object.assign(el.style, v);
      else if (k in el && typeof v !== 'string') el[k] = v;
      else el.setAttribute(k, v === true ? '' : v);
    }
    append(el, kids);
    return el;
  };
  function append(el, kids) {
    for (const k of kids) {
      if (k === null || k === undefined || k === false) continue;
      if (Array.isArray(k)) append(el, k);
      else el.appendChild(k instanceof Node ? k : document.createTextNode(String(k)));
    }
  }
  S.clear = (el) => { while (el.firstChild) el.removeChild(el.firstChild); return el; };
  S.mount = (el, ...kids) => { S.clear(el); append(el, kids); return el; };

  // ---------- định dạng ----------
  S.size = function (n) {
    n = Number(n) || 0;
    if (n >= 1099511627776) return (n / 1099511627776).toFixed(2) + ' TB';
    if (n >= 1073741824) return (n / 1073741824).toFixed(2) + ' GB';
    if (n >= 1048576) return (n / 1048576).toFixed(1) + ' MB';
    return Math.ceil(n / 1024) + ' KB';
  };
  S.time = function (iso) {
    if (!iso) return '—';
    const d = new Date(iso);
    if (isNaN(d)) return String(iso);
    const p = (x) => String(x).padStart(2, '0');
    return `${p(d.getDate())}/${p(d.getMonth() + 1)}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}`;
  };
  S.ago = function (iso) {
    if (!iso) return '—';
    const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000);
    if (isNaN(s)) return '—';
    if (s < 60) return 'vừa xong';
    if (s < 3600) return Math.floor(s / 60) + ' phút trước';
    if (s < 86400) return Math.floor(s / 3600) + ' giờ trước';
    return Math.floor(s / 86400) + ' ngày trước';
  };
  S.fold = (t) => String(t || '').toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/đ/g, 'd');
  S.debounce = function (fn, ms) { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; };

  // ---------- biểu tượng (SVG nét mảnh, tự vẽ) ----------
  const ICONS = {
    home: 'M3 10.5 12 3l9 7.5V21h-6v-6H9v6H3z',
    box: 'M3 7.5 12 3l9 4.5v9L12 21l-9-4.5zM3 7.5l9 4.5 9-4.5M12 12v9',
    chip: 'M7 7h10v10H7zM9.5 3v4M14.5 3v4M9.5 17v4M14.5 17v4M3 9.5h4M3 14.5h4M17 9.5h4M17 14.5h4',
    puzzle: 'M10 4a2 2 0 1 1 4 0v2h4v4h-2a2 2 0 1 0 0 4h2v4h-4v-2a2 2 0 1 0-4 0v2H6v-4h2a2 2 0 1 0 0-4H6V6h4z',
    list: 'M8 6h13M8 12h13M8 18h13M3.5 6h.01M3.5 12h.01M3.5 18h.01',
    printer: 'M6 9V3h12v6M6 17H4v-6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v6h-2M7 14h10v7H7z',
    globe: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z',
    shield: 'M12 3 4 6v6c0 4.5 3.4 8.2 8 9 4.6-.8 8-4.5 8-9V6z',
    browser: 'M3 5h18v14H3zM3 9h18M6.5 7h.01M9 7h.01',
    cpu: 'M4 5h16v11H4zM8 20h8M12 16v4',
    archive: 'M3 4h18v4H3zM5 8v12h14V8M10 12h4',
    clock: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3 2',
    gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z',
    plus: 'M12 5v14M5 12h14',
    play: 'M7 4.5v15L19.5 12z',
    stop: 'M6 6h12v12H6z',
    refresh: 'M20 11a8 8 0 0 0-14.6-4.5L4 8M4 4v4h4M4 13a8 8 0 0 0 14.6 4.5L20 16M20 20v-4h-4',
    download: 'M12 3v12M7 10l5 5 5-5M4 20h16',
    trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
    folder: 'M3 6h6l2 2h10v11H3z',
    search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
    x: 'M6 6l12 12M18 6 6 18',
    check: 'M5 12.5 10 17l9-10',
    edit: 'M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4',
    link: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
    tag: 'M3 3h8l10 10-8 8L3 11zM7.5 7.5h.01',
    record: 'M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z',
    up: 'M12 19V5M5 12l7-7 7 7',
    chevron: 'M9 6l6 6-6 6',
    moon: 'M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z',
    sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4',
    warn: 'M12 4 2.5 20h19zM12 10v4M12 17h.01',
    info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5M12 8h.01',
    layers: 'M12 3 3 8l9 5 9-5zM3 13l9 5 9-5',
    key: 'M15 3a6 6 0 0 0-5.6 8.2L3 17.6V21h3.4v-2h2v-2h2l1.4-1.4A6 6 0 1 0 15 3zM16.5 7.5h.01',
  };
  S.icon = function (name, size) {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', size || 18);
    svg.setAttribute('height', size || 18);
    svg.setAttribute('aria-hidden', 'true');
    svg.classList.add('ico');
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', ICONS[name] || ICONS.info);
    svg.appendChild(p);
    return svg;
  };

  // ---------- nút & điều khiển ----------
  /** btn('Nhãn', onClick, {kind:'primary|ghost|danger|quiet', icon, title, disabled}) */
  S.btn = function (label, onClick, o) {
    o = o || {};
    const b = S.h('button.btn', { type: 'button', title: o.title, disabled: !!o.disabled, class: o.kind ? 'btn-' + o.kind : '' },
      o.icon ? S.icon(o.icon, 16) : null, label ? S.h('span', label) : null);
    if (!label) b.classList.add('btn-icon');
    if (o.title && !label) b.setAttribute('aria-label', o.title);
    if (onClick) b.addEventListener('click', async (e) => {
      if (b.dataset.busy) return;
      b.dataset.busy = '1'; b.classList.add('is-busy');
      try { await onClick(e); } finally { delete b.dataset.busy; b.classList.remove('is-busy'); }
    });
    return b;
  };
  S.input = function (o) {
    o = o || {};
    const el = S.h(o.multiline ? 'textarea.field' : 'input.field', {
      type: o.multiline ? undefined : (o.type || 'text'), placeholder: o.placeholder || '', value: o.value ?? '',
      spellcheck: false, autocomplete: 'off', rows: o.rows, min: o.min, max: o.max,
    });
    if (o.multiline) el.value = o.value ?? '';
    if (o.onInput) el.addEventListener('input', () => o.onInput(el.value));
    if (o.onEnter) el.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !o.multiline) o.onEnter(el.value); });
    return el;
  };
  S.select = function (options, value, onChange) {
    const el = S.h('select.field');
    for (const op of options) {
      const [v, label] = Array.isArray(op) ? op : [op, op];
      el.appendChild(S.h('option', { value: v, selected: String(v) === String(value) }, label));
    }
    if (onChange) el.addEventListener('change', () => onChange(el.value));
    return el;
  };
  S.toggle = function (checked, onChange, label) {
    const input = S.h('input', { type: 'checkbox', checked: !!checked });
    if (onChange) input.addEventListener('change', () => onChange(input.checked));
    return S.h('label.switch', input, S.h('span.track', S.h('span.thumb')), label ? S.h('span.switch-label', label) : null);
  };
  S.check = function (checked, onChange, label) {
    const input = S.h('input', { type: 'checkbox', checked: !!checked });
    if (onChange) input.addEventListener('change', () => onChange(input.checked));
    return S.h('label.checkline', input, label ? S.h('span', label) : null);
  };
  S.field = (label, control, hint) => S.h('label.form-row', S.h('span.form-label', label), control, hint ? S.h('span.form-hint', hint) : null);
  /** Nhãn trạng thái. tone: ok | warn | bad | info | muted */
  S.badge = (text, tone) => S.h('span.badge', { class: 'tone-' + (tone || 'muted') }, text);
  S.empty = (title, text, action) => S.h('div.empty', S.h('div.empty-title', title), text ? S.h('p', text) : null, action || null);
  S.spinner = () => S.h('span.spin', { 'aria-label': 'Đang tải' });
  S.kv = (rows) => S.h('dl.kv', rows.filter(Boolean).map(([k, v]) => [S.h('dt', k), S.h('dd', v === '' || v === null || v === undefined ? '—' : v)]));

  /** Thanh tab: tabs = [[id, label, count?]] */
  S.tabs = function (tabs, active, onChange) {
    const bar = S.h('div.tabs', { role: 'tablist' });
    for (const [id, label, count] of tabs) {
      bar.appendChild(S.h('button.tab', { type: 'button', role: 'tab', 'aria-selected': String(id === active), class: id === active ? 'is-active' : '', on: { click: () => onChange(id) } },
        label, count !== undefined && count !== null ? S.h('span.tab-count', String(count)) : null));
    }
    return bar;
  };

  /** Phần đầu trang: tiêu đề, mô tả ngắn, các nút bên phải. */
  S.header = function (title, sub, actions) {
    return S.h('header.page-head', S.h('div.page-title', S.h('h1', title), sub ? S.h('p', { title: sub }, sub) : null),
      S.h('div.page-actions', actions || []));
  };
  S.panel = (title, body, actions, cls) => S.h('section.panel', { class: cls || '' },
    title ? S.h('div.panel-head', S.h('h2', title), S.h('div.panel-actions', actions || [])) : null,
    S.h('div.panel-body', body));

  // ---------- thông báo ----------
  S.toast = function (message, kind) {
    const box = document.getElementById('toasts');
    const t = S.h('div.toast', { class: kind === 'error' ? 'is-error' : kind === 'warn' ? 'is-warn' : '', role: kind === 'error' ? 'alert' : null },
      S.icon(kind === 'error' ? 'warn' : 'check', 16), S.h('div.toast-text', String(message)),
      S.btn('', () => close(), { icon: 'x', kind: 'quiet', title: 'Đóng' }));
    const close = () => { t.classList.add('is-out'); setTimeout(() => t.remove(), 180); };
    box.appendChild(t);
    while (box.children.length > 5) box.firstChild.remove();
    setTimeout(close, kind === 'error' ? 12000 : Math.min(9000, 3500 + String(message).length * 25));
  };

  // ---------- hộp thoại ----------
  /** Mở modal. Trả {el, close}. o: {title, body, footer, wide, onClose} */
  S.modal = function (o) {
    const layer = document.getElementById('layer');
    const prev = document.activeElement;
    // Khóa phần nền khi mở hộp thoại: Tab/Space không chạm được nút phía sau (vd. công tắc bảo mật).
    const app = document.getElementById('app');
    if (app) app.inert = true;
    const close = () => {
      wrap.remove(); document.removeEventListener('keydown', onKey);
      if (app && !layer.children.length) app.inert = false;
      if (o.onClose) o.onClose(); if (prev && prev.focus) prev.focus();
    };
    const onKey = (e) => { if (e.key === 'Escape' && wrap === layer.lastElementChild) close(); };
    const dialog = S.h('div.modal', { role: 'dialog', 'aria-modal': 'true', 'aria-label': o.title, class: o.wide ? 'is-wide' : '' },
      S.h('div.modal-head', S.h('h2', o.title), S.btn('', close, { icon: 'x', kind: 'quiet', title: 'Đóng' })),
      S.h('div.modal-body', o.body),
      o.footer ? S.h('div.modal-foot', o.footer) : null);
    const wrap = S.h('div.backdrop', { on: { mousedown: (e) => { if (e.target === wrap && !o.sticky) close(); } } }, dialog);
    layer.appendChild(wrap);
    document.addEventListener('keydown', onKey);
    setTimeout(() => { const f = dialog.querySelector('input,textarea,select,.btn-primary,.btn-danger') || dialog.querySelector('.modal-foot .btn, .modal-head .btn'); if (f) f.focus(); }, 30);
    return { el: dialog, close };
  };

  /** Xác nhận trước thao tác thay đổi Windows. Trả Promise<boolean>. */
  S.confirm = function (title, text, okLabel, danger) {
    return new Promise((resolve) => {
      let done = false;
      const finish = (v) => { if (!done) { done = true; resolve(v); m.close(); } };
      const m = S.modal({
        title, body: S.h('div.prose', String(text).split('\n').map((l) => l.trim() ? S.h('p', l) : null)),
        footer: [S.btn('Hủy', () => finish(false), { kind: 'ghost' }), S.btn(okLabel || 'Đồng ý', () => finish(true), { kind: danger ? 'danger' : 'primary' })],
        onClose: () => { if (!done) { done = true; resolve(false); } },
      });
    });
  };

  /** Hỏi một hoặc nhiều giá trị. fields = [{key,label,value,type,placeholder,hint,options}] → Promise<obj|null> */
  S.ask = function (title, fields, okLabel, note) {
    return new Promise((resolve) => {
      let done = false;
      const controls = {};
      const rows = fields.map((f) => {
        const c = f.options ? S.select(f.options, f.value) : S.input({ value: f.value, type: f.type, placeholder: f.placeholder, multiline: f.multiline, rows: f.rows });
        controls[f.key] = c;
        return S.field(f.label, c, f.hint);
      });
      const submit = () => {
        const out = {};
        for (const f of fields) out[f.key] = controls[f.key].value;
        done = true; resolve(out); m.close();
      };
      const body = S.h('form.form', { on: { submit: (e) => { e.preventDefault(); submit(); } } }, note ? S.h('p.form-note', note) : null, rows, S.h('button', { type: 'submit', hidden: true }));
      const m = S.modal({ title, body, footer: [S.btn('Hủy', () => m.close(), { kind: 'ghost' }), S.btn(okLabel || 'Lưu', submit, { kind: 'primary' })], onClose: () => { if (!done) resolve(null); } });
    });
  };

  /** Hiện văn bản dài (log, nhật ký). */
  S.showText = function (title, text) {
    S.modal({ title, wide: true, body: S.h('pre.log', text || '(trống)'), footer: [S.btn('Sao chép', () => navigator.clipboard.writeText(text || '').then(() => S.toast('Đã sao chép.'), () => S.toast('Không sao chép được vào clipboard.', 'error')), { kind: 'ghost', icon: 'layers' })] });
  };

  // ---------- trạng thái chung ----------
  S.state = { boot: null, settings: {}, page: 'dashboard', queue: { items: [], running: false }, job: null };
  const subs = {};
  S.sub = (name, fn) => { (subs[name] = subs[name] || []).push(fn); return () => { subs[name] = (subs[name] || []).filter((x) => x !== fn); }; };
  /** Đăng ký theo trang: tự hủy khi chuyển trang. */
  let pageSubs = [];
  S.psub = (name, fn) => { pageSubs.push(S.sub(name, fn)); };
  S.dropPageSubs = () => { pageSubs.forEach((off) => off()); pageSubs = []; };
  S.pub = (name, data) => { (subs[name] || []).forEach((fn) => { try { fn(data); } catch (e) { console.error(e); } }); };
  S.pages = {};
})(window.SAI);
