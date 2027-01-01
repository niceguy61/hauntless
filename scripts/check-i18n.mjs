// 화면 문구의 번역 누락을 찾는다. `npm run build`와 릴리스 빌드에서 함께 실행된다.
//
//   npm run check:i18n
//
// - src/**: 번역 파일(i18n.tsx) 밖의 문자열이나 JSX에 한글이 있으면 실패
// - i18n.tsx: 한국어와 영어의 키와 자리표시자({n})가 다르거나, 영어 문구에 한글이 있거나,
//   코드에서 쓰는 키가 없으면 실패
// - src-tauri/src/**: 한글 문자열이 영어와 짝을 이루지 않으면 실패
//   (`msg!("한국어", "English")`, `tr(lang, "한국어", "English")`처럼 바로 뒤에 영어 문자열을 둔다)
// - 창 제목과 index.html에 한글이 있으면 실패
//
// 번역 대상이 아닌 Rust 줄에는 `// i18n-ok`를 붙인다.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const HANGUL = /[\u1100-\u11ff\u3130-\u318f\uac00-\ud7a3]/;
const problems = [];
const report = (file, line, msg) =>
  problems.push(`${path.relative(root, file).replaceAll("\\", "/")}:${line}  ${msg}`);
const files = (dir, ext) =>
  fs
    .readdirSync(path.join(root, dir), { recursive: true })
    .filter((f) => ext.test(f))
    .map((f) => path.join(root, dir, f));

// ── 화면 코드 ───────────────────────────────────────────────────────────
const dictFile = path.join(root, "src/i18n.tsx");
const dicts = {};
const used = [];
for (const file of files("src", /\.tsx?$/)) {
  const src = ts.createSourceFile(file, fs.readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true);
  const lineOf = (n) => src.getLineAndCharacterOfPosition(n.getStart()).line + 1;
  const visit = (node) => {
    if (
      file === dictFile &&
      ts.isVariableDeclaration(node) &&
      ["ko", "en"].includes(node.name.getText()) &&
      node.initializer &&
      ts.isObjectLiteralExpression(node.initializer)
    ) {
      const dict = (dicts[node.name.getText()] = new Map());
      for (const p of node.initializer.properties) {
        if (dict.has(p.name.text)) report(file, lineOf(p), `키가 두 번 있습니다: ${p.name.text}`);
        dict.set(p.name.text, { text: p.initializer.text ?? "", line: lineOf(p) });
      }
      return;
    }
    const text =
      ts.isStringLiteralLike(node) || ts.isJsxText(node) || ts.isTemplateHead(node) ||
      ts.isTemplateMiddle(node) || ts.isTemplateTail(node)
        ? node.text
        : null;
    if (text && HANGUL.test(text)) report(file, lineOf(node), `번역 파일 밖의 한글: ${text.trim()}`);
    if (ts.isCallExpression(node)) {
      const name = node.expression.getText();
      const arg = name === "t" ? node.arguments[0] : name === "translate" ? node.arguments[1] : null;
      const collect = (a) => {
        if (!a) return;
        if (ts.isConditionalExpression(a)) [a.whenTrue, a.whenFalse].forEach(collect);
        else if (ts.isStringLiteralLike(a)) used.push([file, lineOf(a), a.text, false]);
        else if (ts.isTemplateExpression(a)) used.push([file, lineOf(a), a.head.text, true]);
      };
      collect(arg);
    }
    ts.forEachChild(node, visit);
  };
  visit(src);
}

const { ko, en } = dicts;
if (!ko || !en) throw new Error("i18n.tsx에서 ko, en 사전을 찾지 못했습니다.");
const slots = (s) => [...new Set([...s.matchAll(/\{(\w+)/g)].map((m) => m[1]))].sort().join();
for (const [key, v] of ko) {
  const e = en.get(key);
  if (!e) report(dictFile, v.line, `영어 번역이 없습니다: ${key}`);
  else if (slots(v.text) !== slots(e.text)) report(dictFile, e.line, `자리표시자가 다릅니다: ${key}`);
}
for (const [key, v] of en) {
  if (!ko.has(key)) report(dictFile, v.line, `한국어 문구가 없습니다: ${key}`);
  // 언어 이름은 그 언어로 적는다.
  if (HANGUL.test(v.text) && key !== "settings.language.ko")
    report(dictFile, v.line, `영어 문구에 한글이 있습니다: ${key}`);
}
for (const [file, line, key, prefix] of used)
  if (prefix ? ![...ko.keys()].some((k) => k.startsWith(key)) : !ko.has(key))
    report(file, line, `없는 번역 키: ${key}`);

// ── Rust ────────────────────────────────────────────────────────────────
/** 주석을 건너뛰고 문자열만 [시작, 끝, 내용]으로 모은다. */
function rustStrings(src) {
  const out = [];
  let i = 0;
  while (i < src.length) {
    if (src.startsWith("//", i)) {
      const end = src.indexOf("\n", i);
      i = end < 0 ? src.length : end;
    } else if (src.startsWith("/*", i)) {
      const end = src.indexOf("*/", i + 2);
      i = end < 0 ? src.length : end + 2;
    } else if (src[i] === "'") {
      const ch = /^'(?:\\(?:u\{[^}]*\}|x..|.)|[^\\'])'/u.exec(src.slice(i, i + 14));
      i += ch ? ch[0].length : 1;
    } else {
      const raw = /^r(#*)"/.exec(src.slice(i, i + 8));
      if (raw && !/\w/.test(src[i - 1] ?? "")) {
        const close = `"${raw[1]}`;
        const from = i + raw[0].length;
        const end = src.indexOf(close, from);
        out.push([i, end + close.length, src.slice(from, end)]);
        i = end + close.length;
      } else if (src[i] === '"') {
        let j = i + 1;
        while (src[j] !== '"') j += src[j] === "\\" ? 2 : 1;
        out.push([i, j + 1, src.slice(i + 1, j)]);
        i = j + 1;
      } else i++;
    }
  }
  return out;
}

const rustSlots = (s) =>
  [...s.replaceAll("{{", "").matchAll(/\{([^}]*)\}/g)].map((m) => m[1]).sort().join();
for (const file of files("src-tauri/src", /\.rs$/)) {
  const src = fs.readFileSync(file, "utf8").split(/^#\[cfg\((?:test|all\(test)/m)[0];
  const lines = src.split("\n");
  const strings = rustStrings(src);
  strings.forEach(([start, end, text], n) => {
    if (!HANGUL.test(text)) return;
    const line = src.slice(0, start).split("\n").length;
    if (lines[line - 1].includes("i18n-ok")) return;
    const next = strings[n + 1];
    // 한국어 문자열 바로 뒤의 인자가 영어 문자열이어야 한다(`&format!(`으로 감싼 것 포함).
    const gap = next && src.slice(end, next[0]);
    const paired = next && !HANGUL.test(next[2]) && /^(?:[^;"]*\))?\s*,\s*(?:&format!\(\s*)?$/.test(gap);
    if (!paired) report(file, line, `영어 짝이 없는 한글: ${text.slice(0, 60)}`);
    else if (rustSlots(text) !== rustSlots(next[2]))
      report(file, line, `한국어와 영어의 자리표시자가 다릅니다: ${text.slice(0, 60)}`);
  });
}

// ── 창 제목 ─────────────────────────────────────────────────────────────
const conf = JSON.parse(fs.readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8"));
for (const w of conf.app.windows)
  if (HANGUL.test(w.title)) report(path.join(root, "src-tauri/tauri.conf.json"), 1, `창 제목의 한글: ${w.title}`);
const html = fs.readFileSync(path.join(root, "index.html"), "utf8").replace(/<!--[\s\S]*?-->/g, "");
if (HANGUL.test(html)) report(path.join(root, "index.html"), 1, "한글이 있습니다.");

if (problems.length) {
  console.error(`번역을 확인하세요 (${problems.length}건)\n${problems.join("\n")}`);
  process.exit(1);
}
console.log(`번역 확인: 화면 문구 ${ko.size}개, 누락 없음`);
