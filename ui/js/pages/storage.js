/* Kho dữ liệu (kiểm tra file, tìm lại file, sao lưu / khôi phục, bộ cài sẵn) và Lịch sử cài đặt. */
'use strict';
(function (S) {
  const h = S.h;

  S.pages.storage = {
    render(view) {
      const b = S.state.boot || {};
      const verifyBox = h('div');
      const relinkBox = h('div');
      const presetBox = h('div');
      view.append(S.header('Kho dữ liệu', b.base || '', [
        S.btn('Mở thư mục thư viện', () => S.run('open_path', { path: b.base }), { kind: 'ghost', icon: 'folder' }),
        S.btn('Xuất danh sách CSV', async () => { const p = await S.run('library_export_csv'); if (p) { S.toast('Đã xuất: ' + p); S.run('open_path', { path: p, select: true }); } }, { kind: 'ghost', icon: 'download' })]),
      h('div.cards-2',
        S.panel('Kiểm tra file thư viện', verifyBox, [S.btn('Kiểm tra lại', () => verify(), { kind: 'quiet', icon: 'refresh' })]),
        S.panel('Sao lưu & khôi phục', [
          h('p.sub', 'Đóng gói EXE, toàn bộ bộ cài, key và danh sách thư viện thành một file ZIP có mã SHA256 cho từng file. Mang sang máy khác giải nén là dùng được ngay.'),
          h('div.btn-row',
            S.btn('Tạo bản sao lưu…', async () => {
              const out = await S.run('save_file', { title: 'Lưu bản sao lưu', name: `Software-Backup-${new Date().toISOString().slice(0, 10)}.zip`, ext: 'zip' });
              if (!out) return;
              const msg = await S.run('files_backup', { output: out });
              if (msg) S.toast(msg, /THIẾU/.test(msg) ? 'warn' : null);
            }, { icon: 'archive' }),
            S.btn('Khôi phục từ ZIP…', async () => {
              const zip = ((await S.run('pick_files', { title: 'Chọn file sao lưu', filters: [['Sao lưu', ['zip']]], multiple: false })) || [])[0];
              if (!zip) return;
              const parent = await S.run('pick_folder', { title: 'Giải nén vào thư mục nào?' });
              if (!parent) return;
              const dir = await S.run('files_restore', { zip, parent });
              if (dir) { S.toast('Đã khôi phục vào ' + dir + '. Mở file *Auto Installer.exe trong thư mục đó.'); S.run('open_path', { path: dir }); }
            }, { kind: 'ghost' })),
          h('p.form-hint', 'Khôi phục luôn giải nén vào một thư mục mới; dữ liệu đang có không bị ghi đè.'),
        ]),
        S.panel('Tìm lại file bị di chuyển', relinkBox, [S.btn('Chọn thư mục để tìm…', () => relink(), { kind: 'ghost', icon: 'search' })]),
        S.panel('Bộ cài sẵn', presetBox)));

      async function verify() {
        S.mount(verifyBox, h('div.loading', S.spinner(), 'Đang kiểm tra…'));
        const v = await S.run('files_verify');
        if (!v || !view.isConnected) return;
        S.mount(verifyBox, v.rows.length
          ? [h('p.form-warn', `${v.rows.length} vấn đề trên ${v.checked} file đã kiểm tra.`),
            h('ul.plain-list', v.rows.slice(0, 50).map((r) => h('li', S.badge(r.status, 'bad'), h('span.name', r.name), h('span.sub.path', r.path))))]
          : h('div.todo-ok', S.icon('check', 18), h('span', `Đủ cả ${v.checked} file.`)));
      }
      async function relink() {
        const root = await S.run('pick_folder', { title: 'Thư mục có thể chứa các file đã bị di chuyển' });
        if (!root) return;
        S.mount(relinkBox, h('div.loading', S.spinner(), 'Đang tìm file trùng tên…'));
        const rows = await S.run('files_relink_scan', { root });
        if (!rows) { S.mount(relinkBox); return; }
        const found = rows.filter((r) => r.matched);
        S.mount(relinkBox, rows.length ? [
          h('ul.plain-list', rows.map((r) => h('li', r.matched ? S.badge('Tìm thấy', 'ok') : S.badge(r.candidates > 1 ? `${r.candidates} file trùng` : 'Không thấy', r.candidates > 1 ? 'warn' : 'muted'), h('span.name', r.name), r.matched ? h('span.sub.path', r.matched) : null))),
          found.length ? S.btn(`Cập nhật đường dẫn cho ${found.length} mục`, async () => { const n = await S.run('files_relink_apply', { rows: found }); if (n !== undefined) { S.toast(`Đã cập nhật ${n} mục.`); verify(); } }, { kind: 'primary' }) : null,
        ] : h('div.todo-ok', S.icon('check', 18), h('span', 'Không có mục nào thiếu file.')));
      }
      async function presets() {
        const lib = await S.call('library_list', { kind: 'software' }).catch(() => null);
        if (!lib || !view.isConnected) return;
        const names = Object.fromEntries(lib.rows.map((r) => [r.id, r.name]));
        S.mount(presetBox, lib.presets.length ? h('ul.plain-list', lib.presets.map((p) => h('li',
          h('div', h('div.name', p.name), h('div.sub', p.ids.map((i) => names[i] || '?').join(', '))), h('span.spacer'),
          S.btn('', async () => { if (await S.confirm('Xóa bộ cài sẵn', `Xóa bộ "${p.name}"? Phần mềm trong thư viện không bị ảnh hưởng.`, 'Xóa', true) && await S.run('preset_remove', { id: p.id }) !== undefined) presets(); }, { kind: 'quiet', icon: 'trash', title: 'Xóa bộ cài' }))))
          : S.empty('Chưa có bộ cài sẵn', 'Ở trang Phần mềm, chọn nhiều mục rồi bấm "Lưu thành bộ cài".'));
      }
      verify(); presets();
      S.mount(relinkBox, h('p.sub', 'Khi bạn đổi chỗ thư mục bộ cài, chọn thư mục mới để app tự tìm file cùng tên và cùng dung lượng.'));
    },
  };

  S.pages.history = {
    render(view) {
      const box = h('div');
      let filter = 'all';
      let rows = [];
      view.append(S.header('Lịch sử', 'Mỗi lần cài, cập nhật trên máy này. Bấm vào nhật ký để xem chi tiết từng bước.', [
        S.btn('Lưu trữ & làm mới', async () => { if (await S.confirm('Lưu trữ lịch sử', 'Chuyển lịch sử hiện tại vào thư mục Backup và bắt đầu danh sách mới.', 'Lưu trữ') && await S.run('history_archive') !== undefined) load(); }, { kind: 'ghost', icon: 'archive' })]),
      h('div.toolbar', S.select([['all', 'Tất cả'], ['ok', 'Thành công'], ['fail', 'Lỗi / đã hủy']], filter, (v) => { filter = v; draw(); })), box);
      async function load() {
        S.mount(box, h('div.loading', S.spinner(), 'Đang đọc lịch sử…'));
        rows = await S.run('history_list', { limit: 1000 }) || [];
        if (view.isConnected) draw();
      }
      function draw() {
        const list = rows.map((r, i) => Object.assign({ _k: String(i) }, r)).filter((r) => filter === 'all' || (filter === 'ok' ? r.ok : !r.ok));
        S.mount(box, S.table({ key: '_k', rows: list, columns: [
          { key: 'ok', label: '', width: '28px', sortable: false, render: (r) => h('span.dot', { class: r.ok ? 'is-ok' : r.cancelled ? 'is-warn' : 'is-bad', title: r.ok ? 'Thành công' : r.cancelled ? 'Đã hủy' : 'Lỗi' }) },
          { key: 'name', label: 'Mục', render: (r) => h('div', h('div.name', r.name, r.rebootRequired ? S.badge('Cần khởi động lại', 'warn') : null), r.message ? h('div.sub', r.message) : null) },
          { key: 'mode', label: 'Cách cài', width: '140px', render: (r) => h('span.muted', r.mode === 'Auto' ? 'Tự động' : r.mode === 'Manual' ? 'Thủ công' : r.mode || '') },
          { key: 'durationMs', label: 'Thời gian', width: '90px', align: 'right', render: (r) => h('span.num', r.durationMs ? Math.round(r.durationMs / 1000) + ' giây' : '—') },
          { key: 'at', label: 'Lúc', width: '140px', render: (r) => h('span.num', S.time(r.at)) },
          { key: 'log', label: '', width: '90px', align: 'right', sortable: false, render: (r) => r.logPath ? S.btn('Nhật ký', async () => { const t = await S.run('history_log', { path: r.logPath }); if (t !== undefined) S.showText('Nhật ký · ' + r.name, t); }, { kind: 'quiet' }) : null },
        ], empty: S.empty('Chưa có lịch sử', 'Lịch sử xuất hiện sau lần cài đầu tiên.') }).el);
      }
      load();
    },
  };
})(window.SAI);
