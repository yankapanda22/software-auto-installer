/* Máy in, Mạng (ổ mạng + DNS), Bảo mật (Microsoft Defender), Trình duyệt (đặt lại profile). */
'use strict';
(function (S) {
  const h = S.h;
  const asList = (v) => (Array.isArray(v) ? v : v ? [v] : []).filter((x) => x && typeof x === 'object' && Object.keys(x).length);

  // =============================================================== Máy in
  S.pages.printers = {
    render(view) {
      const box = h('div');
      let drivers = [];
      view.append(S.header('Máy in', 'Máy in đã cài trên Windows. Thêm máy in mạng bằng địa chỉ IP.', [
        S.btn('Thêm máy in IP', () => add(), { icon: 'plus' }),
        S.btn('Mở Devices and Printers', () => S.run('open_tool', { name: 'printers' }), { kind: 'quiet', icon: 'link' }),
      ]), box);
      async function load() {
        S.mount(box, h('div.loading', S.spinner(), 'Đang đọc máy in…'));
        const list = await S.op('printer.list');
        drivers = asList(await S.call('winop', { op: 'printer.drivers', args: {} }).catch(() => []));
        if (!view.isConnected) return;
        // Lỗi đọc khác với "chưa có máy in": không được hiện trang trống như thể máy không có máy in.
        if (list === undefined) { S.mount(box, S.empty('Không đọc được danh sách máy in', 'Kiểm tra dịch vụ Print Spooler và quyền Administrator rồi thử lại.', S.btn('Thử lại', () => load(), { kind: 'ghost', icon: 'refresh' }))); return; }
        const rows = asList(list);
        const t = S.table({ key: 'Name', rows, sortKey: 'Name', columns: [
          { key: 'Name', label: 'Máy in', render: (p) => h('div', h('div.name', p.Name, p.Default ? S.badge('Mặc định', 'ok') : null, p.Shared ? S.badge('Chia sẻ', 'info') : null), h('div.sub', p.DriverName)) },
          { key: 'PortName', label: 'Cổng', width: '180px', render: (p) => h('span.num', p.PortName) },
          { key: 'act', label: '', width: '330px', align: 'right', sortable: false, render: (p) => h('div.row-acts',
            !p.Default ? S.btn('Đặt mặc định', () => run('printer.default', p, 'Đặt mặc định')) : null,
            S.btn('In trang thử', () => S.op('printer.testpage', { name: p.Name }, 'Đã gửi trang in thử.'), { kind: 'ghost' }),
            S.btn('', () => info(p), { kind: 'quiet', icon: 'info', title: 'Cấu hình giấy' }),
            S.btn('', () => run('printer.remove', p, 'Xóa máy in', true), { kind: 'quiet', icon: 'trash', title: 'Xóa máy in' })) },
        ], empty: S.empty('Chưa có máy in', 'Thêm máy in mạng bằng IP, hoặc cài driver máy in ở trang Driver.') });
        S.mount(box, t.el);
      }
      async function run(op, p, label, danger) {
        if (danger && !await S.confirm(label, `${label} "${p.Name}" khỏi Windows?`, label, true)) return;
        if (await S.op(op, { name: p.Name }, (m) => m) !== undefined) load();
      }
      async function info(p) {
        const c = await S.op('printer.config', { name: p.Name });
        const PRINT = { Portrait: 'Dọc', Landscape: 'Ngang', OneSided: 'Một mặt', TwoSidedLongEdge: 'Hai mặt (lật cạnh dài)', TwoSidedShortEdge: 'Hai mặt (lật cạnh ngắn)', Color: 'Màu', Monochrome: 'Đen trắng', Grayscale: 'Thang xám' };
        const tr = (v) => PRINT[v] || String(v || '').replace(/^ISO(A\d)$/, '$1').replace(/^NorthAmerica/, '');
        if (c) S.modal({ title: p.Name, body: S.kv([['Khổ giấy', tr(c.PaperSize)], ['Hướng', tr(c.Orientation)], ['In 2 mặt', tr(c.DuplexingMode)], ['Màu', tr(c.Color)], ['Khổ hỗ trợ', [].concat(c.Papers || []).join(', ')]]),
          footer: [S.btn('Mở cài đặt máy in của Windows', () => S.run('open_tool', { name: 'printers' }), { kind: 'ghost' })] });
      }
      async function add() {
        if (!drivers.length) { S.toast('Windows chưa có driver máy in nào. Cài driver máy in ở trang Driver trước.', 'warn'); return; }
        const v = await S.ask('Thêm máy in IP', [
          { key: 'name', label: 'Tên máy in', placeholder: 'Ví dụ: Canon tầng 2' },
          { key: 'ip', label: 'Địa chỉ IP', placeholder: '192.168.1.50' },
          { key: 'driver', label: 'Driver', options: drivers.length ? drivers.map((d) => [d.Name, d.Name]) : [['', 'Chưa có driver máy in nào']], hint: 'Chưa thấy driver? Cài driver máy in ở trang Driver trước.' },
        ], 'Thêm máy in');
        if (!v) return;
        if (await S.op('printer.add', v, 'Đã thêm máy in.') !== undefined) load();
      }
      load();
    },
  };

  // =============================================================== Mạng
  const dnsMem = { mode: '2', domain: '', suffixes: '', prefixes: '', limit: '300', result: null };
  let dnsBusy = false;
  S.pages.network = {
    render(view) {
      const drives = h('div');
      const dnsBox = h('div');
      view.append(S.header('Mạng', 'Ổ mạng dùng chung và kiểm tra tên miền.', [S.btn('Mở Network Connections', () => S.run('open_tool', { name: 'ncpa' }), { kind: 'quiet', icon: 'link' })]),
        S.panel('Ổ mạng', drives, [S.btn('Kết nối ổ mạng', () => map(), { icon: 'plus' })]),
        S.panel('Kiểm tra tên miền (DNS)', dnsBox));

      async function loadDrives() {
        S.mount(drives, h('div.loading', S.spinner(), 'Đang đọc…'));
        const raw = await S.op('network.list');
        if (!view.isConnected) return;
        if (raw === undefined) { S.mount(drives, S.empty('Không đọc được danh sách ổ mạng', 'Thử lại sau ít giây.', S.btn('Thử lại', () => loadDrives(), { kind: 'ghost', icon: 'refresh' }))); return; }
        const rows = asList(raw);
        S.mount(drives, S.table({ key: 'DeviceID', rows, columns: [
          { key: 'DeviceID', label: 'Ổ', width: '70px', render: (d) => h('strong', d.DeviceID) },
          { key: 'ProviderName', label: 'Đường dẫn', render: (d) => h('span.num', d.ProviderName) },
          { key: 'VolumeName', label: 'Tên', width: '200px' },
          { key: 'act', label: '', width: '120px', align: 'right', sortable: false, render: (d) => S.btn('Ngắt', async () => {
            if (await S.confirm('Ngắt ổ mạng', `Ngắt ổ ${d.DeviceID} (${d.ProviderName})?`, 'Ngắt', true) && await S.op('network.disconnect', { letter: d.DeviceID[0] }, 'Đã ngắt ổ mạng.') !== undefined) loadDrives();
          }, { kind: 'ghost' }) },
        ], empty: S.empty('Chưa có ổ mạng', 'Kết nối thư mục chia sẻ \\\\server\\share thành một ổ đĩa.') }).el);
      }
      async function map() {
        const v = await S.ask('Kết nối ổ mạng', [
          { key: 'share', label: 'Thư mục chia sẻ', placeholder: '\\\\server\\share' },
          { key: 'letter', label: 'Ký tự ổ', options: 'ZYXWVUTSRQPONMLKJIHGFED'.split('').map((l) => [l, l + ':']), value: 'Z' },
          { key: 'user', label: 'Tài khoản (tùy chọn)', placeholder: 'DOMAIN\\user' },
          { key: 'password', label: 'Mật khẩu', type: 'password' },
        ], 'Kết nối', 'Mật khẩu chỉ dùng cho lần kết nối này, app không lưu.');
        if (v && await S.op('network.map', v, 'Đã kết nối ổ mạng.') !== undefined) loadDrives();
      }

      function drawDns() {
        const st = dnsMem;
        const domain = S.input({ value: st.domain, placeholder: 'google hoặc google.com', onInput: (x) => { st.domain = x; }, onEnter: () => runDns() });
        const result = h('div.dns-result');
        S.mount(dnsBox,
          h('div.dns-form',
            S.field('Tên miền', domain),
            S.field('Tìm', S.select([['2', 'Cả đuôi và tên phụ'], ['1', 'Đuôi phía sau (google.gg)'], ['0', 'Tên phụ phía trước (www.google.com)']], st.mode, (x) => { st.mode = x; })),
            S.field('Giới hạn', S.select([['100', '100'], ['300', '300'], ['1000', '1000'], ['4000', '4000']], st.limit, (x) => { st.limit = x; })),
            h('div.dns-go', S.btn('Kiểm tra', () => runDns(), { kind: 'primary', icon: 'search' }))),
          h('details.more', h('summary', 'Tùy chỉnh danh sách đuôi / tên phụ'),
            h('div.grid-2',
              S.field('Đuôi (cách nhau bởi dấu cách)', S.input({ value: st.suffixes, multiline: true, rows: 3, placeholder: 'Để trống = danh sách có sẵn', onInput: (x) => { st.suffixes = x; } })),
              S.field('Tên phụ', S.input({ value: st.prefixes, multiline: true, rows: 3, placeholder: 'Để trống = danh sách có sẵn', onInput: (x) => { st.prefixes = x; } })))),
          result);
        drawDnsResult(result);
        async function runDns() {
          if (dnsBusy) return; // Enter lặp lại không chạy thêm lượt quét
          dnsBusy = true;
          try {
            S.mount(result, h('div.loading', S.spinner(), 'Đang hỏi DNS…'));
            st.result = await S.run('dns_run', { mode: Number(st.mode), domain: st.domain, suffixes: st.suffixes, prefixes: st.prefixes, limit: Number(st.limit) });
            drawDnsResult(result);
          } finally { dnsBusy = false; }
        }
      }
      function drawDnsResult(el) {
        const r = dnsMem.result;
        if (!r) { S.mount(el); return; }
        S.mount(el, h('p.upd-meta', `${r.hits.length} tên miền phản hồi trên ${r.tested} tên đã thử · ${(r.ms / 1000).toFixed(1)} giây`),
          S.table({ key: 'host', rows: r.hits, columns: [
            { key: 'host', label: 'Tên miền', render: (x) => h('span.name', x.host, x.wildcard ? S.badge('Bản ghi chung (wildcard)', 'warn') : null) },
            { key: 'stage', label: 'Loại', width: '140px', render: (x) => h('span.muted', x.stage) },
            { key: 'records', label: 'Địa chỉ', render: (x) => h('span.num', x.records.join(', ')) },
            { key: 'ms', label: 'Thời gian (ms)', width: '110px', align: 'right', render: (x) => h('span.num', String(x.ms)) },
          ], empty: S.empty('Không tên nào phản hồi') }).el);
      }
      loadDrives();
      drawDns();
    },
  };

  // =============================================================== Bảo mật
  S.pages.security = {
    render(view) {
      const box = h('div');
      view.append(S.header('Bảo mật', 'Microsoft Defender trên máy này.', [S.btn('Mở Windows Security', () => S.run('open_tool', { name: 'security' }), { kind: 'quiet', icon: 'link' })]), box);
      async function load() {
        S.mount(box, h('div.loading', S.spinner(), 'Đang đọc trạng thái Defender…'));
        const s = await S.call('winop', { op: 'security.status', args: {} }).catch((e) => ({ error: String(e) }));
        if (!view.isConnected) return;
        if (s.error) { S.mount(box, S.empty('Không đọc được Microsoft Defender', s.error + ' Có thể máy đang dùng phần mềm diệt virus khác.')); return; }
        const ex = [].concat(s.Exclusions || []).filter((x) => typeof x === 'string' && x);
        S.mount(box, h('div.cards-2',
          S.panel('Bảo vệ', [
            h('div.big-toggle', h('div', h('strong', 'Bảo vệ thời gian thực'), h('p.sub', s.IsTamperProtected ? 'Tamper Protection đang bật: Windows có thể chặn thay đổi này. Tắt Tamper Protection trong Windows Security nếu cần.' : 'Tắt tạm khi bộ cài bị chặn nhầm; nhớ bật lại sau khi cài xong.')),
              S.toggle(s.RealTimeProtectionEnabled, async (on) => {
                if (!on && !await S.confirm('Tắt bảo vệ thời gian thực', 'Máy sẽ không được quét virus tự động cho tới khi bật lại.', 'Tắt bảo vệ', true)) { load(); return; }
                await S.op('security.toggle', { enabled: on }, (m) => m); load();
              })),
            S.kv([['Diệt virus', s.AntivirusEnabled ? 'Đang bật' : 'Đang tắt'], ['Định nghĩa virus', `${s.SignatureVersion || '—'} · cập nhật ${S.ago(s.SignatureUpdated)}`], ['Quét nhanh gần nhất', S.ago(s.QuickScanEnd)]]),
            h('div.btn-row',
              S.btn('Cập nhật định nghĩa', () => S.op('security.update', {}, (m) => m).then(load), { kind: 'ghost', icon: 'download' }),
              S.btn('Quét nhanh', () => { S.toast('Đang quét nhanh, có thể mất vài phút…'); return S.op('security.quickscan', {}, (m) => m).then(load); }, { kind: 'ghost', icon: 'search' })),
          ]),
          S.panel('Thư mục loại trừ', [
            !s.ExclusionsReadable ? h('p.form-warn', 'Windows không cho đọc danh sách loại trừ (cần quyền Administrator).') : null,
            ex.length ? h('ul.plain-list', ex.map((p) => h('li', h('span.num', p), h('span.spacer'), S.btn('', async () => { if (await S.op('security.unexclude', { path: p }, (m) => m) !== undefined) load(); }, { kind: 'quiet', icon: 'x', title: 'Bỏ loại trừ' })))) : S.empty('Chưa loại trừ thư mục nào', 'Loại trừ thư mục kho bộ cài để Defender không xóa nhầm công cụ kích hoạt hoặc bộ cài đã sửa.'),
          ], [S.btn('Thêm thư mục', async () => {
            const p = await S.run('pick_folder', { title: 'Thư mục loại trừ khỏi Defender' });
            if (p && await S.confirm('Loại trừ khỏi Defender', `Defender sẽ không quét thư mục:\n${p}\nChỉ loại trừ thư mục bạn tin tưởng.`, 'Loại trừ', true) && await S.op('security.exclude', { paths: [p] }, (m) => m) !== undefined) load();
          }, { icon: 'plus' })])));
      }
      load();
    },
  };

  // =============================================================== Trình duyệt
  S.pages.browsers = {
    render(view) {
      const box = h('div');
      view.append(S.header('Trình duyệt', 'Đặt lại profile Chrome / Edge / Brave khi trình duyệt lỗi, chậm hoặc bị cài tiện ích lạ. Profile cũ được giữ lại, không bị xóa.', [
        S.btn('Đọc lại', () => load(), { kind: 'ghost', icon: 'refresh' })]), box);
      async function load() {
        S.mount(box, h('div.loading', S.spinner(), 'Đang đọc profile trình duyệt…'));
        const list = await S.run('browser_list');
        if (!view.isConnected) return;
        if (!list) { S.mount(box, S.empty('Không đọc được profile trình duyệt', 'Bấm "Đọc lại" để thử lại.')); return; }
        S.mount(box, h('div.cards-3', list.map((b) => S.panel(b.name, [
          h('div.browser-state', b.exists ? S.badge('Có profile', 'ok') : S.badge('Chưa có profile', 'muted'), b.running ? S.badge('Đang mở', 'warn') : null),
          h('p.sub.path', b.path),
          b.backups.length ? h('p.sub', `${b.backups.length} bản profile cũ · mới nhất ${S.time(b.backups[0].at)}`) : h('p.sub', 'Chưa có bản profile cũ.'),
          h('div.btn-row',
            S.btn('Đặt lại profile', async () => {
              if (await S.confirm(`Đặt lại ${b.name}`, `${b.name} sẽ mở như mới cài (mất tab, tiện ích, đăng nhập đang lưu trong profile).\nProfile hiện tại được đổi tên và giữ nguyên cạnh thư mục gốc, có thể khôi phục lại.`, 'Đặt lại', true))
                if (await S.run('browser_action', { name: b.name, action: 'reset' }, (m) => m) !== undefined) load();
            }, { kind: 'ghost', disabled: !b.exists || b.running, title: b.running ? 'Đóng trình duyệt trước' : '' }),
            S.btn('Khôi phục bản cũ', async () => {
              if (await S.confirm(`Khôi phục ${b.name}`, 'Đưa profile cũ gần nhất trở lại. Profile đang dùng được giữ thành một bản cũ khác.', 'Khôi phục'))
                if (await S.run('browser_action', { name: b.name, action: 'restore' }, (m) => m) !== undefined) load();
            }, { kind: 'quiet', disabled: !b.backups.length || b.running })),
        ]))));
      }
      load();
    },
  };
})(window.SAI);
