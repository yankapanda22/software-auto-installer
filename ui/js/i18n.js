/* Song ngữ Việt / English (Bilingual).
 * Nguồn là tiếng Việt; khi chọn English, mọi văn bản hiển thị (kể cả thông báo từ backend) được dịch ngay trên DOM
 * bằng từ điển window.SAI_EN (ui/js/i18n-en.js, sinh bởi tools/i18n-build.mjs). Chuỗi chưa có bản dịch giữ nguyên tiếng Việt.
 * Source text is Vietnamese; in English mode all rendered text (including backend messages) is translated on the DOM
 * using the window.SAI_EN dictionary. Untranslated strings fall back to Vietnamese. */
'use strict';
window.SAI = window.SAI || {};
(function (S) {
  const KEY = 'sai.lang';
  const attrs = ['title', 'placeholder', 'aria-label', 'alt'];
  const dict = Object.assign({ 'Chuyển ngôn ngữ Việt / English': 'Switch language: Vietnamese / English', 'Kho': 'Storage' }, window.SAI_EN || {});
  const manual = [
    [/(\d+) phút trước/g, '$1 min ago'], [/(\d+) giờ trước/g, '$1 h ago'], [/(\d+) ngày trước/g, '$1 days ago'],
    [/Phiên bản (\S+)/g, 'Version $1'], [/(\d+) mục\b/g, '$1 items'], [/ngày (\d{4}-)/g, 'date $1'],
  ];
  const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const patterns = Object.keys(dict).filter((k) => /\{\d+\}/.test(k)).sort((a, b) => b.length - a.length).map((k) => {
    const order = [];
    const src = esc(k).replace(/\\\{(\d+)\\\}/g, (_, n) => { order.push(Number(n)); return '([\\s\\S]*?)'; });
    return { re: new RegExp('^' + src + '$'), order, to: dict[k] };
  });

  const VI_RE = /[àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ]/i;
  const plain = Object.keys(dict).filter((k) => k.length >= 5 && !/\{\d+\}/.test(k) && k === k.trim()).sort((a, b) => b.length - a.length);
  let lang = 'vi';
  try { lang = localStorage.getItem(KEY) || (/^vi/i.test(navigator.language || '') ? 'vi' : 'en'); } catch (e) { /* bỏ qua */ }

  function tr(s) {
    if (!s) return s;
    if (dict[s] !== undefined) return dict[s];
    const m = /^(\s*)([\s\S]*?)(\s*)$/.exec(s);
    const core = m[2];
    if (!core) return s;
    if (dict[core] !== undefined) return m[1] + dict[core] + m[3];
    for (const p of patterns) {
      const x = p.re.exec(core);
      if (x) return m[1] + p.to.replace(/\{(\d+)\}/g, (_, n) => { const i = p.order.indexOf(Number(n)); const v = i >= 0 ? x[i + 1] : ''; return tr(v); }) + m[3];
    }
    if (core.includes(' · ')) { const parts = core.split(' · '); const t2 = parts.map((x) => tr(x)); if (t2.some((x, i) => x !== parts[i])) return m[1] + t2.join(' · ') + m[3]; }
    // Chuỗi ghép từ nhiều mảnh (vd. dữ liệu từ Windows + nhãn): dịch từng cụm đã biết, dài trước.
    let out = core, hit = false;
    for (const [re, to] of manual) if (re.test(out)) { out = out.replace(re, to); hit = true; }
    if (VI_RE.test(out)) for (const k of plain) { if (out.includes(k)) { out = out.split(k).join(dict[k]); hit = true; if (!VI_RE.test(out)) break; } }
    return hit ? m[1] + out + m[3] : s;
  }
  S.t = (s) => (lang === 'en' ? tr(s) : s);
  S.lang = () => lang;

  const textOrig = new WeakMap();   // node -> { vi, out }
  const attrOrig = new WeakMap();   // element -> { attr: { vi, out } }
  let busy = false;

  function doText(node) {
    const cur = node.nodeValue;
    let rec = textOrig.get(node);
    if (rec && rec.out !== cur) rec = null;          // nội dung đã bị code khác đổi: coi là gốc tiếng Việt mới
    const vi = rec ? rec.vi : cur;
    const out = lang === 'en' ? tr(vi) : vi;
    if (out !== cur) node.nodeValue = out;
    if (out !== vi) textOrig.set(node, { vi, out }); else textOrig.delete(node);
  }
  function doAttrs(el) {
    for (const a of attrs) {
      if (!el.hasAttribute(a)) continue;
      const cur = el.getAttribute(a);
      let all = attrOrig.get(el); if (!all) { all = {}; attrOrig.set(el, all); }
      let rec = all[a];
      if (rec && rec.out !== cur) rec = null;
      const vi = rec ? rec.vi : cur;
      const out = lang === 'en' ? tr(vi) : vi;
      if (out !== cur) el.setAttribute(a, out);
      all[a] = { vi, out };
    }
  }
  function walk(root) {
    if (!root) return;
    if (root.nodeType === 3) { doText(root); return; }
    if (root.nodeType !== 1) return;
    const tag = root.tagName;
    if (tag === 'SCRIPT' || tag === 'STYLE') return;
    doAttrs(root);
    for (let c = root.firstChild; c; c = c.nextSibling) walk(c);
  }
  function run(fn) { busy = true; try { fn(); } finally { busy = false; } }

  const obs = new MutationObserver((records) => {
    if (busy) return;
    run(() => {
      for (const r of records) {
        if (r.type === 'childList') r.addedNodes.forEach((n) => walk(n));
        else if (r.type === 'characterData') doText(r.target);
        else if (r.type === 'attributes') doAttrs(r.target);
      }
    });
    // Ghi nhận các thay đổi do chính mình tạo ra để không lặp.
    obs.takeRecords();
  });

  function apply() {
    document.documentElement.lang = lang;
    document.title = lang === 'en' ? 'Software Auto Installer 21' : 'Software Auto Installer 21';
    run(() => walk(document.body));
  }
  S.setLang = function (next) {
    lang = next === 'en' ? 'en' : 'vi';
    try { localStorage.setItem(KEY, lang); } catch (e) { /* bỏ qua */ }
    apply();
    if (S.renderSide) S.renderSide();
    S.pub('lang', lang);
  };
  S.toggleLang = () => S.setLang(lang === 'en' ? 'vi' : 'en');

  function start() {
    obs.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: attrs });
    apply();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})(window.SAI);
