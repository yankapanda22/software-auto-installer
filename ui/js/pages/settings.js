/* Cài đặt: thư viện đang dùng, thư mục kho, mặc định khi cài, cập nhật, giao diện. */
'use strict';
(function (S) {
  const h = S.h;
  const ROOTS = [
    ['SetupRoot', 'Bộ cài phần mềm', 'Data\\Software'],
    ['ArchiveRoot', 'File nén / portable', 'Data\\Archives'],
    ['KeyRoot', 'Key & tài nguyên', 'Data\\Keys'],
    ['AddinRoot', 'Add-in', 'Data\\Addins'],
    ['DriverRoot', 'Driver', 'Data\\Drivers'],
  ];

  S.pages.settings = {
    render(view) {
      const b = S.state.boot || {};
      const set = Object.assign({}, S.state.settings);
      const save = async (patch, msg) => {
        const out = await S.run('settings_save', { patch }, msg || 'Đã lưu cài đặt.');
        if (out) { S.state.settings = out; Object.assign(set, out); }
        return out;
      };
      const rootInputs = {};
      /** Công tắc lưu ngay; lưu lỗi thì trả công tắc về như cũ (không để giao diện nói khác với dữ liệu). */
      const tgl = (key, on, label) => {
        const t = S.toggle(on, async (v) => { if (!await save({ [key]: v })) t.querySelector('input').checked = !v; }, label);
        return t;
      };

      view.append(S.header('Cài đặt', 'Áp dụng cho thư viện đang mở.'),
        h('div.cards-2',
          S.panel('Thư viện đang dùng', [
            S.kv([['Thư mục', b.base], ['Runtime ghi thao tác', b.runtimeOk ? b.runtime : 'Chưa có (thiếu FlaUI)']]),
            h('div.btn-row',
              S.btn('Chọn thư mục thư viện khác…', async () => {
                const p = await S.run('pick_folder', { title: 'Thư mục chứa Data\\manifest.json' });
                if (!p) return;
                if (!await S.confirm('Đổi thư viện', `Mở thư viện ở:\n${p}\nNếu thư mục chưa có Data\\manifest.json, app sẽ tạo thư viện trống.`, 'Mở thư viện')) return;
                if (await S.run('set_data_root', { path: p }, 'Đã chuyển thư viện.')) { await S.refreshCounts(); S.go('dashboard'); }
              }, { icon: 'folder' }),
              S.btn('Mở thư mục', () => S.run('open_path', { path: b.base }), { kind: 'quiet' })),
          ]),
          S.panel('Khi cài đặt', [
            tgl('CreateShortcut', set.CreateShortcut !== false, 'Tạo shortcut ngoài Desktop'),
            tgl('LaunchAfterInstall', !!set.LaunchAfterInstall, 'Mở app sau khi cài'),
            tgl('StopOnError', !!set.StopOnError, 'Dừng hàng đợi khi một mục lỗi'),
          ]),
          S.panel('Thư mục kho', [
            h('p.sub', 'Nơi "Sắp xếp vào kho" chuyển file tới. Đường dẫn tương đối tính từ thư mục thư viện.'),
            ROOTS.map(([key, label, def]) => {
              const input = S.input({ value: set[key] || def });
              rootInputs[key] = input;
              return S.field(label, h('div.input-btn', input, S.btn('', async () => { const p = await S.run('pick_folder', { title: label }); if (p) input.value = p; }, { kind: 'quiet', icon: 'folder', title: 'Chọn thư mục' })));
            }),
            S.btn('Lưu thư mục kho', () => save(Object.fromEntries(ROOTS.map(([k]) => [k, rootInputs[k].value.trim()]))), { kind: 'ghost', icon: 'check' }),
          ]),
          S.panel('Cập nhật & giao diện', [
            tgl('AutoUpdateOnStart', set.AutoUpdateOnStart !== false, 'Tự kiểm tra bản mới khi mở app (luôn hỏi trước khi cài)'),
            S.field('Giao diện', S.select([['system', 'Theo Windows'], ['light', 'Sáng'], ['dark', 'Tối']], set.Theme || 'system', async (v) => { S.applyTheme(v); await save({ Theme: v }, 'Đã đổi giao diện.'); S.renderSide(); })),
            h('p.form-hint', `Software Auto Installer ${b.version || ''} · Nam JT - Nguyễn Hiền Nam`),
          ])));
    },
  };
})(window.SAI);
