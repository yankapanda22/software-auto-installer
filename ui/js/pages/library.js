/* Thư viện Phần mềm / Driver / Add-in: nhóm, tìm kiếm, chọn nhiều, cài hàng loạt, quy trình, bộ cài. */
'use strict';
(function (S) {
  const h = S.h;
  const KINDS = {
    software: { title: 'Phần mềm', noun: 'ứng dụng', updates: 'sw', exts: ['exe', 'msi', 'msix', 'appx', 'msixbundle', 'appxbundle', 'zip'] },
    driver: { title: 'Driver', noun: 'driver', updates: 'drv', exts: ['exe', 'msi', 'inf', 'zip'] },
    addin: { title: 'Add-in', noun: 'add-in', updates: null, exts: ['exe', 'msi', 'zip', 'xll', 'xlam', 'vsto'] },
  };
  const FILTERS = [['all', 'Tất cả'], ['installed', 'Đã cài'], ['missing', 'Chưa cài'], ['auto', 'Tự động (Auto)'], ['manual', 'Thủ công'], ['broken', 'Thiếu file']];
  const mem = {}; // giữ bộ lọc khi quay lại trang

  function libraryPage(kind) {
    const K = KINDS[kind];
    return {
      render(view) {
        const st = mem[kind] = mem[kind] || { tab: 'library', group: '', query: '', filter: 'all' };
        let data = { rows: [], groups: [], presets: [] };
        let upd = null; // driver: kết quả cập nhật theo libId
        let updView = null, hwView = null; // dựng một lần mỗi lần mở trang (tránh nhân đôi đăng ký sự kiện)
        let loadSeq = 0;
        let updFailed = false;
        const selected = new Set();

        const head = h('div');
        const body = h('div');
        view.appendChild(head);
        view.appendChild(body);

        function headerActions() {
          const acts = [
            S.btn('Thêm file', () => addFiles(), { icon: 'plus' }),
            S.btn('Thêm thư mục', () => addFolder(), { kind: 'ghost', icon: 'folder', title: 'Thêm cả thư mục (driver INF, bộ cài nhiều file)' }),
          ];
          if (K.updates) acts.push(S.btn('Cập nhật tất cả', () => S.startAutoUpdate(), { kind: 'ghost', icon: 'download', title: 'Kiểm tra mọi nguồn, hỏi một lần rồi tự tải, cài và thay bộ cài thư viện' }));
          return acts;
        }
        function sub() {
          const n = data.rows.length;
          const inst = data.rows.filter((r) => r.installed).length;
          const scan = data.scanning ? 'đang đọc phần mềm trên máy…' : data.scannedAt ? `đọc phần mềm trên máy ${S.ago(data.scannedAt)}` : 'chưa đọc phần mềm trên máy';
          return `${n} ${K.noun} trong thư viện · ${inst} đã cài · ${scan}`;
        }
        function drawHead() {
          S.mount(head, S.header(K.title, sub(), headerActions()),
            kind === 'software' ? S.tabs([['library', 'Thư viện', data.rows.length], ['updates', 'Cập nhật miễn phí']], st.tab, (t) => { st.tab = t; draw(); }) : null);
        }

        async function load() {
          const seq = ++loadSeq;
          const out = await S.run('library_list', { kind });
          // Bỏ kết quả cũ (lệnh sau đã về trước) hoặc khi đã rời trang.
          if (!out || seq !== loadSeq || !view.isConnected) return;
          data = out;
          if (kind === 'driver') loadUpdates();
          // Chỉ vẽ lại bảng: không dựng lại ô tìm kiếm (giữ con trỏ khi đang gõ).
          if (tableBox && tableBox.isConnected) { drawHead(); drawGroups(); drawTable(); } else draw();
        }
        async function loadUpdates() {
          const u = await S.call('updates_list', { group: 'drv' }).catch(() => null);
          if (!view.isConnected) return;
          if (!u) { updFailed = true; if (st.tab === 'library') drawTable(); return; }
          updFailed = false;
          upd = {};
          for (const e of u.entries) if (e.libId) upd[e.libId] = e;
          if (st.tab === 'library') drawTable();
        }

        // ---------- lọc ----------
        function visibleRows() {
          const q = S.fold(st.query);
          return data.rows.filter((r) => {
            if (st.group && r.group !== st.group) return false;
            if (st.filter === 'installed' && !r.installed) return false;
            if (st.filter === 'missing' && r.installed) return false;
            if (st.filter === 'auto' && r.mode !== 'Auto') return false;
            if (st.filter === 'manual' && r.mode === 'Auto') return false;
            if (st.filter === 'broken' && r.exists) return false;
            if (q && !S.fold(r.name + ' ' + r.group + ' ' + r.installedName + ' ' + r.notes).includes(q)) return false;
            return true;
          });
        }

        // ---------- vẽ ----------
        let tableBox, groupBox, actionBar, table;
        function draw() {
          drawHead();
          if (kind === 'software' && st.tab === 'updates') {
            tableBox = null;
            if (updView) { if (!updView.isConnected) { S.mount(body, updView); updView.reload(); } } else S.mount(body, updView = S.updatesView('sw'));
            return;
          }
          tableBox = h('div.lib-table');
          groupBox = h('nav.groups', { 'aria-label': 'Nhóm' });
          actionBar = h('div.selbar');
          const search = S.input({ placeholder: `Tìm ${K.noun}…`, value: st.query, onInput: S.debounce((v) => { st.query = v; drawTable(); }, 120) });
          search.type = 'search';
          const presetSel = data.presets.length ? S.select([['', 'Chọn theo bộ cài…'], ...data.presets.map((p) => [p.id, `${p.name} (${p.ids.length})`])], '', (id) => {
            const p = data.presets.find((x) => x.id === id);
            if (p) { selected.clear(); p.ids.forEach((x) => selected.add(x)); st.group = ''; st.filter = 'all'; drawGroups(); drawTable(); }
          }) : null;
          const toolbar = h('div.toolbar', h('div.search', S.icon('search', 16), search),
            S.select(FILTERS, st.filter, (v) => { st.filter = v; drawTable(); }), presetSel);
          S.mount(body, h('div.lib', groupBox, h('div.lib-main', toolbar, actionBar, tableBox)),
            kind === 'driver' ? (hwView || (hwView = S.hardwareDrivers())) : null);
          drawGroups();
          drawTable();
        }

        function drawGroups() {
          const counts = {};
          data.rows.forEach((r) => { counts[r.group] = (counts[r.group] || 0) + 1; });
          const groups = data.groups.filter((g) => counts[g]);
          // Chỉ 1 nhóm thì bỏ cột nhóm, nhường chỗ cho bảng.
          groupBox.hidden = groups.length <= 1 && !st.group;
          groupBox.parentElement.classList.toggle('no-groups', groupBox.hidden);
          const item = (g, label, n) => h('button.group', { type: 'button', class: st.group === g ? 'is-active' : '', on: { click: () => { st.group = g; drawGroups(); drawTable(); } } },
            h('span.group-name', label), h('span.group-count', String(n)));
          S.mount(groupBox, h('div.groups-title', 'Nhóm'), item('', 'Tất cả', data.rows.length), groups.map((g) => item(g, g, counts[g])));
        }

        function statusCell(r) {
          // Chỉ 2 trạng thái: số phiên bản đã cài (xanh) hoặc "Chưa cài".
          return r.installed ? h('span.ver.is-ok', { title: r.installedName || r.installed }, r.installed) : h('span.ver.is-none', 'Chưa cài');
        }
        function extLabel(e) {
          e = String(e || '').toUpperCase();
          if (e.startsWith('PORTABLE')) return 'ZIP';
          if (e === 'REFERENCE_FOLDER') return 'DIR';
          return e ? e.slice(0, 4) : '—';
        }
        function nameCell(r) {
          return h('div.name-cell',
            h('span.ext', { class: 'ext-' + (r.ext || '').toLowerCase(), title: String(r.ext || '').replace(/_/g, ' ') }, extLabel(r.ext)),
            h('div', h('div.name', r.name, !r.exists ? S.badge('Thiếu file', 'bad') : null, r.online ? S.badge('Cài online', 'muted') : null),
              h('div.sub', { title: r.path }, st.group ? (r.notes ? r.notes.split('\n')[0] : r.path) : r.group + (r.notes ? ' · ' + r.notes.split('\n')[0] : ''))));
        }
        function columns() {
          const rowsNow = data.rows;
          const hasVersion = rowsNow.some((r) => r.version);
          const cols = [
            { key: 'name', label: 'Tên', render: nameCell },
            { key: 'installed', label: 'Trên máy', width: '130px', render: statusCell, sort: (r) => r.installed ? 1 : 0 },
          ];
          if (hasVersion && kind !== 'driver') cols.push({ key: 'version', label: 'Bản thư viện', width: '140px', render: (r) => r.version ? h('span.ver', { title: r.version }, r.version) : h('span.muted', '—') });
          if (kind === 'driver') {
            // Gộp "Bản thư viện" vào cột này để cột Tên không bị ép quá hẹp.
            cols.push({ key: 'latest', label: 'Thư viện → mới nhất', width: '190px', sortable: false, render: (r) => {
              const e = upd && upd[r.id];
              if (!e) return h('span.muted', upd ? (r.version || '—') : updFailed ? 'Không đọc được' : '…');
              return h('span.upd', S.badge(e.status, ['muted', 'ok', 'bad', 'warn', 'info'][e.tone] || 'muted'),
                e.latest || r.version ? h('small.ver', (r.version || '—') + ' → ' + (e.latest || '—')) : null,
                e.error ? h('small.is-bad', { title: e.error }, 'Lỗi: ' + e.error.slice(0, 40)) : null,
                !e.error && e.libNote ? h('small.muted', { title: e.libNote }, e.libNote.slice(0, 50) + (e.libNote.length > 50 ? '…' : '')) : null,
                e.downloading && !e.error ? S.progressBlock(e.key, e.progress) : null,
                S.updateButtons ? S.updateButtons(e, () => S.pub('updates')) : null);
            } });
          }
          cols.push(
            { key: 'mode', label: 'Cách cài', width: '104px', render: (r) => r.mode === 'Auto'
              ? h('span.mode.is-auto', { title: (r.steps ? r.steps + ' bước ghi' : '') + (r.args ? ' · tham số ' + r.args : '') }, 'Tự động')
              : h('span.mode', 'Thủ công') },
            { key: 'size', label: 'Dung lượng', width: '104px', align: 'right', render: (r) => h('span.num', r.sizeText || '—') },
            { key: 'act', label: '', width: '112px', sortable: false, align: 'right', render: (r) => h('div.row-acts',
              S.btn('', () => installDialog([r.id]), { icon: 'play', kind: 'quiet', title: 'Cài ' + r.name, disabled: !r.installable || !r.exists }),
              S.btn('', () => S.workflowDialog(r.id, load), { icon: 'edit', kind: 'quiet', title: 'Quy trình cài' }),
              S.btn('', () => S.run('open_path', { path: r.path, select: true }), { icon: 'folder', kind: 'quiet', title: 'Mở thư mục chứa', disabled: !r.exists })) });
          return cols;
        }

        function drawTable() {
          if (!tableBox) return;
          const rows = visibleRows();
          const empty = data.rows.length
            ? S.empty('Không có mục khớp bộ lọc', 'Xóa từ khóa tìm kiếm hoặc chọn nhóm "Tất cả".')
            : S.empty(`Thư viện chưa có ${K.noun}`, 'Thêm bộ cài (.exe, .msi, .zip…) hoặc kéo thả file vào cửa sổ này.', S.btn('Thêm file', () => addFiles(), { kind: 'primary', icon: 'plus' }));
          table = S.table({ columns: columns(), rows, selectable: true, selected, empty, sortKey: st.sortKey || 'name', sortDir: st.sortDir || 1, keepHidden: true,
            onSort: (k, d) => { st.sortKey = k; st.sortDir = d; },
            onSelect: () => drawActions(), onOpen: (r) => S.workflowDialog(r.id, load),
            rowClass: (r) => (!r.exists ? 'is-broken' : '') });
          S.mount(tableBox, table.el);
          drawActions();
        }

        function drawActions() {
          const ids = [...selected].filter((id) => data.rows.some((r) => r.id === id));
          if (!ids.length) { S.mount(actionBar); actionBar.classList.remove('is-on'); return; }
          actionBar.classList.add('is-on');
          const one = ids.length === 1 ? data.rows.find((r) => r.id === ids[0]) : null;
          S.mount(actionBar,
            h('strong.sel-count', `Đã chọn ${ids.length}` + (hiddenCount(ids) ? ` (${hiddenCount(ids)} mục đang bị bộ lọc ẩn)` : '')),
            S.btn(`Cài ${ids.length} mục`, () => installDialog(ids), { kind: 'primary', icon: 'play' }),
            one ? S.btn('Quy trình', () => S.workflowDialog(one.id, load), { kind: 'ghost', icon: 'edit' }) : null,
            one ? S.btn('Sửa thông tin', () => editItem(one), { kind: 'ghost', icon: 'tag' }) : null,
            S.btn('Đổi nhóm', () => moveGroup(ids), { kind: 'ghost', icon: 'layers' }),
            S.btn('Lưu thành bộ cài', () => savePreset(ids), { kind: 'ghost', icon: 'list' }),
            S.btn('Sắp xếp vào kho', () => arrange(ids), { kind: 'ghost', icon: 'archive', title: 'Chuyển file vào thư mục kho theo nhóm (kiểm tra SHA256 trước khi xóa nguồn)' }),
            h('span.spacer'),
            S.btn('Xóa', () => remove(ids), { kind: 'danger-ghost', icon: 'trash' }),
            S.btn('', () => { selected.clear(); drawTable(); }, { kind: 'quiet', icon: 'x', title: 'Bỏ chọn' }));
        }

        function hiddenCount(ids) { const vis = new Set(visibleRows().map((r) => r.id)); return ids.filter((id) => !vis.has(id)).length; }
        /** Tên các mục (tối đa 8) để hộp xác nhận nói rõ sẽ tác động vào mục nào, kể cả mục đang bị bộ lọc ẩn. */
        function namesOf(ids) {
          const n = ids.map((id) => (data.rows.find((r) => r.id === id) || {}).name).filter(Boolean);
          return n.slice(0, 8).map((x) => '• ' + x).join('\n') + (n.length > 8 ? `\n… và ${n.length - 8} mục khác` : '');
        }

        // ---------- thao tác ----------
        async function add(paths) {
          if (!paths || !paths.length) return;
          const n = await S.run('library_add', { kind, paths });
          if (n !== undefined) { S.toast(n ? `Đã thêm ${n} ${K.noun}.` : 'Các mục này đã có trong thư viện.'); load(); S.refreshCounts(); }
        }
        async function addFiles() {
          const paths = await S.run('pick_files', { title: `Thêm ${K.noun} vào thư viện`, filters: [[`Bộ cài ${K.noun}`, K.exts]], multiple: true });
          add(paths);
        }
        async function addFolder() {
          const p = await S.run('pick_folder', { title: 'Chọn thư mục để thêm' });
          if (p) add([p]);
        }
        async function editItem(r) {
          const v = await S.ask('Sửa thông tin', [
            { key: 'display', label: 'Tên hiển thị', value: r.name },
            { key: 'detect', label: 'Tên nhận diện trên máy', value: r.detect, placeholder: 'Để trống = tự nhận diện', hint: 'Một đoạn tên như Windows ghi trong "Apps & features", dùng khi app tự nhận diện sai.' },
            { key: 'notes', label: 'Ghi chú', value: r.notes, multiline: true, rows: 4 },
          ]);
          if (v && await S.run('library_update_item', { id: r.id, display: v.display, detect: v.detect, notes: v.notes }, 'Đã lưu thông tin.') !== undefined) load();
        }
        async function moveGroup(ids) {
          const v = await S.ask('Đổi nhóm', [{ key: 'name', label: 'Nhóm', value: st.group || (data.rows.find((r) => r.id === ids[0]) || {}).group || '', placeholder: 'Tên nhóm mới hoặc có sẵn', hint: 'Nhóm có sẵn: ' + data.groups.slice(0, 12).join(', ') + (data.groups.length > 12 ? '…' : '') }], 'Chuyển nhóm');
          if (!v) return;
          const r = await S.run('library_set_group', { kind, ids, name: v.name }, `Đã chuyển ${ids.length} mục sang nhóm "${v.name.trim()}".`);
          if (r !== undefined) load();
        }
        async function savePreset(ids) {
          const v = await S.ask('Lưu thành bộ cài', [{ key: 'name', label: 'Tên bộ cài', placeholder: 'Ví dụ: Máy văn phòng' }], 'Lưu bộ cài', 'Bộ cài giúp chọn lại nhanh nhóm phần mềm hay cài cùng nhau.');
          if (!v) return;
          if (await S.run('preset_save', { id: null, name: v.name, ids }, 'Đã lưu bộ cài.') !== undefined) load();
        }
        async function arrange(ids) {
          if (!await S.confirm('Sắp xếp vào kho', `Chuyển file của ${ids.length} mục vào thư mục kho, theo nhóm:\n${namesOf(ids)}\nFile nguồn chỉ bị xóa sau khi bản sao khớp SHA256 và thư viện đã lưu. Trùng tên khác nội dung sẽ được đặt tên mới.`, 'Sắp xếp')) return;
          const rep = await S.run('files_arrange', { ids });
          if (rep) {
            S.toast(`Đã chuyển ${rep.succeeded} mục, bỏ qua ${rep.skipped} mục đã đúng chỗ.` + (rep.errors.length ? ` Lỗi: ${rep.errors.join('; ')}` : ''), rep.errors.length ? 'error' : null);
            load();
          }
        }
        function remove(ids) {
          const run = async (deleteFiles) => {
            m.close();
            const r = await S.run('library_remove', { ids, deleteFiles });
            if (r === undefined) return;
            selected.clear();
            S.toast(`Đã xóa ${r.removed} mục khỏi thư viện.`);
            if (r.kept.length) S.toast(`Giữ lại file của: ${r.kept.join(', ')} (nằm ngoài kho hoặc mục khác đang dùng).`, 'warn');
            if (r.failed.length) S.toast(`Chưa xóa được file: ${r.failed.join('; ')}`, 'error');
            load(); S.refreshCounts();
          };
          const m = S.modal({
            title: `Xóa ${ids.length} mục`, wide: true,
            body: h('div.prose', h('p', namesOf(ids).split('\n').map((l) => h('div', l))),
              h('p', 'Chỉ xóa khỏi thư viện: file bộ cài trên ổ đĩa vẫn được giữ nguyên.'),
              h('p', 'Xóa cả bộ cài: file trong kho được đưa vào Thùng rác (ổ mạng hoặc USB không có Thùng rác sẽ xóa hẳn).')),
            footer: [S.btn('Hủy', () => m.close(), { kind: 'ghost' }),
              S.btn('Chỉ xóa khỏi thư viện', () => run(false), { kind: 'primary' }),
              S.btn('Xóa cả bộ cài', () => run(true), { kind: 'danger', icon: 'trash' })],
          });
        }

        async function installDialog(ids) {
          const rows = ids.map((id) => data.rows.find((r) => r.id === id)).filter(Boolean);
          const blocked = rows.filter((r) => !r.installable || !r.exists);
          const ok = rows.filter((r) => r.installable && r.exists);
          if (!ok.length) { S.toast('Các mục đã chọn không cài được (thiếu file hoặc chỉ dùng để lưu trữ).', 'error'); return; }
          const set = S.state.settings;
          const opts = { stopOnError: !!set.StopOnError, createShortcut: set.CreateShortcut !== false, launchAfterInstall: !!set.LaunchAfterInstall };
          const keys = {};
          const list = h('ol.install-list', ok.map((r) => h('li',
            h('div.install-name', r.name, h('span.muted', r.mode === 'Auto' ? ' · tự động' : ' · thủ công (bạn bấm tiếp trong bộ cài)')),
            r.needsKey ? S.input({ placeholder: 'Key bản quyền (nếu bộ cài hỏi)', onInput: (v) => { keys[r.id] = v; } }) : null)));
          const m = S.modal({
            title: `Cài ${ok.length} ${K.noun}`, wide: true, sticky: true,
            body: [
              h('p.form-note', 'Các mục được cài lần lượt theo thứ tự dưới đây. Theo dõi tiến độ ở dải hàng đợi cuối màn hình.'),
              list,
              blocked.length ? h('p.form-warn', `Bỏ qua ${blocked.length} mục không cài được: ${blocked.map((r) => r.name).join(', ')}`) : null,
              h('div.opts',
                S.check(opts.createShortcut, (v) => { opts.createShortcut = v; }, 'Tạo shortcut ngoài Desktop'),
                S.check(opts.launchAfterInstall, (v) => { opts.launchAfterInstall = v; }, 'Mở app sau khi cài'),
                S.check(opts.stopOnError, (v) => { opts.stopOnError = v; }, 'Dừng cả hàng đợi khi một mục lỗi')),
            ],
            footer: [S.btn('Hủy', () => m.close(), { kind: 'ghost' }), S.btn(`Bắt đầu cài ${ok.length} mục`, async () => {
              const q = await S.run('queue_start', { ids: ok.map((r) => r.id), keys, options: opts });
              if (q) { S.state.queue = q; S.renderDock(); m.close(); selected.clear(); drawTable(); }
            }, { kind: 'primary', icon: 'play' })],
          });
        }

        // ---------- sự kiện ----------
        S.psub('installed', () => load());
        S.psub('library', () => load());
        S.psub('queue', (q) => { if (!q.running) load(); });
        if (kind === 'driver') S.psub('updates', S.debounce(loadUpdates, 400));
        S.psub('drop', async (paths) => {
          if (!paths.length) return;
          if (await S.confirm(`Thêm vào ${K.title}`, `Thêm ${paths.length} mục vừa kéo thả vào thư viện ${K.title.toLowerCase()}?\n${paths.slice(0, 6).join('\n')}${paths.length > 6 ? '\n…' : ''}`, 'Thêm vào thư viện')) add(paths);
        });

        drawHead();
        S.mount(body, h('div.loading', S.spinner(), 'Đang tải thư viện…'));
        load();
        S.call('installed_refresh').catch(() => {});
        if (kind === 'driver') S.call('updates_list', { group: 'drv' }).then((u) => { if (u && !u.devicesLoaded && !u.scanning) S.call('updates_scan_devices'); }).catch(() => {});
      },
    };
  }

  S.pages.software = libraryPage('software');
  S.pages.driver = libraryPage('driver');
  S.pages.addin = libraryPage('addin');
})(window.SAI);
