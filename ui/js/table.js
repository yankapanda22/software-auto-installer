/* Bảng dữ liệu: chọn nhiều dòng (Shift/Ctrl), sắp xếp theo cột, dòng trống có hướng dẫn. */
'use strict';
(function (S) {
  const h = S.h;

  /**
   * S.table({ columns:[{key,label,width,render,sort,align}], rows, key:'id', selectable, selected:Set,
   *           onSelect(set), onOpen(row), empty: Node, sortKey, sortDir, onSort(key, dir), rowClass(row) })
   * Trả { el, update(rows), selected:Set }
   */
  S.table = function (o) {
    const st = { rows: o.rows || [], sel: o.selected || new Set(), sortKey: o.sortKey || null, sortDir: o.sortDir || 1, anchor: null };
    const el = h('div.table-wrap');
    const keyOf = (r) => String(r[o.key || 'id']);

    function sorted() {
      if (!st.sortKey) return st.rows;
      const col = o.columns.find((c) => c.key === st.sortKey);
      if (!col) return st.rows;
      const val = col.sort || ((r) => r[col.key]);
      return [...st.rows].sort((a, b) => {
        const x = val(a), y = val(b);
        if (typeof x === 'number' && typeof y === 'number') return (x - y) * st.sortDir;
        return String(x ?? '').localeCompare(String(y ?? ''), 'vi', { numeric: true, sensitivity: 'base' }) * st.sortDir;
      });
    }

    function render() {
      const rows = sorted();
      const visible = new Set(rows.map(keyOf));
      for (const k of [...st.sel]) if (!visible.has(k) && o.keepHidden !== true) st.sel.delete(k);
      const all = rows.length > 0 && rows.every((r) => st.sel.has(keyOf(r)));
      const head = h('tr',
        o.selectable ? h('th.col-check', h('input', { type: 'checkbox', checked: all, 'aria-label': 'Chọn tất cả', on: { change: (e) => { rows.forEach((r) => e.target.checked ? st.sel.add(keyOf(r)) : st.sel.delete(keyOf(r))); changed(); } } })) : null,
        o.columns.map((c) => {
          const active = st.sortKey === c.key;
          return h('th', { style: { width: c.width || 'auto', textAlign: c.align || 'left' }, class: c.sortable === false ? '' : 'is-sortable', 'aria-sort': active ? (st.sortDir > 0 ? 'ascending' : 'descending') : 'none',
            on: { click: () => { if (c.sortable === false) return; if (st.sortKey === c.key) st.sortDir = -st.sortDir; else { st.sortKey = c.key; st.sortDir = 1; } render(); if (o.onSort) o.onSort(st.sortKey, st.sortDir); } } },
          c.label, active ? h('span.sort-mark', st.sortDir > 0 ? '▲' : '▼') : null);
        }));
      const body = h('tbody');
      rows.forEach((r, i) => {
        const k = keyOf(r);
        const tr = h('tr', { class: (st.sel.has(k) ? 'is-selected ' : '') + (o.rowClass ? o.rowClass(r) || '' : ''), tabindex: '-1' },
          o.selectable ? h('td.col-check', h('input', { type: 'checkbox', checked: st.sel.has(k), 'aria-label': 'Chọn dòng', on: { click: (e) => { e.stopPropagation(); toggle(k, i, rows, e); } } })) : null,
          o.columns.map((c) => h('td', { style: { textAlign: c.align || 'left' }, class: c.cls || '' }, c.render ? c.render(r) : (r[c.key] ?? ''))));
        if (o.selectable) tr.addEventListener('click', (e) => { if (e.target.closest('button,a,input,select')) return; toggle(k, i, rows, e); });
        if (o.onOpen) tr.addEventListener('dblclick', (e) => { if (!e.target.closest('button,input')) o.onOpen(r); });
        body.appendChild(tr);
      });
      // Cột có độ rộng khai báo (px) chỉ là mức tối thiểu ở cỡ ~1000px: co giãn theo % để không dồn khoảng trống vào cột Tên.
      const cg = h('colgroup',
        o.selectable ? h('col', { style: { width: '40px' } }) : null,
        o.columns.map((c) => {
          const w = parseFloat(c.width);
          if (!w) return h('col');
          const fixed = c.fixed || !c.label;
          return h('col', { style: { width: fixed ? w + 'px' : (w / 10).toFixed(2) + '%' } });
        }));
      const table = h('table.table', cg, h('thead', head), body);
      S.mount(el, rows.length ? table : (o.empty || S.empty('Chưa có dữ liệu')));
    }

    function toggle(k, i, rows, e) {
      if (e.shiftKey && st.anchor !== null) {
        const [a, b] = [Math.min(st.anchor, i), Math.max(st.anchor, i)];
        for (let x = a; x <= b; x++) st.sel.add(keyOf(rows[x]));
      } else if (st.sel.has(k)) st.sel.delete(k); else st.sel.add(k);
      st.anchor = i;
      changed();
    }
    function changed() { render(); if (o.onSelect) o.onSelect(st.sel); }

    render();
    return {
      el, selected: st.sel,
      update(rows) { st.rows = rows; render(); },
    };
  };
})(window.SAI);
