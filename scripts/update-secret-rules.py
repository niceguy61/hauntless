"""gitleaks 규칙(MIT)을 앱이 읽는 JSON으로 바꾼다. 규칙을 갱신할 때만 직접 실행한다.

  curl -fsSLo gitleaks.toml https://raw.githubusercontent.com/gitleaks/gitleaks/<tag>/config/gitleaks.toml
  curl -fsSLO https://raw.githubusercontent.com/gitleaks/gitleaks/<tag>/LICENSE   # gitleaks.toml 옆에 둔다
  python3 -I scripts/update-secret-rules.py gitleaks.toml <tag>

라이선스 전문도 JSON에 넣는다. 앱에 그대로 포함되므로 고지 조건을 지킬 수 있다.

- generic-api-key: 변수 이름만 보는 규칙이라 오탐이 많다. `.env`와 AI 도구 설정은 secrets.rs가 따로 본다.
- pkcs12-file: 내용이 아니라 파일 이름만 보는 규칙이다.
- flutterwave-public-key: 공개해도 되는 키다.
- "context": 값 자체에는 고유한 형식이 없고 주변 이름으로 추정하는 규칙. 화면에 "추정"으로 표시한다.
"""
import json, re, sys, tomllib
from pathlib import Path

SKIP = {"generic-api-key", "pkcs12-file", "flutterwave-public-key"}
# 접두사가 없거나, 공개해도 되는 값일 수 있는 규칙.
GUESS = {
    "curl-auth-header", "curl-auth-user", "freemius-secret-key", "hashicorp-tf-password", "jwt",
    "jwt-base64", "kubernetes-secret-yaml", "nuget-config-password", "sourcegraph-access-token",
    "sidekiq-secret", "sidekiq-sensitive-url", "microsoft-teams-webhook", "sentry-access-token",
}
WORDS = {"api": "API", "aws": "AWS", "gcp": "GCP", "id": "ID", "jwt": "JWT", "pat": "PAT", "npm": "npm",
         "pypi": "PyPI", "github": "GitHub", "gitlab": "GitLab", "openai": "OpenAI", "url": "URL",
         "digitalocean": "DigitalOcean", "oauth": "OAuth", "ci": "CI", "cicd": "CI/CD", "nuget": "NuGet",
         "sendgrid": "SendGrid", "huggingface": "Hugging Face", "yaml": "YAML", "tf": "Terraform",
         "newrelic": "New Relic", "launchdarkly": "LaunchDarkly", "planetscale": "PlanetScale",
         "rubygems": "RubyGems", "hubspot": "HubSpot", "mailchimp": "Mailchimp", "linkedin": "LinkedIn",
         "1password": "1Password", "sumologic": "Sumo Logic", "readme": "ReadMe"}



def rust(pattern):
    """Go는 반복이 아닌 `{`를 글자로 보지만 Rust는 오류로 본다."""
    return re.sub(r"(\\.)|\{(?!\d+(?:,\d*)?\})", lambda m: m[1] or r"\{", pattern, flags=re.S)


src, version = Path(sys.argv[1]), sys.argv[2]
conf = tomllib.loads(src.read_text("utf-8"))
rules = []
for r in conf["rules"]:
    if r["id"] in SKIP:
        continue
    out = {
        "label": " ".join(WORDS.get(w, w.capitalize()) for w in r["id"].split("-")),
        "regex": rust(r["regex"]),
        "keywords": [k.lower() for k in r.get("keywords", [])],
        "context": r["id"] in GUESS or r["regex"].removeprefix("(?i)").startswith(r"[\w.-]{0,50}?"),
    }
    for src_key, key in (("entropy", "entropy"), ("secretGroup", "group"), ("path", "path")):
        if src_key in r:
            out[key] = rust(r[src_key]) if key == "path" else r[src_key]
    for a in r.get("allowlists", []):
        key = "allow_match" if a.get("regexTarget") == "match" else "allow"
        out.setdefault(key, []).extend(map(rust, a.get("regexes", [])))
        assert a.get("regexTarget", "match") == "match", r["id"]
    rules.append(out)
allow = conf["allowlist"]
data = {
    "source": f"https://github.com/gitleaks/gitleaks/blob/{version}/config/gitleaks.toml (MIT)",
    "license": (src.parent / "LICENSE").read_text("utf-8"),
    "allow_paths": list(map(rust, allow["paths"])),
    "allow": list(map(rust, allow["regexes"])),
    "stopwords": allow["stopwords"],
    "rules": rules,
}
dst = Path(__file__).parent.parent / "src-tauri/resources/gitleaks-rules.json"
dst.parent.mkdir(exist_ok=True)
dst.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", "utf-8")
print(len(rules), "rules")
