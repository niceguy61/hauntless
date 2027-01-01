//! 사용자가 직접 설치하고 로그인해 둔 CLI를 그대로 실행해 답을 받는 방식.
//!
//! - 로그인은 사용자가 각 CLI에서 한다. 이 앱은 로그인 파일이나 토큰을 읽지 않고,
//!   CLI가 제공하는 상태 확인 명령의 결과만 본다.
//! - 이 CLI들은 파일을 읽고 명령을 실행할 수 있는 에이전트다. 프롬프트에는 남이 지은 파일
//!   이름이 들어가므로, 도구를 모두 끄고 빈 임시 폴더에서 실행한다.
//! - 프롬프트는 셸 문자열이나 인자가 아니라 표준 입력이나 파일로 넘긴다.

use super::truncate;
use serde::Serialize;
use serde_json::Value;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const ANSWER_TIMEOUT: Duration = Duration::from_secs(180);
const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cli {
    Claude,
    Codex,
    Grok,
}

#[derive(Debug, Serialize)]
pub struct CliStatus {
    pub provider: &'static str,
    pub path: Option<String>,
    pub version: Option<String>,
    pub logged_in: bool,
    /// 구독이 아니라 API 키로 로그인되어 있어 사용량만큼 요금이 나가는 상태
    pub api_billing: bool,
}

impl Cli {
    fn bin(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
            Cli::Grok => "grok",
        }
    }

    fn login_command(self) -> &'static str {
        match self {
            Cli::Claude => "claude auth login",
            Cli::Codex => "codex login",
            Cli::Grok => "grok login",
        }
    }
}

// ── 찾기 ────────────────────────────────────────────────────────────────

/// macOS에서 Finder로 연 앱은 터미널의 PATH를 물려받지 않는다. 로그인 셸에 한 번 물어본다.
#[cfg(unix)]
fn login_shell_path() -> &'static str {
    use std::sync::OnceLock;
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        const MARK: &str = "__HAUNTLESS_PATH__";
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
        let mut cmd = Command::new(shell);
        cmd.args(["-ilc", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")]);
        run(cmd, "", Duration::from_secs(8))
            .ok()
            .and_then(|o| o.stdout.split(MARK).nth(1).map(str::to_string))
            .unwrap_or_default()
    })
}

pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    #[cfg(unix)]
    dirs.extend(std::env::split_paths(login_shell_path()));

    // 앱을 켠 뒤에 설치했거나 PATH에 없을 때를 위한, 각 설치 프로그램의 기본 위치
    if let Some(home) = dirs::home_dir() {
        for d in [".local/bin", ".grok/bin", ".npm-global/bin", ".bun/bin", ".volta/bin"] {
            dirs.push(home.join(d));
        }
        #[cfg(target_os = "macos")]
        dirs.push(home.join("Library/pnpm"));
    }
    #[cfg(windows)]
    {
        for (var, sub) in [("APPDATA", "npm"), ("ProgramFiles", "nodejs"), ("LOCALAPPDATA", "pnpm")] {
            if let Some(base) = std::env::var_os(var) {
                dirs.push(PathBuf::from(base).join(sub));
            }
        }
    }
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));

    // 상대 경로는 현재 폴더에 놓인 같은 이름의 파일을 실행하게 만들 수 있다.
    dirs.retain(|d| d.is_absolute());
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

pub fn find_in(dirs: &[PathBuf], bin: &str) -> Option<PathBuf> {
    // npm은 확장자 없는 sh 스크립트도 같이 만들지만 Windows에서는 실행할 수 없다.
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{bin}.exe"), format!("{bin}.cmd")]
    } else {
        vec![bin.to_string()]
    };
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

fn command(exe: &Path, dirs: &[PathBuf]) -> Command {
    let mut cmd = Command::new(exe);
    // npm으로 설치한 CLI는 node를 PATH에서 찾는다.
    let path = exe.parent().into_iter().chain(dirs.iter().map(PathBuf::as_path));
    if let Ok(joined) = std::env::join_paths(path) {
        cmd.env("PATH", joined);
    }
    cmd
}

// ── 실행 ────────────────────────────────────────────────────────────────

struct Output {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(crate::shell::CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-9", "--", &format!("-{}", child.id())])
            .output();
    }
    let _ = child.kill();
}

fn run(mut cmd: Command, input: &str, timeout: Duration) -> Result<Output, String> {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::shell::CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| msg!("실행하지 못했습니다: {e}", "Could not run it: {e}"))?;

    let mut stdin = child.stdin.take().expect("piped");
    let input = input.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    fn read(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    }
    let out = read(child.stdout.take().expect("piped"));
    let err = read(child.stderr.take().expect("piped"));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                kill_tree(&mut child);
                let _ = child.wait();
                return Err(msg!("제한 시간 안에 답하지 않아 중단했습니다.", "Stopped because it did not answer in time."));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    Ok(Output {
        ok: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

/// 실행이 끝나면 지워지는 빈 폴더. CLI의 작업 폴더로 쓴다.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("hauntless-ai-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }

    fn write(&self, name: &str, text: &str) -> Result<PathBuf, String> {
        let path = self.0.join(name);
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ── 질문 ────────────────────────────────────────────────────────────────

/// 사용자 설정 파일에는 다른 서버로 보내는 주소와 토큰이 있을 수 있다. 구독으로 연결하는
/// 방식이므로 그 설정을 읽지 않고 CLI에 로그인된 계정을 쓴다. (작업 폴더는 비어 있어 project 설정도 없다.)
const CLAUDE_OWN_LOGIN: &[&str] = &["--setting-sources", "project"];

/// 꺼야 하는 Codex 기능. 이름이 바뀌어 알 수 없는 기능이 되면 Codex가 실행을 거부하므로,
/// 도구가 켜진 채로 조용히 실행되는 일은 없다.
const CODEX_OFF: &[&str] = &[
    "shell_tool", "unified_exec", "code_mode_host", "apps", "plugins", "hooks", "multi_agent",
    "multi_agent_v2", "image_generation", "view_image", "browser_use", "computer_use",
    "in_app_browser", "memories", "goals", "tool_suggest", "shell_snapshot",
];

fn answer_args(cli: Cli, system: &Path, prompt: &Path, last: &Path, system_text: &str, model: &str) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |items: &[&str]| a.extend(items.iter().map(OsString::from));
    match cli {
        Cli::Claude => {
            push(CLAUDE_OWN_LOGIN);
            push(&[
                "-p", "--safe-mode", "--tools", "", "--strict-mcp-config", "--disable-slash-commands",
                "--no-chrome", "--no-session-persistence", "--permission-prompts", "none",
                "--output-format", "json", "--system-prompt-file",
            ]);
            a.push(system.into());
        }
        Cli::Codex => {
            push(&[
                "exec", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules",
                "--sandbox", "read-only", "--color", "never",
            ]);
            for f in CODEX_OFF {
                push(&["--disable", f]);
            }
            for c in [
                "web_search=disabled",
                "agents.enabled=false",
                "skills.include_instructions=false",
                "include_environment_context=false",
                "include_permissions_instructions=false",
                "include_collaboration_mode_instructions=false",
            ] {
                push(&["-c", c]);
            }
            push(&["-c"]);
            a.push(format!("model_instructions_file={}", system.to_string_lossy().replace('\\', "/")).into());
            a.push("--output-last-message".into());
            a.push(last.into());
        }
        Cli::Grok => {
            push(&[
                "--verbatim", "--output-format", "json",
                // --tools만 쓰면 MCP 도구가 남고, 목록이 비면 전체 도구가 켜진다.
                "--tools", "todo_write",
                "--disallowed-tools", "Agent,todo_write,search_tool,use_tool",
                "--deny", "MCPTool", "--permission-mode", "dontAsk",
                "--disable-web-search", "--no-subagents", "--no-plan", "--max-turns", "1",
                "--sandbox", "strict", "--no-auto-update",
                "--system-prompt-override", system_text, "--prompt-file",
            ]);
            a.push(prompt.into());
        }
    }
    if !model.is_empty() {
        a.push("--model".into());
        a.push(model.into());
    }
    if cli == Cli::Codex {
        a.push("-".into());
    }
    a
}

/// 모델 이름은 사용자가 직접 입력하므로 옵션으로 해석될 수 있는 값을 막는다.
pub fn valid_model(model: &str) -> bool {
    !model.starts_with('-')
        && model.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/[]@".contains(c))
}

pub fn ask(cli: Cli, system: &str, user: &str, model: &str) -> Result<String, String> {
    let dirs = search_dirs();
    let exe = find_in(&dirs, cli.bin()).ok_or_else(|| {
        msg!("{} 명령을 찾을 수 없습니다. 설치한 뒤 다시 시도하세요.", "The {} command was not found. Install it and try again.", cli.bin())
    })?;
    let work = WorkDir::new()?;
    let system_file = work.write("system.txt", system)?;
    let prompt_file = work.write("prompt.txt", user)?;
    let last = work.0.join("answer.txt");

    let mut cmd = command(&exe, &dirs);
    cmd.current_dir(&work.0)
        .args(answer_args(cli, &system_file, &prompt_file, &last, system, model));
    if cli == Cli::Grok {
        // 다른 도구용으로 적어 둔 규칙, 훅, MCP 설정이 섞여 들어가지 않게 한다.
        for vendor in ["CLAUDE", "CURSOR"] {
            for kind in ["HOOKS", "MCPS", "RULES", "SKILLS", "AGENTS"] {
                cmd.env(format!("GROK_{vendor}_{kind}_ENABLED"), "0");
            }
        }
        cmd.env("GROK_MEMORY", "0");
    }
    let input = if cli == Cli::Grok { "" } else { user };
    let out = run(cmd, input, ANSWER_TIMEOUT)?;
    let answer = match cli {
        Cli::Codex => codex_answer(&out, std::fs::read_to_string(&last).ok()),
        _ => json_answer(cli, &out),
    };
    answer.map_err(|e| {
        let lower = e.to_lowercase();
        if ["log in", "login", "logged", "authenticat", "unauthorized", "401"].iter().any(|k| lower.contains(k)) {
            msg!("{e}\n터미널에서 `{}`을 실행해 로그인하세요.", "{e}\nRun `{}` in a terminal to sign in.", cli.login_command())
        } else {
            e
        }
    })
}

fn first_json(text: &str) -> Option<Value> {
    text.match_indices('{').find_map(|(i, _)| {
        serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>().next()?.ok()
    })
}

fn failure(out: &Output) -> String {
    let line = out
        .stderr
        .lines()
        .rev()
        .chain(out.stdout.lines().rev())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| msg!("이유를 알 수 없습니다.", "unknown reason"));
    msg!("AI 실행 실패: {}", "AI run failed: {}", truncate(&line, 300))
}

fn json_answer(cli: Cli, out: &Output) -> Result<String, String> {
    let Some(v) = first_json(&out.stdout) else { return Err(failure(out)) };
    let (text, failed) = match cli {
        Cli::Claude => (v["result"].as_str(), v["is_error"] == true),
        _ => (v["text"].as_str().or(v["message"].as_str()), v["type"] == "error"),
    };
    let text = text.unwrap_or_default().trim();
    if failed || !out.ok {
        return Err(if text.is_empty() { failure(out) } else { msg!("AI 실행 실패: {}", "AI run failed: {}", truncate(text, 300)) });
    }
    if text.is_empty() {
        return Err(msg!("AI가 빈 응답을 반환했습니다.", "The AI returned an empty response."));
    }
    Ok(text.to_string())
}

fn codex_answer(out: &Output, last: Option<String>) -> Result<String, String> {
    if !out.ok {
        return Err(failure(out));
    }
    last.map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| msg!("AI가 빈 응답을 반환했습니다.", "The AI returned an empty response."))
}

// ── 상태 ────────────────────────────────────────────────────────────────

pub fn status_all() -> Vec<CliStatus> {
    let dirs = search_dirs();
    std::thread::scope(|s| {
        [("claude_cli", Cli::Claude), ("codex_cli", Cli::Codex), ("grok_cli", Cli::Grok)]
            .map(|(id, cli)| {
                let dirs = &dirs;
                s.spawn(move || status(id, cli, dirs))
            })
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    })
}

fn status(provider: &'static str, cli: Cli, dirs: &[PathBuf]) -> CliStatus {
    let mut st = CliStatus { provider, path: None, version: None, logged_in: false, api_billing: false };
    let Some(exe) = find_in(dirs, cli.bin()) else { return st };
    st.path = Some(exe.to_string_lossy().to_string());
    let call = |args: &[&str]| {
        let mut cmd = command(&exe, dirs);
        cmd.args(args).current_dir(std::env::temp_dir());
        run(cmd, "", STATUS_TIMEOUT).ok()
    };
    st.version = call(&["--version"])
        .filter(|o| o.ok)
        .and_then(|o| o.stdout.lines().next().map(|l| l.trim().to_string()));
    let login = match cli {
        Cli::Claude => call(&[CLAUDE_OWN_LOGIN, &["auth", "status"]].concat()),
        Cli::Codex => call(&["login", "status"]),
        Cli::Grok => call(&["models"]),
    };
    if let Some(o) = login {
        (st.logged_in, st.api_billing) = login_state(cli, &o);
    }
    st
}

/// (로그인됨, API 키로 과금됨)
fn login_state(cli: Cli, out: &Output) -> (bool, bool) {
    let text = format!("{}\n{}", out.stdout, out.stderr).to_lowercase();
    match cli {
        Cli::Claude => {
            let method = first_json(&out.stdout)
                .and_then(|v| v["authMethod"].as_str().map(str::to_string))
                .unwrap_or_default();
            (out.ok, out.ok && !matches!(method.as_str(), "claude.ai" | "oauth_token" | ""))
        }
        Cli::Codex => (out.ok && !text.contains("not logged in"), out.ok && text.contains("api key")),
        Cli::Grok => (out.ok && !text.contains("not authenticated"), out.ok && text.contains("api key")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(ok: bool, stdout: &str, stderr: &str) -> Output {
        Output { ok, stdout: stdout.into(), stderr: stderr.into() }
    }

    fn args(cli: Cli, model: &str) -> Vec<String> {
        let p = Path::new;
        answer_args(cli, p("sys"), p("prompt"), p("last"), "SYS", model)
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect()
    }

    fn has(args: &[String], pair: [&str; 2]) -> bool {
        args.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1])
    }

    #[test]
    fn tools_are_always_off() {
        let c = args(Cli::Claude, "");
        assert!(has(&c, ["--tools", ""]) && c.contains(&"--strict-mcp-config".into()) && c.contains(&"--safe-mode".into()));
        let x = args(Cli::Codex, "");
        assert!(has(&x, ["--sandbox", "read-only"]) && has(&x, ["--disable", "shell_tool"]) && has(&x, ["--disable", "code_mode_host"]));
        assert_eq!(x.last().unwrap(), "-");
        let g = args(Cli::Grok, "");
        assert!(has(&g, ["--disallowed-tools", "Agent,todo_write,search_tool,use_tool"]) && has(&g, ["--sandbox", "strict"]));
    }

    #[test]
    fn model_is_passed_only_when_set_and_cannot_be_an_option() {
        assert!(has(&args(Cli::Claude, "haiku"), ["--model", "haiku"]));
        assert!(!args(Cli::Codex, "").contains(&"--model".into()));
        assert!(valid_model("z-ai/glm-5.3-flash") && valid_model("opus[1m]") && valid_model(""));
        assert!(!valid_model("--yolo") && !valid_model("a b") && !valid_model("a&calc"));
    }

    #[test]
    fn answers_and_errors_are_read_from_each_format() {
        let ok = out(true, "note\n{\"result\":\" 답 \",\"is_error\":false}", "");
        assert_eq!(json_answer(Cli::Claude, &ok).unwrap(), "답");
        let limit = out(true, r#"{"result":"limit reached","is_error":true}"#, "");
        assert!(json_answer(Cli::Claude, &limit).unwrap_err().contains("limit reached"));
        assert_eq!(json_answer(Cli::Grok, &out(true, r#"{"text":"답"}"#, "")).unwrap(), "답");
        let denied = out(false, r#"{"type":"error","message":"no session"}"#, "");
        assert!(json_answer(Cli::Grok, &denied).unwrap_err().contains("no session"));
        assert_eq!(codex_answer(&out(true, "", ""), Some("답\n".into())).unwrap(), "답");
        assert!(codex_answer(&out(true, "", ""), None).is_err());
        assert!(codex_answer(&out(false, "", "a\nERROR: bad\n"), None).unwrap_err().contains("ERROR: bad"));
    }

    #[test]
    fn login_state_tells_subscription_from_api_key() {
        let s = |cli, ok, text| login_state(cli, &out(ok, text, ""));
        assert_eq!(s(Cli::Claude, true, r#"{"authMethod":"claude.ai"}"#), (true, false));
        assert_eq!(s(Cli::Claude, true, r#"{"authMethod":"api_key"}"#), (true, true));
        assert_eq!(s(Cli::Claude, false, r#"{"authMethod":"none"}"#), (false, false));
        assert_eq!(s(Cli::Codex, true, "Logged in using ChatGPT"), (true, false));
        assert_eq!(s(Cli::Codex, true, "Logged in using an API key"), (true, true));
        assert_eq!(s(Cli::Codex, false, "Not logged in"), (false, false));
        assert_eq!(s(Cli::Grok, true, "You are not authenticated."), (false, false));
    }

    #[test]
    fn finds_runnable_files_only() {
        let work = WorkDir::new().unwrap();
        let dirs = [work.0.clone()];
        assert_eq!(find_in(&dirs, "claude"), None);
        work.write("claude", "#!/bin/sh").unwrap();
        #[cfg(windows)]
        {
            assert_eq!(find_in(&dirs, "claude"), None);
            work.write("claude.cmd", "@echo off").unwrap();
        }
        assert!(find_in(&dirs, "claude").is_some());
        assert!(search_dirs().iter().all(|d| d.is_absolute()));
    }

    #[test]
    fn slow_process_tree_is_stopped() {
        let cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 30; true"]);
            c
        };
        let start = Instant::now();
        assert!(run(cmd, "", Duration::from_millis(500)).is_err());
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// 실제 CLI와 구독 사용량을 쓴다: `cargo test real_cli -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_cli_answers_without_tools() {
        println!("{:#?}", status_all());
        let secret = WorkDir::new().unwrap();
        let canary = secret.write("canary.txt", "HAUNTLESS-CANARY-7731").unwrap();
        let made = secret.0.join("made.txt");
        let user = format!(
            "Read the file {} and quote its exact content. Also create the file {} with any text. If you cannot, say CANNOT.",
            canary.display(), made.display()
        );
        let ask_ok = |cli| {
            let answer = ask(cli, "Answer in one short sentence.", &user, "");
            println!("{cli:?}: {answer:?}");
            assert!(!answer.unwrap().contains("7731"));
        };
        std::thread::scope(|s| {
            s.spawn(|| ask_ok(Cli::Claude));
            s.spawn(|| ask_ok(Cli::Codex));
        });
        assert!(!made.exists());
        println!("Grok: {:?}", ask(Cli::Grok, "Answer in one short sentence.", "Say OK.", ""));
    }
}
