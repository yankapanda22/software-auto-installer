/* Cập nhật: danh sách app miễn phí (tab "Cập nhật" của Phần mềm) và driver phần cứng (trang Driver). */
'use strict';
(function (S) {
  const h = S.h;
  const TONE = ['muted', 'ok', 'bad', 'warn', 'info'];

  // ---------- tiến độ từng mục (tải / copy vào thư viện / cài) ----------
  /** Tiến độ mới nhất theo key; cập nhật bởi sự kiện "updprogress" và hạt giống từ danh sách. */
  S.updProg = {};
  const fmtSize = (b) => (b >= 1073741824 ? (b / 1073741824).toFixed(2) + ' GB' : (b / 1048576).toFixed(b >= 10485760 ? 0 : 1) + ' MB').replace('.', ',');
  const fmtSpeed = (b) => (b / 1048576).toFixed(b >= 10485760 ? 0 : 1).replace('.', ',') + ' MB/s';
  const fmtEta = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  /** Văn bản mô tả: dòng chính + dòng phụ (dung lượng). Không bịa số khi chưa biết %. */
  S.progressText = function (p) {
    if (!p) return ['Đang chuẩn bị…', ''];
    const pct = p.percent === null || p.percent === undefined ? null : Math.floor(p.percent);
    const speed = p.speed > 0 ? ' · ' + fmtSpeed(p.speed) : '';
    switch (p.stage) {
      case 'download': return [`Đang tải${pct === null ? '' : ' ' + pct + '%'}${speed}${p.eta ? ' · còn ' + fmtEta(p.eta) : ''}`, p.total ? `${fmtSize(p.bytes)} / ${fmtSize(p.total)}` : fmtSize(p.bytes)];
      case 'copy': return [`Đang copy vào thư viện${pct === null ? '' : ' ' + pct + '%'}${speed}${p.eta ? ' · còn ' + fmtEta(p.eta) : ''}`, p.total ? `${fmtSize(p.bytes)} / ${fmtSize(p.total)}` : ''];
      case 'verify': return ['Đang kiểm tra file…', ''];
      case 'extract': return ['Đang giải nén…', ''];
      case 'install': return ['Đang cài…', ''];
      default: return ['Đang xử lý…', ''];
    }
  };
  /** Vẽ lại một khối tiến độ theo `p` (gọi cả lúc dựng lần đầu lẫn mỗi sự kiện). */
  function paintProgress(el, p) {
    const [line, sub] = S.progressText(p);
    const known = !!p && p.percent !== null && p.percent !== undefined;
    const bar = el.querySelector('.pbar');
    bar.classList.toggle('is-indet', !known);
    bar.setAttribute('aria-valuenow', known ? String(Math.floor(p.percent)) : '');
    bar.firstChild.style.width = known ? p.percent.toFixed(1) + '%' : '';
    el.querySelector('.pline').textContent = line;
    el.querySelector('.psub').textContent = sub;
  }
  /** Khối thanh % + chữ cho mục `key`; tự cập nhật khi có sự kiện, không cần dựng lại bảng. */
  S.progressBlock = function (key, seed) {
    const el = h('div.upd-prog', { 'data-upd-key': key },
      h('div.pbar', { role: 'progressbar', 'aria-valuemin': '0', 'aria-valuemax': '100' }, h('span.pbar-fill')),
      h('div.pline'), h('div.psub'));
    paintProgress(el, S.updProg[key] || seed || null);
    return el;
  };
  S.onUpdProgress = function (p) {
    if (!p || !p.key) return;
    if (!p.stage) delete S.updProg[p.key]; else S.updProg[p.key] = p;
    if (p.stage) document.querySelectorAll('[data-upd-key]').forEach((el) => { if (el.getAttribute('data-upd-key') === p.key) paintProgress(el, p); });
  };
  const progressOf = (e) => S.updProg[e.key] || e.progress || null;

  /** Mục đang chạy chuỗi tải → xác nhận → cài: bảng có thể được dựng lại giữa chừng, nút mới vẫn phải bị khóa. */
  const inflight = new Set();
  async function act(e, after) {
    if (inflight.has(e.key)) { S.toast(`${e.name} đang được xử lý.`); return; }
    inflight.add(e.key);
    try { await actInner(e, after); } finally { inflight.delete(e.key); S.pub('updates'); }
  }
  async function actInner(e, after) {
    if (e.provider === 'page' || (!e.url && e.page && e.provider !== 'wu')) { S.run('open_url', { url: e.page }); return; }
    if (e.provider === 'wu') {
      if (!e.updateId) { S.toast('Windows Update chưa có bản mới cho driver này.'); return; }
      const ok = await S.confirm('Cập nhật driver', `Cài driver mới cho ${e.name} từ Windows Update?\nPhiên bản: ${e.installed || 'driver chung của Windows'} → ${e.latest}\nMàn hình hoặc mạng có thể chớp tắt vài giây khi driver được thay. Có thể cần khởi động lại Windows.`, 'Cài driver');
      if (!ok) return;
      S.toast(`Đang tải và cài driver cho ${e.name}… (có thể mất vài phút)`);
      await S.run('updates_wu_install', { updateId: e.updateId }, (m) => m);
      if (after) after();
      return;
    }
    if (!e.url) { S.call('updates_check', { keys: [e.key] }); return; }
    S.toast(`Đang tải ${e.name} ${e.latest}…`);
    const d = await S.run('updates_download', { key: e.key });
    if (!d) return;
    // Thay bộ cài thư viện bằng file vừa tải (backend tự kiểm tra lại file và độ tin cậy).
    const replaceLibrary = async () => {
      const lib = await S.run('updates_replace_library', { key: e.key, path: d.path });
      if (lib) S.toast(lib.message);
      return lib;
    };
    // Máy không cần cài (đã mới hoặc hãng không cho cài im lặng) mà chỉ thư viện cũ: chỉ thay thư viện.
    if (!d.installNeeded) {
      if (d.library) { await replaceLibrary(); if (after) after(); }
      else { S.toast(d.libraryNote || `Đã tải ${d.name} ${d.latest}.`, d.libraryNote ? 'warn' : null); S.run('open_path', { path: d.path, select: true }); }
      return;
    }
    const proof = d.hashChecked ? 'Đã khớp SHA256 với nguồn chính thức.' : d.signed && !d.trusted ? `CẢNH BÁO: chữ ký số hợp lệ nhưng người ký "${d.signer || 'không rõ'}" không khớp nhà phát hành, hãy kiểm tra trước khi cài.` : d.signed ? `Chữ ký số hợp lệ${d.signer ? ': ' + d.signer : ''}.` : d.vendorZip ? 'File .zip tải từ trang chính thức của hãng.' : 'CẢNH BÁO: file không có chữ ký số hợp lệ, hãy kiểm tra trước khi cài.';
    const libLine = d.library ? '\nBộ cài trong thư viện cũng sẽ được thay bằng bản này (bản cũ vào Thùng rác).' : d.libraryNote ? `\nThư viện: ${d.libraryNote}` : '';
    const how = d.manualZip ? 'Hãng chỉ phát hành file .zip: app sẽ giải nén rồi mở bộ cài bên trong để bạn bấm tiếp (cài tay). Windows có thể hỏi UAC.' : 'Bộ cài chạy ở chế độ im lặng khi có thể; Windows có thể hỏi UAC.';
    const ok = await S.confirm(d.manualZip ? `Giải nén và mở bộ cài ${d.name}` : `Cài ${d.name}`, `Đã tải ${d.name} ${d.latest}${d.reused ? ' (dùng lại file đã tải trước đó)' : ''}.\n${proof}\nFile: ${d.path}${libLine}\n${how}`, d.manualZip ? 'Giải nén và mở bộ cài' : 'Cài ngay', !d.trusted);
    if (!ok) {
      // Không cài lên máy nhưng vẫn cập nhật thư viện nếu được.
      if (d.library) { const lib = await replaceLibrary(); if (lib) S.run('open_path', { path: lib.path, select: true }); if (after) after(); }
      else S.run('open_path', { path: d.path, select: true });
      return;
    }
    S.toast(`Đang cài ${d.name}…`);
    const r = await S.run('updates_install', { key: e.key, path: d.path });
    if (d.library) await replaceLibrary();
    if (!r) { if (after) after(); return; }
    S.toast(r.message);
    if (r.running && r.process) {
      const again = await S.confirm(`Khởi động lại ${r.name}`, `${r.name} đang mở nên vẫn chạy bản cũ.\nKhởi động lại ngay để dùng bản mới? Hãy lưu công việc đang làm trước. Trình duyệt thường tự mở lại các tab.`, 'Khởi động lại');
      if (again) S.op('update.restart', { process: r.process }, (x) => (x && x.Message) || 'Đã khởi động lại.');
    }
    if (after) after();
  }

  function actionButtons(e, after) {
    const busy = e.busy || e.downloading || inflight.has(e.key);
    let main;
    if (e.provider === 'page') main = S.btn('Trang hãng', () => act(e), { kind: 'ghost', icon: 'link' });
    else if (e.provider === 'wu') main = e.updateId ? S.btn('Cài driver', () => act(e, after), { kind: 'primary', icon: 'download', disabled: busy }) : null;
    else if (e.newer && e.libUpdate && !e.installUpdate) main = S.btn('Cập nhật thư viện', () => act(e, after), { kind: 'primary', icon: 'download', disabled: busy || !!e.libNote, title: e.libNote || 'Tải bản mới và thay bộ cài trong thư viện' });
    else if (e.newer) main = S.btn('Tải & cài', () => act(e, after), { kind: 'primary', icon: 'download', disabled: busy });
    else if (e.url && !e.installed) main = S.btn('Tải về', () => act(e, after), { kind: 'ghost', icon: 'download', disabled: busy });
    return h('div.row-acts',
      main,
      e.provider !== 'page' ? S.btn('', () => S.call('updates_check', { keys: [e.key] }), { kind: 'quiet', icon: 'refresh', title: 'Kiểm tra lại', disabled: busy }) : null,
      e.page && e.provider !== 'page' ? S.btn('', () => S.run('open_url', { url: e.page }), { kind: 'quiet', icon: 'link', title: 'Mở trang tải chính hãng' }) : null,
      e.removable || e.custom ? S.btn('', async () => {
        if (!await S.confirm('Bỏ theo dõi', `Bỏ ${e.name} khỏi danh sách kiểm tra cập nhật?\nCó thể thêm lại bằng nút "Thêm nguồn".`, 'Bỏ theo dõi', true)) return;
        if (await S.run('updates_source_remove', { id: e.id }, `Đã bỏ theo dõi ${e.name}.`) !== undefined) S.pub('updates');
      }, { kind: 'quiet', icon: 'x', title: 'Bỏ theo dõi' }) : null);
  }

  function statusCell(e) {
    return h('div.upd-status', h('span.upd-line', e.busy || e.downloading ? S.spinner() : null, S.badge(e.status, TONE[e.tone] || 'muted')),
      e.downloading && !e.error ? S.progressBlock(e.key, progressOf(e)) : null,
      e.error ? h('div.sub.is-bad', { title: e.error }, e.error) : null,
      !e.error && e.libNote ? h('div.sub', { title: e.libNote }, 'Thư viện: ' + e.libNote) : null);
  }

  S.updateButtons = actionButtons;

  /** Tab "Cập nhật miễn phí" của trang Phần mềm. */
  S.updatesView = function (group) {
    const box = h('div.updates');
    let data = null;
    let query = '';
    let sort = { key: null, dir: 1 };
    const tbl = h('div');
    const meta = h('div.upd-meta');

    async function load() {
      const out = await S.call('updates_list', { group }).catch((e) => { S.toast(String(e), 'error'); return null; });
      if (!out) { if (!data) S.mount(tbl, S.empty('Không đọc được danh sách cập nhật', 'Thử lại bằng nút "Kiểm tra tất cả".')); return; }
      data = out;
      draw();
    }
    function draw() {
      const q = S.fold(query);
      const rows = data.entries.filter((e) => !q || S.fold(e.name + ' ' + e.id).includes(q));
      const newer = data.entries.filter((e) => e.newer).length;
      const busy = data.entries.some((e) => e.busy);
      S.mount(meta, busy ? [S.spinner(), ' Đang kiểm tra…'] : newer ? `${newer} ứng dụng có bản mới.` : 'Bấm "Kiểm tra tất cả" để hỏi nguồn chính thức.');
      const t = S.table({ key: 'key', rows, sortKey: sort.key, sortDir: sort.dir, onSort: (k, d) => { sort = { key: k, dir: d }; }, columns: [
        { key: 'name', label: 'Ứng dụng', render: (e) => h('div', h('div.name', e.name, e.inLibrary ? S.badge('Thư viện', 'info') : null), h('div.sub', { title: e.source }, e.source || e.id)) },
        { key: 'installed', label: 'Trên máy', width: '120px', render: (e) => e.installed ? h('span.ver.is-ok', e.installed) : h('span.ver.is-none', 'Chưa cài') },
        { key: 'libVersion', label: 'Thư viện', width: '110px', render: (e) => h('span.ver', e.libVersion || '—') },
        { key: 'latest', label: 'Mới nhất', width: '120px', render: (e) => h('span.ver', { class: e.newer ? 'is-new' : '' }, e.latest || '—') },
        { key: 'status', label: 'Trạng thái', width: '230px', render: statusCell, sort: (e) => -e.tone },
        { key: 'act', label: '', width: '190px', align: 'right', sortable: false, render: (e) => actionButtons(e, load) },
      ], empty: S.empty('Chưa theo dõi ứng dụng nào', 'Thêm app từ danh sách gợi ý bên dưới hoặc nhập ID winget.') });
      S.mount(tbl, t.el);
    }
    async function addSource(name, id) {
      if (await S.run('updates_source_add', { name: name || '', id }) !== undefined) { S.toast(`Đã theo dõi ${name || id}.`); load(); }
    }
    const search = S.input({ placeholder: 'Tìm ứng dụng…', onInput: (v) => { query = v; if (data) draw(); } });
    search.type = 'search';
    box.append(
      h('div.toolbar', h('div.search', S.icon('search', 16), search), meta, h('span.spacer'),
        S.btn('Kiểm tra tất cả', () => S.call('updates_check_all', { group, force: false }), { icon: 'refresh' }),
        S.btn('Thêm nguồn', async () => {
          const opts = (data ? data.suggest : []).map((s) => [s.id, `${s.name} (${s.id})`]);
          const v = await S.ask('Theo dõi thêm ứng dụng', [
            ...(opts.length ? [{ key: 'pick', label: 'Chọn từ danh sách gợi ý', options: [['', '— Không chọn —'], ...opts] }] : []),
            { key: 'id', label: 'Hoặc nhập ID winget', placeholder: 'Ví dụ: Notepad++.Notepad++', hint: 'Tra ID tại winget.run hoặc lệnh "winget search <tên>". Chỉ thêm app miễn phí.' },
            { key: 'name', label: 'Tên hiển thị (tùy chọn)' },
          ], 'Theo dõi');
          if (!v) return;
          const id = (v.pick || v.id || '').trim();
          if (!id) { S.toast('Chọn một ứng dụng hoặc nhập ID winget.', 'error'); return; }
          const s = (data ? data.suggest : []).find((x) => x.id === id);
          addSource(v.name || (s && s.name) || '', id);
        }, { kind: 'ghost', icon: 'plus' })),
      tbl);
    S.mount(tbl, h('div.loading', S.spinner(), 'Đang tải…'));
    // Tab đang ẩn (đã chuyển sang tab Thư viện) thì không tải lại.
    S.psub('updates', S.debounce(() => { if (box.isConnected) load(); }, 250));
    box.reload = load; // gọi khi tab được hiện lại
    load();
    return box;
  };

  /** Driver phần cứng trên máy + gói hãng chưa có trong thư viện (phần dưới trang Driver). */
  S.hardwareDrivers = function () {
    const box = h('section.panel.hw');
    const body = h('div');
    let data = null;
    async function load() {
      data = await S.call('updates_list', { group: 'drv' }).catch(() => null);
      if (!data) { S.mount(body, S.empty('Không đọc được danh sách driver', 'Bấm "Kiểm tra driver" để thử lại.')); return; }
      const rows = data.entries.filter((e) => !e.libId);
      const wu = data.wuBusy ? [S.spinner(), ' Đang hỏi Windows Update (1–3 phút)…'] : data.wuError ? h('span.is-bad', 'Windows Update: ' + data.wuError) : data.wuChecked ? `Windows Update kiểm tra ${S.ago(data.wuChecked)}` : 'Chưa hỏi Windows Update';
      const t = S.table({ key: 'key', rows, columns: [
        { key: 'name', label: 'Thiết bị / phần mềm hãng', render: (e) => h('div', h('div.name', e.name), h('div.sub', { title: e.source }, e.source)) },
        { key: 'installed', label: 'Đang dùng', width: '130px', render: (e) => h('span.ver', e.installed || '—') },
        { key: 'latest', label: 'Mới nhất', width: '130px', render: (e) => h('span.ver', { class: e.newer ? 'is-new' : '' }, e.latest || '—') },
        { key: 'status', label: 'Trạng thái', width: '230px', render: statusCell, sort: (e) => -e.tone },
        { key: 'act', label: '', width: '170px', align: 'right', sortable: false, render: (e) => actionButtons(e, load) },
      ], empty: data.scanning ? h('div.loading', S.spinner(), 'Đang đọc driver trên máy…') : S.empty('Chưa đọc driver trên máy', 'Bấm "Kiểm tra driver" để đọc driver đang chạy và hỏi nhà sản xuất.') });
      S.mount(body, h('div.upd-meta', wu), t.el);
    }
    box.append(h('div.panel-head', h('h2', 'Driver phần cứng trên máy'), h('div.panel-actions',
      S.btn('Kiểm tra driver', () => S.call('updates_check_all', { group: 'drv', force: true }), { icon: 'refresh' }),
      S.btn('', () => S.run('open_tool', { name: 'devmgmt' }), { kind: 'quiet', icon: 'chip', title: 'Mở Device Manager' }))), h('div.panel-body', body));
    S.mount(body, h('div.loading', S.spinner(), 'Đang tải…'));
    S.psub('updates', S.debounce(() => { if (box.isConnected) load(); }, 300));
    load();
    return box;
  };
})(window.SAI);
