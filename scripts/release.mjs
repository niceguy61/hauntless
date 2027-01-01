// 릴리스 빌드: 업데이터 키로 서명한 NSIS 설치 파일과 latest.json을 만든다.
//
//   npm run release                 빌드만 (target/release/bundle/release)
//   npm run release -- --publish    빌드한 뒤 GitHub 릴리스까지 생성
//   npm run release -- --notes a.md 릴리스 노트 파일 지정
//
// 서명 키는 AWS Parameter Store에서 읽는다(먼저 `aws sso login --profile <프로필>`).
// TAURI_SIGNING_PRIVATE_KEY가 이미 환경 변수에 있으면 그 값을 쓴다.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "niceguy61/hauntless";
// 이름이 바뀌기 전에 만든 경로다. 같은 키를 계속 써야 기존 설치본이 업데이트를 받는다.
const PARAM = "/ghostbuster/updater";
const REGION = process.env.GHOSTBUSTER_AWS_REGION ?? "ap-northeast-2";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const publish = args.includes("--publish");
const notesAt = args.indexOf("--notes");
const notesFile = notesAt >= 0 ? args[notesAt + 1] : null;

const fail = (msg) => {
  console.error(`\n✖ ${msg}`);
  process.exit(1);
};
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");
const run = (cmd, a) => execFileSync(cmd, a, { cwd: root, encoding: "utf8" }).trim();

if (process.platform !== "win32") fail("Windows에서만 실행할 수 있습니다.");
if (notesAt >= 0 && !(notesFile && fs.existsSync(notesFile)))
  fail("--notes 뒤에 있는 파일을 찾을 수 없습니다.");

const version = JSON.parse(read("src-tauri/tauri.conf.json")).version;
const others = {
  "package.json": JSON.parse(read("package.json")).version,
  "Cargo.toml": read("src-tauri/Cargo.toml").match(/^version = "(.+)"/m)?.[1],
};
for (const [file, v] of Object.entries(others))
  if (v !== version) fail(`버전이 다릅니다: tauri.conf.json ${version}, ${file} ${v}`);

const tag = `v${version}`;
if (publish) {
  if (!notesFile) fail("공개하려면 --notes로 릴리스 노트를 지정하세요.");
  if (run("git", ["status", "--porcelain"])) fail("커밋하지 않은 변경이 있습니다.");
  const head = run("git", ["rev-parse", "HEAD"]);
  // 주석 태그는 태그 객체와 커밋(^{}) 두 줄로 나온다.
  const tagged = run("git", ["ls-remote", "origin", `refs/tags/${tag}`, `refs/tags/${tag}^{}`]);
  if (!tagged.includes(head)) fail(`${tag} 태그를 현재 커밋에 만들고 먼저 push하세요.`);
}

function secret(name) {
  try {
    const out = execFileSync(
      "aws",
      ["ssm", "get-parameter", "--region", REGION, "--with-decryption",
        "--name", `${PARAM}/${name}`, "--output", "json"],
      { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] },
    );
    return JSON.parse(out).Parameter.Value.trim();
  } catch (e) {
    return fail(`AWS에서 ${PARAM}/${name}을 읽지 못했습니다.\n${e.stderr ?? e.message}`);
  }
}

const env = { ...process.env };
if (!env.TAURI_SIGNING_PRIVATE_KEY) {
  env.TAURI_SIGNING_PRIVATE_KEY = secret("private-key");
  env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD = secret("private-key-password");
}

const built = spawnSync(
  process.execPath,
  ["node_modules/@tauri-apps/cli/tauri.js", "build", "--config",
    JSON.stringify({ bundle: { createUpdaterArtifacts: true } })],
  { cwd: root, env, stdio: "inherit" },
);
if (built.status !== 0) fail("빌드에 실패했습니다.");

const name = `Hauntless_${version}_x64-setup.exe`;
const nsis = path.join(root, "src-tauri/target/release/bundle/nsis", name);
const out = path.join(root, "src-tauri/target/release/bundle/release");
fs.mkdirSync(out, { recursive: true });
const installer = path.join(out, name);
const manifest = path.join(out, "latest.json");
fs.copyFileSync(nsis, installer);
fs.writeFileSync(
  manifest,
  JSON.stringify(
    {
      version,
      notes: notesFile ? fs.readFileSync(notesFile, "utf8") : "",
      pub_date: new Date().toISOString(),
      platforms: {
        "windows-x86_64": {
          url: `https://github.com/${REPO}/releases/download/${tag}/${name}`,
          signature: fs.readFileSync(`${nsis}.sig`, "utf8").trim(),
        },
      },
    },
    null,
    2,
  ),
);
console.log(`\n✔ ${installer}\n✔ ${manifest}`);

if (publish) {
  // 두 파일이 모두 올라간 뒤에 공개되도록 draft로 만든 다음 공개로 바꾼다.
  const gh = (a) => execFileSync("gh", a, { cwd: root, stdio: "inherit" });
  gh(["release", "create", tag, installer, manifest, "--repo", REPO, "--verify-tag",
    "--draft", "--title", `Hauntless ${tag}`, "--notes-file", path.resolve(notesFile)]);
  gh(["release", "edit", tag, "--repo", REPO, "--draft=false", "--latest"]);
}
