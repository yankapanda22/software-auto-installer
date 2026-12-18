/* Hộp thoại "Quy trình cài": cách cài, tham số silent, key, thao tác sau cài, ghi thao tác bằng FlaUI. */
'use strict';
(function (S) {
  const h = S.h;
  const ACTION_LABEL = { CopyAfterInstall: 'Copy file', CopyFile: 'Copy file', CopyDirectory: 'Copy thư mục', ImportRegistryFile: 'Import .reg', Run: 'Chạy file', CreateShortcut: 'Tạo shortcut' };
  const KEY_LABEL = [['Prompt', 'Hỏi khi cài'], ['Text', 'Dùng key lưu sẵn'], ['Generator', 'Chạy công cụ tạo key'], ['None', 'Không cần key']];

  S.workflowDialog = async function (id, onSaved) {
    const w = await S.run('workflow_get', { id });
    if (!w) return;
    const d = JSON.parse(JSON.stringify(w));
    let tab = 'install';
    const body = h('div.wf');
    const footer = [];

    function save(silent) {
      return S.call('workflow_save', { id, data: d }).then(() => { if (!silent) S.toast('Đã lưu quy trình.'); if (onSaved) onSaved(); return true; })
        .catch((e) => { S.toast(String(e), 'error'); return false; });
    }

    function draw() {
      const tabs = S.tabs([['install', 'Cách cài'], ['key', 'Key bản quyền'], ['after', 'Sau khi cài', d.actions.length || null], ['record', 'Ghi thao tác', (d.steps + d.afterSteps) || null]], tab, (t) => { tab = t; draw(); });
      let content;
      if (tab === 'install') content = h('div.form',
        // Không bọc trong <label>: bấm vào chữ "Cách cài" sẽ kích hoạt nút đầu tiên (đổi sang Thủ công).
        h('div.form-row', h('span.form-label', 'Cách cài'),
          h('div.segmented', { role: 'group', 'aria-label': 'Cách cài' }, [['Manual', 'Thủ công'], ['Auto', 'Tự động']].map(([v, l]) => h('button', { type: 'button', 'aria-pressed': String(d.mode === v), class: d.mode === v ? 'is-active' : '', on: { click: () => { d.mode = v; draw(); } } }, l))),
          h('span.form-hint', d.mode === 'Auto' ? 'Tự động cần tham số silent hoặc bản ghi thao tác. App không tự đoán nút của bộ cài.' : 'Bộ cài được mở để bạn bấm tiếp như bình thường.')),
        S.field('Tham số bộ cài', bind(S.input({ value: d.args, placeholder: 'Ví dụ: /S, /quiet /norestart, /VERYSILENT' }), 'args'), 'Dùng {InstallDir}, {Desktop}, {AppDir} hoặc biến môi trường như %ProgramFiles%.'),
        h('div.grid-2',
          S.field('Thư mục cài', bind(S.input({ value: d.dir, placeholder: 'Để trống = mặc định của bộ cài' }), 'dir')),
          S.field('Thời gian chờ tối đa (giây)', bind(S.input({ value: d.timeout, type: 'number', min: 30, max: 86400 }), 'timeout'))),
        h('div.grid-2',
          S.field('File mở sau khi cài', bind(S.input({ value: d.launch, placeholder: '{InstallDir}\\App.exe' }), 'launch')),
          S.field('Tham số khi mở', bind(S.input({ value: d.launchArgs }), 'launchArgs'))),
        /zip/i.test(d.kind) ? S.check(d.strip, (v) => { d.strip = v; }, 'Bỏ thư mục gốc duy nhất trong file ZIP khi giải nén') : null,
        h('p.form-hint', 'File: ' + (d.file || '—')));
      else if (tab === 'key') content = h('div.form',
        S.field('Nguồn key', S.select(KEY_LABEL, d.keySource, (v) => { d.keySource = v; draw(); }), 'Key không bao giờ được ghi vào nhật ký.'),
        d.keySource === 'Text' ? S.field('Key', bind(S.input({ value: d.keyText, placeholder: 'XXXXX-XXXXX-…' }), 'keyText')) : null,
        d.keySource === 'Generator' ? [
          S.field('Công cụ tạo key', bind(S.input({ value: d.gen }), 'gen')),
          h('div.grid-2', S.field('File kết quả', bind(S.input({ value: d.genOut }), 'genOut')), S.field('Tham số', bind(S.input({ value: d.genArgs }), 'genArgs'))),
          S.check(d.genAfter, (v) => { d.genAfter = v; }, 'Chạy sau khi mở app (thay vì trước khi cài)'),
        ] : null);
      else if (tab === 'after') content = h('div',
        h('p.form-note', 'Các bước chạy theo thứ tự sau khi cài xong (chỉ ở chế độ Tự động).'),
        d.actions.length ? h('ol.action-list', d.actions.map((a, i) => h('li',
          h('strong', ACTION_LABEL[a.Mode] || a.Mode),
          h('span.sub', (a.SourcePath || a.SourceRelativePath || a.Target || '') + (a.Destination ? ' → ' + a.Destination : '') + (a.Arguments ? ' ' + a.Arguments : '')),
          h('span.spacer'),
          S.btn('', () => { if (i > 0) { [d.actions[i - 1], d.actions[i]] = [d.actions[i], d.actions[i - 1]]; draw(); } }, { kind: 'quiet', icon: 'up', title: 'Đưa lên', disabled: i === 0 }),
          S.btn('', () => { d.actions.splice(i, 1); draw(); }, { kind: 'quiet', icon: 'trash', title: 'Xóa bước' })))) : S.empty('Chưa có bước nào', 'Ví dụ: copy file cấu hình, import .reg, chạy file vá.'),
        h('div.btn-row',
          S.btn('Copy file', async () => addCopy(false), { kind: 'ghost', icon: 'plus' }),
          S.btn('Copy thư mục', async () => addCopy(true), { kind: 'ghost', icon: 'plus' }),
          S.btn('Import .reg', async () => { const f = await S.run('pick_files', { title: 'Chọn file .reg', filters: [['Registry', ['reg']]], multiple: false }); if (f && f[0]) { d.actions.push({ Mode: 'ImportRegistryFile', SourcePath: f[0] }); draw(); } }, { kind: 'ghost', icon: 'plus' }),
          S.btn('Chạy file', async () => {
            const f = await S.run('pick_files', { title: 'Chọn file để chạy', filters: [['Chương trình', ['exe', 'cmd', 'bat', 'ps1', 'msi']]], multiple: false });
            if (!f || !f[0]) return;
            const v = await S.ask('Tham số', [{ key: 'args', label: 'Tham số khi chạy (tùy chọn)' }], 'Thêm bước');
            if (v) { d.actions.push({ Mode: 'Run', Target: f[0], Arguments: v.args }); draw(); }
          }, { kind: 'ghost', icon: 'plus' })));
      else content = recordTab();
      S.mount(body, tabs, h('div.wf-body', content));
    }

    async function addCopy(folder) {
      const src = folder ? await S.run('pick_folder', { title: 'Thư mục cần copy' }) : ((await S.run('pick_files', { title: 'File cần copy', multiple: false })) || [])[0];
      if (!src) return;
      const v = await S.ask('Copy tới', [{ key: 'dest', label: 'Thư mục đích', value: '{InstallDir}', hint: 'Dùng {InstallDir}, {Desktop}, %AppData%…' }, { key: 'ow', label: 'Ghi đè file có sẵn', options: [['1', 'Có'], ['0', 'Không']], value: '1' }], 'Thêm bước');
      if (!v) return;
      d.actions.push({ Mode: folder ? 'CopyDirectory' : 'CopyAfterInstall', SourcePath: src, Destination: v.dest, Overwrite: v.ow === '1' });
      draw();
    }

    function recordTab() {
      const rec = d.recording;
      const mine = rec && rec.id === id;
      return h('div',
        h('p.form-note', 'Ghi lại các cú bấm trong bộ cài một lần, lần sau app tự bấm thay bạn (chế độ Tự động). Ô mật khẩu không bao giờ được ghi; ô key được thay bằng {LICENSE_KEY}.'),
        !d.runtimeOk ? h('p.form-warn', 'Thiếu runtime FlaUI (thư mục runtime cạnh EXE). Không ghi được thao tác.') : null,
        S.kv([
          ['Bước trong bộ cài', d.steps ? `${d.steps} bước` : 'Chưa ghi'],
          ['Bước sau khi mở app', d.afterSteps ? `${d.afterSteps} bước` : 'Chưa ghi'],
          ['Ghi lần cuối', d.recordedAt ? S.ago(d.recordedAt) : '—'],
        ]),
        mine ? h('div.recording', h('span.rec-dot'), h('strong', 'Đang ghi…'), h('span', 'Thao tác với cửa sổ bộ cài như bình thường, xong bấm "Dừng & lưu".'),
          S.btn('Dừng & lưu', () => S.run('workflow_record_stop', { cancel: false }), { kind: 'primary', icon: 'stop' }),
          S.btn('Hủy bản ghi', () => S.run('workflow_record_stop', { cancel: true }), { kind: 'ghost' }))
          : h('div.btn-row',
            S.btn('Ghi thao tác cài', () => record(false), { kind: 'primary', icon: 'record', disabled: !d.runtimeOk || !!rec }),
            S.btn('Ghi bước mở app sau cài', () => record(true), { kind: 'ghost', icon: 'record', disabled: !d.runtimeOk || !!rec || !d.launch }),
            d.steps ? S.btn('Xóa bản ghi cài', async () => { if (await S.confirm('Xóa bản ghi', 'Xóa các bước đã ghi trong bộ cài?', 'Xóa', true) && await S.run('workflow_clear', { id, after: false }) !== undefined) refresh(); }, { kind: 'danger-ghost' }) : null,
            d.afterSteps ? S.btn('Xóa bản ghi mở app', async () => { if (await S.confirm('Xóa bản ghi', 'Xóa các bước đã ghi khi mở app sau cài?', 'Xóa', true) && await S.run('workflow_clear', { id, after: true }) !== undefined) refresh(); }, { kind: 'danger-ghost' }) : null));
    }
    async function record(after) {
      if (!await save(true)) return;
      if (await S.run('workflow_record', { id, after }) !== undefined) {
        d.recording = { id, after };
        S.toast('Đang ghi. Thao tác với bộ cài như bình thường; xong bấm "Dừng & lưu".');
        draw();
      }
    }
    async function refresh() {
      const n = await S.call('workflow_get', { id }).catch(() => null);
      if (!n) return;
      Object.assign(d, { steps: n.steps, afterSteps: n.afterSteps, recordedAt: n.recordedAt, recording: n.recording });
      draw();
    }
    function bind(el, key) { el.addEventListener('input', () => { d[key] = el.value; }); return el; }

    const off = S.sub('recording', () => refresh());
    footer.push(S.btn('Đóng', () => m.close(), { kind: 'ghost' }), S.btn('Lưu quy trình', async () => { if (await save()) m.close(); }, { kind: 'primary', icon: 'check' }));
    // sticky: bấm nhầm ra ngoài không làm mất phần đang sửa (đóng bằng nút Đóng hoặc Esc).
    const m = S.modal({ title: 'Quy trình cài · ' + w.name, wide: true, sticky: true, body, footer, onClose: off });
    draw();
  };
})(window.SAI);
