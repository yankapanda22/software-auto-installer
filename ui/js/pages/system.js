/* Hệ thống: Windows, nguồn & bộ nhớ ảo, icon Desktop, điểm khôi phục, bản quyền, domain, Sysprep. */
'use strict';
(function (S) {
  const h = S.h;
  const ICONS = [
    ['{20D04FE0-3AEA-1069-A2D8-08002B30309D}', 'This PC'],
    ['{645FF040-5081-101B-9F08-00AA002F954E}', 'Thùng rác'],
    ['{59031a47-3f72-44a7-89c5-5595fe6b30ee}', 'Thư mục người dùng'],
    ['{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}', 'Network'],
    ['{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}', 'Control Panel'],
  ];
  const list = (v) => [].concat(v || []).filter((x) => x !== null && x !== undefined && !(typeof x === 'object' && !Object.keys(x).length));

  S.pages.system = {
    render(view) {
      const grid = h('div.cards-2');
      view.append(S.header('Hệ thống', 'Thiết lập Windows hay dùng khi chuẩn bị máy. Mọi thay đổi đều hỏi lại trước khi áp dụng.', [
        S.btn('Đọc lại', () => load(), { kind: 'ghost', icon: 'refresh' }),
        S.btn('Mở System Properties', () => S.run('open_tool', { name: 'sysdm' }), { kind: 'quiet', icon: 'link' })]), grid);

      async function load() {
        S.mount(grid, h('div.loading', S.spinner(), 'Đang đọc cấu hình Windows…'));
        let s, icons;
        try { s = await S.call('winop', { op: 'system.status', args: {} }); } catch (e) { S.mount(grid, S.empty('Không đọc được cấu hình Windows', String(e))); return; }
        icons = await S.call('winop', { op: 'system.icons.read', args: {} }).catch(() => ({ Selected: [] }));
        if (!view.isConnected) return;
        const selected = new Set(list(icons && icons.Selected));
        const pf = list(s.Pagefiles);
        const pagefile = { mode: s.AutomaticPagefile ? 'auto' : pf.length ? 'custom' : 'off', initial: (pf[0] && pf[0].InitialSize) || 4096, maximum: (pf[0] && pf[0].MaximumSize) || 8192 };
        const pfBox = h('div');
        const drawPf = () => S.mount(pfBox,
          S.field('Bộ nhớ ảo (pagefile)', S.select([['auto', 'Windows tự quản lý'], ['custom', 'Tự đặt dung lượng'], ['off', 'Tắt pagefile']], pagefile.mode, (v) => { pagefile.mode = v; drawPf(); })),
          pagefile.mode === 'custom' ? h('div.grid-2',
            S.field('Ban đầu (MB)', S.input({ type: 'number', value: pagefile.initial, onInput: (v) => { pagefile.initial = v; } })),
            S.field('Tối đa (MB)', S.input({ type: 'number', value: pagefile.maximum, onInput: (v) => { pagefile.maximum = v; } }))) : null,
          S.btn('Lưu pagefile', async () => {
            if (pagefile.mode === 'off' && !await S.confirm('Tắt pagefile', 'Tắt bộ nhớ ảo có thể làm app nặng bị đóng khi hết RAM. Cần khởi động lại Windows.', 'Tắt pagefile', true)) return;
            await S.op('system.pagefile', { mode: pagefile.mode, initial: Number(pagefile.initial), maximum: Number(pagefile.maximum) }, (m) => m);
          }, { kind: 'ghost' }));
        drawPf();

        S.mount(grid,
          S.panel('Windows', [
            S.kv([['Phiên bản', `${s.WindowsProductName} (${s.WindowsEditionID})`], ['Build', `${s.WindowsDisplayVersion} · ${s.WindowsBuild}`], ['Tên máy', s.ComputerName],
              ['Windows Insider', s.InsiderRegistered ? `Đã tham gia · ${s.InsiderBranch || s.InsiderRing || s.InsiderContent}` : 'Chưa tham gia'],
              s.InsiderPolicy && s.InsiderPolicy.Blocked ? ['Chính sách', 'Insider bị chặn: ' + list(s.InsiderPolicy.Reasons).join(', ')] : null]),
            h('div.btn-row',
              S.btn('Ẩn chữ build ở góc màn hình', () => S.op('system.watermark', { hidden: true }, (m) => m), { kind: 'ghost' }),
              S.btn('Hiện lại', () => S.op('system.watermark', { hidden: false }, (m) => m), { kind: 'quiet' }),
              S.btn('Windows Insider', () => S.run('open_tool', { name: 'insider' }), { kind: 'quiet', icon: 'link' }),
              S.btn('Windows Update', () => S.run('open_tool', { name: 'update' }), { kind: 'quiet', icon: 'link' })),
          ]),
          S.panel('Nguồn & bộ nhớ', [
            h('div.big-toggle', h('div', h('strong', 'Hibernation (ngủ đông)'), h('p.sub', s.Hiberfile ? 'File hiberfil.sys đang chiếm dung lượng ổ C.' : 'Tắt để tiết kiệm dung lượng ổ C (bằng khoảng RAM).')),
              S.toggle(s.Hibernation, async (on) => { await S.op('system.hibernate', { enabled: on }, (m) => m); load(); })),
            pfBox,
          ]),
          S.panel('Icon trên Desktop', [
            h('div.check-grid', ICONS.map(([id, label]) => S.check(selected.has(id), (v) => { if (v) selected.add(id); else selected.delete(id); }, label))),
            S.btn('Áp dụng', () => S.op('system.icons', { selected: [...selected] }, (m) => m), { kind: 'ghost', icon: 'check' }),
          ]),
          restorePanel(),
          activationPanel(),
          domainPanel(s),
          S.panel('Sysprep', [
            h('p.sub', 'Chuẩn bị Windows để nhân bản: xóa thông tin riêng của máy, khi khởi động lại sẽ vào màn hình thiết lập ban đầu (OOBE). Máy sẽ tắt khi xong.'),
            S.btn('Chạy Sysprep…', async () => {
              const v = await S.ask('Chạy Sysprep', [{ key: 'confirm', label: 'Nhập SYSPREP để xác nhận' }], 'Chạy Sysprep', 'Chỉ làm trên máy mẫu dùng để tạo image. Không thể hoàn tác.');
              if (v) await S.op('system.sysprep', { confirm: v.confirm }, (m) => m);
            }, { kind: 'danger-ghost' }),
          ], null, 'is-danger'));
      }

      function restorePanel() {
        const box = h('div');
        const loadPoints = async () => {
          S.mount(box, h('div.loading', S.spinner(), 'Đang đọc…'));
          let raw;
          try { raw = await S.call('winop', { op: 'system.restorepoints', args: {} }); } catch (e) { S.mount(box, h('p.form-warn', 'Không đọc được điểm khôi phục: ' + e)); return; }
          const pts = list(raw);
          S.mount(box, pts.length ? h('ul.plain-list', pts.slice(-6).reverse().map((p) => h('li', h('span', p.Description), h('span.spacer'), h('span.muted.num', S.time(p.CreationTime))))) : h('p.sub', 'Chưa có điểm khôi phục (hoặc System Protection đang tắt).'));
        };
        loadPoints();
        return S.panel('Điểm khôi phục & sao lưu', [box, h('div.btn-row',
          S.btn('Tạo điểm khôi phục', async () => {
            const v = await S.ask('Tạo điểm khôi phục', [{ key: 'name', label: 'Mô tả', value: 'Trước khi cài phần mềm' }], 'Tạo');
            if (v) { S.toast('Đang tạo điểm khôi phục…'); await S.op('system.restorepoint', { name: v.name }, (m) => m); loadPoints(); }
          }, { kind: 'ghost', icon: 'plus' }),
          S.btn('Mở System Restore', () => S.run('open_tool', { name: 'rstrui' }), { kind: 'quiet', icon: 'link' }),
          S.btn('Sao lưu image hệ thống…', async () => {
            const v = await S.ask('Sao lưu image (wbadmin)', [{ key: 'drive', label: 'Ổ lưu bản sao', value: 'D:', hint: 'Phải khác ổ Windows. Có thể mất rất lâu.' }], 'Bắt đầu sao lưu');
            if (v) { S.toast('Đang sao lưu image hệ thống… đừng tắt máy.'); await S.op('system.backup', { drive: v.drive.trim().toUpperCase() }, (m) => m); }
          }, { kind: 'quiet' }))]);
      }

      function activationPanel() {
        const box = h('div', h('p.sub', 'Xem 5 ký tự cuối của key Windows đang dùng và các key từng kích hoạt trên máy (đọc nhật ký Windows, không hiện key đầy đủ).'));
        return S.panel('Bản quyền Windows', box, [S.btn('Xem', async () => {
          S.mount(box, h('div.loading', S.spinner(), 'Đang đọc nhật ký kích hoạt…'));
          const a = await S.op('system.activation.history');
          if (!a) { S.mount(box, h('p.form-warn', 'Không đọc được nhật ký kích hoạt. Bấm "Xem" để thử lại.')); return; }
          const lic = list(a.Licenses), hist = list(a.KeyHistory);
          S.mount(box,
            h('h3', 'Đang dùng'), lic.length ? h('ul.plain-list', lic.map((l) => h('li', h('span.num', '•••••-' + l.PartialProductKey), h('span.spacer'), h('span.muted', l.ProductKeyChannel)))) : h('p.sub', 'Windows chưa kích hoạt.'),
            h('h3', 'Từng kích hoạt'), hist.length ? h('ul.plain-list', hist.map((k) => h('li', h('span.num', '•••••-' + k.PartialProductKey), h('span.muted', k.ProductKeyChannel), h('span.spacer'), h('span.muted.num', `${S.time(k.FirstSeenAt)} → ${S.time(k.LastSeenAt)}`)))) : h('p.sub', 'Không có trong nhật ký.'),
            list(a.Warnings).map((w) => h('p.form-warn', w)));
        }, { kind: 'ghost' })]);
      }

      function domainPanel(s) {
        const box = h('div');
        S.mount(box, S.kv([['Trạng thái', s.Joined ? `Đã vào domain ${s.Domain}` : `Workgroup (${s.Domain})`]]));
        S.call('winop', { op: 'domain.status', args: {} }).then((d) => {
          box.appendChild(S.kv([['Microsoft Entra (Azure AD)', d.AzureAdJoined ? 'Đã join' : 'Chưa'], ['Workplace', d.WorkplaceJoined ? 'Đã đăng ký' : 'Chưa']]));
        }).catch(() => {});
        return S.panel('Domain', [box, h('div.btn-row',
          S.btn('Kiểm tra domain', async () => {
            const v = await S.ask('Kiểm tra domain', [{ key: 'domain', label: 'Tên domain', placeholder: 'congty.local' }], 'Kiểm tra');
            if (!v) return;
            const r = await S.op('domain.check', { domain: v.domain });
            if (r) S.toast(`Tìm thấy ${list(r.Records).length} máy chủ domain: ${list(r.Records).map((x) => x.NameTarget).join(', ')}`);
          }, { kind: 'ghost', icon: 'search' }),
          !s.Joined ? S.btn('Join domain…', async () => {
            const v = await S.ask('Join domain', [
              { key: 'domain', label: 'Tên domain', placeholder: 'congty.local' },
              { key: 'user', label: 'Tài khoản có quyền join', placeholder: 'CONGTY\\admin' },
              { key: 'password', label: 'Mật khẩu', type: 'password' },
              { key: 'ou', label: 'OU (tùy chọn)', placeholder: 'OU=Computers,DC=congty,DC=local' }], 'Join domain', 'Mật khẩu không được lưu. Cần khởi động lại sau khi join.');
            if (v) await S.op('domain.join', v, (m) => m);
          }, { kind: 'ghost' }) : S.btn('Rời domain…', async () => {
            const v = await S.ask('Rời domain', [{ key: 'user', label: 'Tài khoản domain' }, { key: 'password', label: 'Mật khẩu', type: 'password' }], 'Rời domain', 'Máy sẽ về WORKGROUP. Hãy chắc chắn bạn biết mật khẩu một tài khoản Administrator cục bộ.');
            if (v) await S.op('domain.leave', v, (m) => m);
          }, { kind: 'danger-ghost' }))]);
      }
      load();
    },
  };
})(window.SAI);
