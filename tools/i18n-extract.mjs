// Trích mọi chuỗi tiếng Việt trong giao diện, backend Rust và script để dịch sang tiếng Anh.
// Chạy: node tools/i18n-extract.mjs  -> tools/i18n-strings.json (chuỗi, {0} {1}... thay cho phần nội suy)
import fs from 'node:fs';
import path from 'node:path';
const root = path.resolve(import.meta.dirname, '..');
const VI = /[àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđÀÁẢÃẠĂẰẮẲẴẶÂẦẤẨẪẬÈÉẺẼẸÊỀẾỂỄỆÌÍỈĨỊÒÓỎÕỌÔỒỐỔỖỘƠỜỚỞỠỢÙÚỦŨỤƯỪỨỬỮỰỲÝỶỸỴĐ]/;
function walk(dir, exts, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) { if (!['target', 'node_modules', 'gen', 'tools'].includes(e.name)) walk(p, exts, out); }
    else if (exts.includes(path.extname(e.name))) out.push(p);
  }
  return out;
}
const found = new Map();
function add(s, isPs) {
  s = s.replace(/\\n/g, '\n').replace(/\\'/g, "'").replace(/\\"/g, '"').replace(/\\\\/g, '\\');
  if (!VI.test(s)) return;
  let i = 0;
  s = s.replace(/\$\{[^}]*\}/g, () => `{${i++}}`);           // JS template
  if (isPs) s = s.replace(/\$\{?[A-Za-z_]\w*\}?/g, () => `{${i++}}`);          // PowerShell $biến
  s = s.replace(/\{[a-z_][a-z0-9_]*(?::[^}]*)?\}|\{\}/gi, () => `{${i++}}`); // Rust format
  found.set(s, (found.get(s) || 0) + 1);
}
const rxJs = /'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)"|`((?:[^`\\]|\\.)*)`/g;
for (const f of [...walk(path.join(root, 'ui'), ['.js', '.html']), ...walk(path.join(root, 'src-tauri', 'src'), ['.rs']), ...walk(path.join(root, 'src-tauri', 'scripts'), ['.ps1'])]) {
  const src = fs.readFileSync(f, 'utf8');
  const rs = f.endsWith('.rs');
  const text = f.endsWith('.html') ? src.replace(/>([^<]+)</g, (m, t) => `>"${t.trim()}"<`) : src;
  for (const m of text.matchAll(rs ? /"((?:[^"\\]|\\.)*)"/g : rxJs)) add(m[1] ?? m[2] ?? m[3] ?? '', f.endsWith('.ps1'));
}
const list = [...found.keys()].sort();
fs.writeFileSync(path.join(root, 'tools', 'i18n-strings.json'), JSON.stringify(list, null, 1));
console.log('strings:', list.length, 'chars:', list.join('').length);

