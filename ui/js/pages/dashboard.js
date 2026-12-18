/* Tổng quan: máy đang dùng, tình trạng thư viện, việc nên làm tiếp, lịch sử gần đây. */
'use strict';
(function (S) {
  const h = S.h;
  let machine = null; // giữ lại giữa các lần mở trang

  S.pages.dashboard = {
    render(view) {
      const b = S.state.boot || { counts: {} };
      const c = b.counts || {};
      const total = (c.software || 0) + (c.driver || 0) + (c.addin || 0);
      const machineBox = h('div');
      const todo = h('div.todo');
      const recent = h('div');

      view.append(
        S.header('Tổng quan', b.base ? 'Thư viện: ' + b.base : '', [
          S.btn('Cài phần mềm', () => S.go('software'), { kind: 'primary', icon: 'play' }),
          S.btn('Cập nhật tất cả', () => S.startAutoUpdate(), { kind: 'ghost', icon: 'download' }),
        ]),
        h('div.dash',
          h('section.panel.machine-panel', h('div.panel-head', h('h2', 'Máy này'), h('div.panel-actions', S.btn('', () => loadMachine(true), { kind: 'quiet', icon: 'refresh', title: 'Đọc lại' }))), h('div.panel-body', machineBox)),
          h('section.panel', h('div.panel-head', h('h2', 'Thư viện')), h('div.panel-body',
            h('div.lib-stats',
              stat('software', 'Phần mềm', c.software, 'box'),
              stat('driver', 'Driver', c.driver, 'chip'),
              stat('addin', 'Add-in', c.addin, 'puzzle'),
              stat('storage', 'Bộ cài sẵn', b.presets, 'list')),
            total === 0 ? h('div.callout', h('strong', 'Chưa có thư viện.'), ' Chọn thư mục chứa Data\\manifest.json trong Cài đặt, hoặc thêm bộ cài ở trang Phần mềm.',
              S.btn('Chọn thư viện', () => S.go('settings'), { kind: 'ghost' })) : null,
            !b.runtimeOk ? h('div.callout.is-warn', 'Thiếu runtime FlaUI: không ghi / phát lại thao tác bộ cài được. Copy thư mục runtime của bản 19 vào cạnh EXE.') : null)),
          h('section.panel', h('div.panel-head', h('h2', 'Việc nên làm')), h('div.panel-body', todo)),
          h('section.panel.span-2', h('div.panel-head', h('h2', 'Cài đặt gần đây'), h('div.panel-actions', S.btn('Xem tất cả', () => S.go('history'), { kind: 'quiet' }))), h('div.panel-body', recent))));

      function stat(page, label, n, icon) {
        return h('button.stat', { type: 'button', on: { click: () => S.go(page) } }, S.icon(icon, 20), h('span.stat-n', String(n || 0)), h('span.stat-l', label));
      }

      function drawMachine() {
        const m = machine;
        if (!m) { S.mount(machineBox, h('div.loading', S.spinner(), 'Đang đọc thông tin máy…')); return; }
        if (m.error) { S.mount(machineBox, S.empty('Không đọc được thông tin máy', m.error)); return; }
        const ramUsed = m.RamTotal ? Math.round((1 - m.RamFree / m.RamTotal) * 100) : 0;
        S.mount(machineBox,
          h('div.machine-head', h('div.machine-name', m.ComputerName), m.IsAdmin ? S.badge('Quyền Administrator', 'ok') : S.badge('Không có quyền Admin', 'bad')),
          S.kv([
            ['Windows', `${m.OS || ''} ${m.DisplayVersion || ''} · build ${m.Build || ''}`],
            ['Máy', [m.Manufacturer, m.Model].filter(Boolean).join(' ')],
            ['CPU', `${m.Cpu} · ${m.Cores} nhân / ${m.Threads} luồng`],
            ['RAM', `${S.size(m.RamTotal)} · đang dùng ${ramUsed}%`],
            ['IP', (m.IPv4 || []).join(', ')],
            ['Domain', m.PartOfDomain ? m.Domain : 'Workgroup'],
            ['Khởi động', S.ago(m.BootTime)],
          ]),
          h('div.disks', (m.Disks || []).map((d) => {
            const used = d.Size ? (1 - d.Free / d.Size) * 100 : 0;
            return h('div.disk', h('div.disk-top', h('strong', d.Drive), h('span.muted', d.Label || ''), h('span.spacer'), h('span.num', `${S.size(d.Free)} trống / ${S.size(d.Size)}`)),
              h('div.meter', { class: used > 90 ? 'is-bad' : used > 75 ? 'is-warn' : '' }, h('span', { style: { width: used.toFixed(1) + '%' } })));
          })));
      }
      async function loadMachine(force) {
        if (machine && !force) { drawMachine(); return; }
        machine = null; drawMachine();
        try { machine = await S.call('winop', { op: 'system.info', args: {} }); } catch (e) { machine = { error: String(e) }; }
        if (view.isConnected) drawMachine();
      }

      async function loadTodo() {
        const items = [];
        const v = await S.call('files_verify').catch(() => null);
        if (v && v.rows.length) items.push(h('button.todo-item.is-bad', { type: 'button', on: { click: () => S.go('storage') } }, S.icon('warn', 18), h('span', `${v.rows.length} mục trong thư viện thiếu file hoặc sai dung lượng`), S.icon('chevron', 16)));
        const a = S.state.auto;
        if (a && a.phase === 2 && a.plan.length) items.push(h('button.todo-item.is-warn', { type: 'button', on: { click: () => S.showAutoPlan(a) } }, S.icon('download', 18), h('span', `${a.plan.length} bản cập nhật đang chờ xác nhận`), S.icon('chevron', 16)));
        const q = S.state.queue;
        if (q && q.items && q.items.some((i) => i.reboot)) items.push(h('div.todo-item.is-warn', S.icon('refresh', 18), h('span', 'Có bộ cài yêu cầu khởi động lại Windows')));
        if (!items.length) items.push(h('div.todo-ok', S.icon('check', 18), h('span', 'Thư viện đủ file, không có việc tồn đọng.')));
        if (view.isConnected) S.mount(todo, items);
      }

      async function loadRecent() {
        const rows = await S.call('history_list', { limit: 8 }).catch(() => []);
        if (!view.isConnected) return;
        S.mount(recent, rows.length ? h('ul.recent', rows.map((r) => h('li',
          h('span.dot', { class: r.ok ? 'is-ok' : r.cancelled ? 'is-warn' : 'is-bad' }),
          h('span.recent-name', r.name), h('span.sub', r.message || ''), h('span.spacer'), h('span.muted.num', S.ago(r.at)))))
          : S.empty('Chưa cài gì trên máy này', 'Chọn phần mềm ở trang Phần mềm rồi bấm Cài.'));
      }

      S.mount(todo, h('div.loading', S.spinner(), 'Đang kiểm tra…'));
      loadMachine(false); loadTodo(); loadRecent();
      S.psub('queue', S.debounce(() => { loadRecent(); loadTodo(); }, 800));
      S.psub('autoupdate', () => loadTodo());
    },
  };
})(window.SAI);
