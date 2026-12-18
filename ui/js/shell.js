/* Khung app: thanh điều hướng, chuyển trang, dải hàng đợi cài đặt, sự kiện từ backend, khởi động. */
'use strict';
(function (S) {
  const h = S.h;
  const NAV = [
    ['Triển khai', [
      ['dashboard', 'Tổng quan', 'home'],
      ['software', 'Phần mềm', 'box'],
      ['driver', 'Driver', 'chip'],
      ['addin', 'Add-in', 'puzzle'],
      ['installed', 'Đã cài trên máy', 'list'],
    ]],
    ['Máy & mạng', [
      ['printers', 'Máy in', 'printer'],
      ['network', 'Mạng', 'globe'],
      ['security', 'Bảo mật', 'shield'],
      ['browsers', 'Trình duyệt', 'browser'],
      ['system', 'Hệ thống', 'cpu'],
    ]],
    ['Kho', [
      ['storage', 'Kho dữ liệu', 'archive'],
      ['history', 'Lịch sử', 'clock'],
      ['settings', 'Cài đặt', 'gear'],
    ]],
  ];
  let current = null;

  // ---------- giao diện sáng / tối ----------
  S.applyTheme = function (theme) {
    const t = theme || S.state.settings.Theme || 'system';
    const dark = t === 'dark' || (t === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  };
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => S.applyTheme());

  // ---------- điều hướng ----------
  function renderSide() {
    const side = document.getElementById('side');
    const b = S.state.boot || {};
    const counts = b.counts || {};
    const countOf = { software: counts.software, driver: counts.driver, addin: counts.addin };
    S.mount(side,
      h('div.brand', h('img', { src: 'icon.png', alt: '', width: 30, height: 30, on: { error: (e) => e.target.remove() } }),
        h('div', h('div.brand-name', 'Software Auto Installer'), h('div.brand-ver', 'Phiên bản ' + (b.version || '21')))),
      h('nav.nav', { 'aria-label': 'Trang' }, NAV.map(([group, items]) => h('div.nav-group',
        h('div.nav-title', group),
        items.map(([id, label, icon]) => h('a.nav-item', { href: '#' + id, title: label, 'aria-label': label, class: id === current ? 'is-active' : '', 'aria-current': id === current ? 'page' : null },
          S.icon(icon, 18), h('span', label), countOf[id] ? h('span.nav-count', String(countOf[id])) : null))))),
      h('div.side-foot',
        h('div.machine', h('span.machine-dot'), h('span', b.computer || 'Máy này'), h('span.machine-user', b.user || '')),
        h('button.lang-btn', { type: 'button', title: 'Chuyển ngôn ngữ Việt / English', 'aria-label': 'Chuyển ngôn ngữ Việt / English', on: { click: () => S.toggleLang() } },
          S.icon('globe', 16), h('span', S.lang() === 'en' ? 'EN' : 'VI')),
        h('button.theme-btn', { type: 'button', title: 'Đổi giao diện sáng / tối', on: { click: cycleTheme } },
          S.icon(document.documentElement.dataset.theme === 'dark' ? 'sun' : 'moon', 16))));
  }
  async function cycleTheme() {
    const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    S.applyTheme(next);
    const out = await S.run('settings_save', { patch: { Theme: next } });
    if (out) S.state.settings = out;
    renderSide();
  }

  S.renderSide = renderSide;
  /** "Cập nhật tất cả": báo rõ nếu đang chạy thay vì im lặng. */
  S.startAutoUpdate = function () {
    const a = S.state.auto;
    if (a && (a.phase === 1 || a.phase === 3)) { S.toast('Đang kiểm tra / cập nhật, theo dõi ở dải cuối màn hình.'); return; }
    if (a && a.phase === 2 && a.plan && a.plan.length) { S.showAutoPlan(a); return; }
    S.call('updates_auto_start', { startup: false }).catch((e) => S.toast(String(e), 'error'));
  };

  S.go = function (id) {
    if (!S.pages[id]) id = 'dashboard';
    S.dropPageSubs();
    current = id;
    S.state.page = id;
    if (location.hash !== '#' + id) history.replaceState(null, '', '#' + id);
    renderSide();
    const page = document.getElementById('page');
    S.clear(page);
    page.scrollTop = 0;
    const view = h('div.view');
    page.appendChild(view);
    try { S.pages[id].render(view); } catch (e) { console.error(e); S.mount(view, S.empty('Không mở được trang', String(e))); }
  };
  window.addEventListener('hashchange', () => { const id = location.hash.slice(1); if (id && id !== current) S.go(id); });
  S.refreshCounts = async function () {
    const b = await S.call('boot').catch(() => null);
    if (b) { S.state.boot = b; S.state.settings = b.settings || {}; renderSide(); }
  };

  // ---------- dải hàng đợi ----------
  let dockOpen = false;
  let dockShape = '';
  const STATUS = { Pending: ['Chờ', 'muted'], Running: ['Đang cài', 'info'], Done: ['Xong', 'ok'], Failed: ['Lỗi', 'bad'], Cancelled: ['Đã hủy', 'warn'], Skipped: ['Bỏ qua', 'muted'] };
  const railWidth = (i) => (i.status === 'Running' ? Math.max(4, i.percent || 0) : ['Done', 'Failed', 'Cancelled', 'Skipped'].includes(i.status) ? 100 : 0) + '%';
  const itemDetail = (i) => (i.status === 'Running' ? `${i.stage || 'Đang chạy'} · ${Math.round(i.percent || 0)}%` : (i.message || ''));
  const jobPct = (job) => (job.progress !== null && job.progress !== undefined ? Math.round(job.progress * 100) + '%' : '');
  function renderDock() {
    const dock = document.getElementById('dock');
    const q = S.state.queue || { items: [] };
    const job = S.state.job;
    const au = S.state.auto;
    const autoBusy = !!au && (au.phase === 1 || au.phase === 3);
    if (!q.items.length && !(job && job.active) && !autoBusy) { dock.hidden = true; dockShape = ''; document.body.classList.remove('has-dock'); return; }
    dock.hidden = false;
    document.body.classList.add('has-dock');
    const running = q.items.find((i) => i.status === 'Running');
    const done = q.items.filter((i) => !['Pending', 'Running'].includes(i.status)).length;
    const failed = q.items.filter((i) => i.status === 'Failed').length;
    const reboot = q.items.some((i) => i.reboot);
    const summary = q.items.length ? (q.running
      ? `Đang cài ${done + 1}/${q.items.length}` + (running ? ` · ${running.name}` + (running.stage ? ` — ${running.stage}` : '') : '')
      : `Đã xong ${done}/${q.items.length}` + (failed ? ` · ${failed} lỗi` : '') + (reboot ? ' · cần khởi động lại Windows' : '')) : '';
    // Sự kiện tiến độ đến nhiều lần mỗi giây: nếu bố cục không đổi thì chỉ sửa chữ / độ rộng thanh,
    // không thay nút (dựng lại nút giữa lúc nhấn chuột làm cú bấm "Hủy" / "Dừng" bị mất).
    const shape = JSON.stringify([q.items.map((i) => i.status + (i.reboot ? 'r' : '')), q.running, dockOpen, !!(job && job.active), job && job.title,
      autoBusy && [au.phase, au.index, au.total, au.current]]);
    if (shape === dockShape && dock.firstChild) {
      const sum = dock.querySelector('.dock-summary'); if (sum) sum.textContent = summary;
      dock.querySelectorAll('.rail-fill').forEach((el, n) => { if (q.items[n]) el.style.width = railWidth(q.items[n]); });
      dock.querySelectorAll('.dock-list .dock-detail').forEach((el, n) => { if (q.items[n]) el.textContent = itemDetail(q.items[n]); });
      if (job && job.active) {
        const msg = dock.querySelector('.dock-job-msg[data-job]'); if (msg) msg.textContent = job.message || '';
        const pct = dock.querySelector('.dock-pct'); if (pct) pct.textContent = jobPct(job);
      }
      return;
    }
    dockShape = shape;
    const rail = h('div.rail', { 'aria-hidden': 'true' }, q.items.map((i) => h('span.rail-seg', { class: 'st-' + i.status, title: i.name + ' · ' + (STATUS[i.status] || [''])[0] },
      h('span.rail-fill', { style: { width: railWidth(i) } }))));
    S.mount(dock,
      autoBusy ? h('div.dock-job', S.spinner(), h('strong', 'Cập nhật phần mềm'),
        h('span.dock-job-msg', au.phase === 1 ? 'Đang hỏi nguồn chính thức xem có bản mới không…' : `Mục ${au.index}/${au.total} · đang tải và cài ${au.current || ''}`)) : null,
      autoBusy && au.phase === 3 && au.plan && au.plan.length ? h('ol.dock-upd', au.plan.map((t, i) => {
        const n = i + 1;
        const failedItem = (au.failed || []).some((f) => f.startsWith(t.name + ':'));
        const state = n < au.index ? (failedItem ? ['Lỗi', 'bad'] : ['Xong', 'ok']) : n === au.index ? ['Đang làm', 'info'] : ['Chờ', 'muted'];
        return h('li.dock-upd-item', { class: n === au.index ? 'is-now' : '' },
          h('span.dock-name', `${t.name} → ${t.latest}`), S.badge(state[0], state[1]),
          n === au.index ? S.progressBlock(t.key, null) : h('span.dock-detail', ''));
      })) : null,
      job && job.active ? h('div.dock-job', S.spinner(), h('strong', job.title || 'Đang xử lý'), h('span.dock-job-msg', { 'data-job': '1' }, job.message || ''),
        h('span.dock-pct', jobPct(job)),
        S.btn('Hủy', () => { S.call('job_cancel'); S.toast('Đang hủy tác vụ, nguồn được giữ nguyên.'); }, { kind: 'ghost' })) : null,
      q.items.length ? h('div.dock-bar',
        h('button.dock-toggle', { type: 'button', 'aria-expanded': String(dockOpen), on: { click: () => { dockOpen = !dockOpen; renderDock(); } } },
          S.icon('chevron', 16), h('span.dock-label', 'Hàng đợi cài đặt')),
        h('div.dock-summary', summary), rail,
        h('div.dock-actions', q.running
          ? S.btn('Dừng', async () => { if (await S.confirm('Dừng hàng đợi', 'Các mục chưa cài sẽ được bỏ qua. Bộ cài đang chạy không bị tắt cưỡng bức, hãy kiểm tra cửa sổ của nó.', 'Dừng hàng đợi', true)) S.call('queue_cancel'); }, { kind: 'ghost', icon: 'stop' })
          : S.btn('Xóa danh sách', async () => { const out = await S.run('queue_clear'); if (out) { S.state.queue = out; renderDock(); } }, { kind: 'ghost' }))) : null,
      dockOpen && q.items.length ? h('ol.dock-list', q.items.map((i) => {
        const [label, tone] = STATUS[i.status] || [i.status, 'muted'];
        return h('li.dock-item', { class: 'st-' + i.status },
          h('span.dock-name', i.name), S.badge(label, tone),
          h('span.dock-detail', itemDetail(i)),
          i.reboot ? S.badge('Cần khởi động lại', 'warn') : null);
      })) : null);
  }
  S.renderDock = renderDock;

  // ---------- cập nhật tất cả (kế hoạch → xác nhận → chạy) ----------
  let planShown = false;
  S.showAutoPlan = function (a) {
    if (planShown || !a || a.phase !== 2 || !a.plan || !a.plan.length) return;
    planShown = true;
    const chosen = new Set(a.plan.map((t) => t.key));
    const rows = a.plan.map((t) => h('label.plan-row',
      h('input', { type: 'checkbox', checked: true, on: { change: (e) => e.target.checked ? chosen.add(t.key) : chosen.delete(t.key) } }),
      h('span.plan-name', t.name),
      h('span.plan-ver', (t.from || '?') + ' → ' + t.latest),
      h('span.plan-what', [t.wu ? 'cài qua Windows Update' : t.install ? 'cài lên máy' : null, t.replaceLibrary ? 'thay bộ cài thư viện' : null].filter(Boolean).join(' + ')),
      t.note ? h('span.plan-note.sub', { title: t.note }, t.note) : null));
    const m = S.modal({
      title: `Có ${a.plan.length} bản cập nhật`, wide: true, sticky: true,
      body: [h('p.form-note', 'Các mục được làm lần lượt: tải từ nguồn chính thức, kiểm tra chữ ký số / SHA256, cài im lặng (chỉ app đã có trên máy), thay bộ cài trong thư viện (bản cũ vào Thùng rác). Đóng các app sắp được cập nhật trước khi bắt đầu.'), h('div.plan', rows)],
      footer: [S.btn('Để sau', () => m.close(), { kind: 'ghost' }),
        S.btn('Cập nhật các mục đã chọn', async () => { const ok = await S.run('updates_auto_run', { keys: [...chosen] }); if (ok !== undefined) { planShown = 'running'; m.close(); } }, { kind: 'primary', icon: 'download' })],
      onClose: () => {
        if (planShown !== 'running') {
          // Backend xóa kế hoạch nhưng không phát sự kiện: tự đưa trạng thái về rảnh để Tổng quan không còn báo "đang chờ xác nhận".
          S.call('updates_auto_cancel').catch(() => {});
          S.state.auto = Object.assign({}, S.state.auto, { phase: 0, plan: [] });
          S.pub('autoupdate', S.state.auto);
          renderDock();
        }
        planShown = false;
      },
    });
  };
  function onAuto(a) {
    S.state.auto = a;
    S.pub('autoupdate', a);
    renderDock();
    if (a.phase === 2) S.showAutoPlan(a);
    if (a.phase === 1 && !a.startup) S.toast('Đang kiểm tra bản mới của phần mềm và driver…');
    if (a.phase === 0 && !a.startup && (!a.plan || !a.plan.length)) {
      if (a.notes && a.notes.length) S.toast(a.notes.join('; ') + '. Chưa thể kết luận mọi thứ đã mới nhất, hãy kiểm tra mạng rồi thử lại.', 'warn');
      else S.toast('Mọi phần mềm và driver đã là bản mới nhất.');
    }
    if (a.phase === 4) {
      planShown = false;
      renderDock();
      let msg = `Cập nhật xong ${a.done.length} mục.`;
      if (a.failed.length) msg += ` Lỗi ${a.failed.length} mục: ${a.failed.join('; ')}`;
      if (a.notes.length) msg += ` Lưu ý: ${a.notes.join('; ')}`;
      S.toast(msg, a.failed.length ? 'error' : null);
    }
  }

  // ---------- khởi động ----------
  async function start() {
    S.on('toast', (p) => S.toast(p.message, p.error ? 'error' : null));
    S.on('queue', (q) => { S.state.queue = q; renderDock(); S.pub('queue', q); });
    S.on('job', (j) => { S.state.job = j; renderDock(); });
    S.on('installed', (p) => S.pub('installed', p));
    S.on('library', () => { S.pub('library'); S.refreshCounts(); });
    S.on('updates', (p) => S.pub('updates', p));
    S.on('autoupdate', onAuto);
    S.on('updprogress', (p) => S.onUpdProgress(p));
    S.on('recording', (p) => S.pub('recording', p));
    S.on('tauri://drag-drop', (p) => {
      const paths = (p && p.paths) || [];
      if (!['software', 'driver', 'addin'].includes(S.state.page)) {
        if (paths.length) S.toast('Mở trang Phần mềm, Driver hoặc Add-in rồi kéo thả để thêm vào thư viện.', 'warn');
        return;
      }
      S.pub('drop', paths);
    });

    try {
      const b = await S.call('boot');
      S.state.boot = b;
      S.state.settings = b.settings || {};
    } catch (e) {
      S.state.boot = { counts: {} };
      S.toast('Không kết nối được backend: ' + e, 'error');
    }
    S.applyTheme();
    S.state.queue = await S.call('queue_state').catch(() => ({ items: [] }));
    // Nạp lại giữa chừng (WebView reload) vẫn thấy tiến độ "Cập nhật tất cả" đang chạy.
    S.state.auto = await S.call('updates_auto_state').catch(() => null);
    renderDock();
    S.go((location.hash || '#dashboard').slice(1));
    if (S.state.settings.AutoUpdateOnStart !== false) setTimeout(() => S.call('updates_auto_start', { startup: true }).catch(() => {}), 8000);
  }
  S.applyTheme();
  document.addEventListener('DOMContentLoaded', start);
})(window.SAI);
