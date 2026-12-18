// Gộp tools/en-*.json thành ui/js/i18n-en.js (từ điển Việt -> Anh). Chạy: node tools/i18n-build.mjs
import fs from 'node:fs';
import path from 'node:path';
const dir = import.meta.dirname;
const all = {};
for (const f of fs.readdirSync(dir).filter((n) => /^en-.*\.json$/.test(n)).sort()) Object.assign(all, JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8')));
const keys = JSON.parse(fs.readFileSync(path.join(dir, 'i18n-strings.json'), 'utf8'));
const miss = keys.filter((k) => !all[k]);
const bad = keys.filter((k) => all[k] && (k.match(/\{\d+\}/g) || []).sort().join() !== (all[k].match(/\{\d+\}/g) || []).sort().join());
console.log('keys', keys.length, 'translated', keys.length - miss.length, 'missing', miss.length, 'placeholder-mismatch', bad.length);
if (bad.length) console.log(bad.slice(0, 10));
const out = {}; for (const k of keys) if (all[k] && !bad.includes(k)) out[k] = all[k];
fs.writeFileSync(path.join(dir, '..', 'ui', 'js', 'i18n-en.js'),
  '/* Tự sinh bởi tools/i18n-build.mjs. Auto-generated: Vietnamese -> English dictionary. */\nwindow.SAI_EN = ' + JSON.stringify(out, null, 1) + ';\n');
