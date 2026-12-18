/* Phần mềm đã cài trên máy (đọc từ Registry) và gỡ cài đặt. */
'use strict';
(function (S) {
  const h = S.h;
  S.pages.installed = {
    render(view) {
      let data = null;
      let query = '';
      const meta = h('span.upd-meta');
      const box = h('div');
      const search = S.input({ placeholder: 'Tìm theo tên hoặc nhà phát hành…', onInput: S.debounce((v) => { query = v; draw(); }, 120) });
      search.type = 'search';
      view.append(S.header('Đã cài trên máy', 'Danh sách Windows ghi trong Registry, giống "Apps & features".', [
        S.btn('Đọc lại', () => load(true), { kind: 'ghost', icon: 'refresh' }),
        S.btn('Mở Programs and Features', () => S.run('open_tool', { name: 'appwiz' }), { kind: 'quiet', icon: 'link' }),
      ]), h('div.toolbar', h('div.search', S.icon('search', 16), search), meta), box);

      async function load(refresh) {
        S.mount(box, h('div.loading', S.spinner(), 'Đang đọc danh sách phần mềm…'));
        data = await S.run('programs_list', { refresh: !!refresh });
        if (data && view.isConnected) draw();
      }
      function draw() {
        if (!data) return;
        const q = S.fold(query);
        const rows = data.programs.map((p, i) => Object.assign({ _k: String(i) }, p)).filter((p) => !q || S.fold(p.name + ' ' + p.publisher).includes(q));
        S.mount(meta, `${rows.length} / ${data.programs.length} chương trình · đọc ${S.ago(data.scannedAt)}`);
        const t = S.table({ key: '_k', rows, sortKey: 'name', columns: [
          { key: 'name', label: 'Tên', render: (p) => h('div', h('div.name', p.name), p.publisher ? h('div.sub', p.publisher) : null) },
          { key: 'version', label: 'Phiên bản', width: '150px', render: (p) => h('span.ver', p.version || '—') },
          { key: 'scope', label: 'Phạm vi', width: '110px', render: (p) => h('span.muted', p.scope === 'User' ? 'Người dùng' : p.scope === 'x86' ? '32-bit' : '64-bit') },
          { key: 'sizeKb', label: 'Dung lượng', width: '100px', align: 'right', render: (p) => h('span.num', p.sizeKb ? S.size(p.sizeKb * 1024) : '—') },
          { key: 'act', label: '', width: '150px', align: 'right', sortable: false, render: (p) => p.canUninstall
            ? h('div.row-acts', S.btn('Gỡ', () => uninstall(p, false), { kind: 'ghost', icon: 'trash' }),
              p.hasQuiet ? S.btn('', () => uninstall(p, true), { kind: 'quiet', icon: 'x', title: 'Gỡ im lặng (không hỏi)' }) : null)
            : h('span.muted', 'Không gỡ được') },
        ], empty: S.empty('Không có chương trình khớp', 'Thử từ khóa khác.') });
        S.mount(box, t.el);
      }
      async function uninstall(p, quiet) {
        const ok = await S.confirm(`Gỡ ${p.name}`, `Gỡ ${p.name} ${p.version || ''} khỏi máy này?\n${quiet ? 'Gỡ im lặng: trình gỡ chạy không hỏi thêm.' : 'Trình gỡ của nhà phát hành sẽ mở để bạn xác nhận.'}\nDữ liệu người dùng có thể bị xóa theo cách của từng phần mềm.`, 'Gỡ cài đặt', true);
        if (!ok) return;
        S.toast(`Đang gỡ ${p.name}…`);
        const r = await S.op('software.uninstall', { keyPath: p.keyPath, quiet }, (d) => (d && d.Message) || 'Đã gỡ.');
        if (r) load(true);
      }
      load(false);
    },
  };
})(window.SAI);
