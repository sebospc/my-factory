use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// Fields that hold a whole file's text: kept only as their size, since no guard needs the words to decide.
const FILE_TEXT_FIELDS: [&str; 4] = ["content", "old_string", "new_string", "new_source"];
const SECRET_WORDS: &str = "(?:key|token|secret|password|passwd|sig)";

/// Each rule keeps the part a guard reads (the command, flag, header or key name) and hides the value. The order
/// matters: whole secrets first (key blocks, known key shapes), so a later rule never leaves half of one behind.
static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----".to_owned(), "<redacted>"),
        (
            r"\b(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[abprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{30,})".to_owned(),
            "<redacted>",
        ),
        // user:password@ in any URL.
        (r#"(://[^\s/@:'"]+:)[^\s/@'"]+@"#.to_owned(), "${1}<redacted>@"),
        // Any Authorization scheme: Bearer, Basic, token, or none.
        (r#"(?i)(authorization\s*:\s*(?:[a-z]+\s+)?)[^\s'",}]+"#.to_owned(), "${1}<redacted>"),
        (r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{8,}".to_owned(), "${1}<redacted>"),
        // A header, YAML key or object field whose name ends in a secret word: "x-api-key: v", "password: v".
        (format!(r#"(?i)\b([a-z0-9_-]*{SECRET_WORDS}\s*:\s*)[^\s'",}}]+"#), "${1}<redacted>"),
        (format!(r#"(?i)("[^"\s]*{SECRET_WORDS}[^"\s]*"\s*:\s*)"[^"]*""#), "${1}\"<redacted>\""),
        (format!(r"(?i)('[^'\s]*{SECRET_WORDS}[^'\s]*'\s*:\s*)'[^']*'"), "${1}'<redacted>'"),
        // name=value whose name holds a secret word, after any non-word character: a query or form parameter, or
        // a .env line written as "password=v". A value may not start with "=", "<" or ">", as in code.
        (
            format!(r#"(?i)(^|[^a-z0-9_])([a-z0-9_.-]*{SECRET_WORDS}[a-z0-9_.-]*=)[^&\s#'";|)=<>][^&\s#'";|)]*"#),
            "${1}${2}<redacted>",
        ),
        (
            r#"(?i)(--?[a-z0-9_-]*(?:token|password|passwd|secret|api[-_]?key)[a-z0-9_-]*)(=|\s+)("[^"]*"|'[^']*'|[^\s;&|)]+)"#.to_owned(),
            "${1}${2}<redacted>",
        ),
        // -u user:password, as basic-auth clients take it.
        (r#"(\s(?:-u|--user)(?:\s+|=)?['"]?[^\s:'"]+:)[^\s'"]+"#.to_owned(), "${1}<redacted>"),
        // The MySQL clients take the password glued to -p; elsewhere -p is a port or a parent folder.
        (r#"(?i)(\b(?:mysql|mysqldump|mariadb)\b[^|;&\n]*?\s-p)[^\s'"]+"#.to_owned(), "${1}<redacted>"),
        // NAME=value. A value may not start with "=", "<" or ">", so "a==b", "x=>y" and "2>&1" in code stay.
        (
            r#"(^|[\s;&|(])([A-Za-z_][A-Za-z0-9_]*)=("[^"]*"|'[^']*'|[^\s;&|()=<>'"][^\s;&|)'"]*)"#.to_owned(),
            "${1}${2}=<redacted>",
        ),
    ]
    .into_iter()
    .filter_map(|(pattern, hidden)| Regex::new(&pattern).ok().map(|rule| (rule, hidden)))
    .collect()
});

/// Hides secrets in command or code text and keeps its shape, which is what the guards read.
#[must_use]
pub fn redact_text(text: &str) -> String {
    RULES.iter().fold(text.to_owned(), |text, (rule, hidden)| {
        rule.replace_all(&text, *hidden).into_owned()
    })
}

/// Redacts a `PreToolUse` hook input in place: file text becomes its size, every other string loses its secrets.
pub fn redact_hook(hook: &mut Value) {
    if let Some(input) = hook.get_mut("tool_input") {
        redact_value(input);
    }
}

fn redact_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = redact_text(text),
        Value::Array(items) => items.iter_mut().for_each(redact_value),
        Value::Object(fields) => {
            for (name, field) in fields.iter_mut() {
                match field {
                    Value::String(text) if FILE_TEXT_FIELDS.contains(&name.as_str()) => {
                        *text = format!("<redacted {} bytes>", text.len());
                    }
                    _ => redact_value(field),
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_rule_compiles() {
        assert_eq!(13, RULES.len());
    }

    #[test]
    fn secrets_in_urls_headers_keys_and_logins_go() {
        let cases = [
            (
                "fetch 'https://api.x.com/v1?api_key=abc123secret&q=1'",
                "fetch 'https://api.x.com/v1?api_key=<redacted>&q=<redacted>'",
            ),
            (
                "gitx clone https://user:hunter2pass@example.com/o/r.git",
                "gitx clone https://user:<redacted>@example.com/o/r.git",
            ),
            (
                "dbx postgres://u:hunter2pass@db/x",
                "dbx postgres://u:<redacted>@db/x",
            ),
            (
                "fetch -u admin:hunter2pass https://h",
                "fetch -u admin:<redacted> https://h",
            ),
            (
                "fetch -H 'x-api-key: abc123zz' -H 'X-Auth-Token: t0k'",
                "fetch -H 'x-api-key: <redacted>' -H 'X-Auth-Token: <redacted>'",
            ),
            (
                "fetch -H 'Authorization: token abc123zz'",
                "fetch -H 'Authorization: token <redacted>'",
            ),
            (
                "fetch -H 'Authorization: Basic YWRtaW4='",
                "fetch -H 'Authorization: Basic <redacted>'",
            ),
            (
                "mysql -u root -phunter2pass db",
                "mysql -u root -p<redacted> db",
            ),
            (
                "echo '{\"password\": \"hunter2pass\"}' | post",
                "echo '{\"password\": \"<redacted>\"}' | post",
            ),
            (
                "cat <<EOF\nuser: me\npassword: hunter2pass\nEOF",
                "cat <<EOF\nuser: me\npassword: <redacted>\nEOF",
            ),
            (
                "printf '-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n-----END RSA PRIVATE KEY-----' > k",
                "printf '<redacted>' > k",
            ),
            (
                "mkdir -p a/b && tarx -p2222 h",
                "mkdir -p a/b && tarx -p2222 h",
            ),
        ];
        for (raw, redacted) in cases {
            assert_eq!(redacted, redact_text(raw), "{raw}");
        }
    }

    #[test]
    fn a_secret_named_after_a_quote_or_in_single_quotes_goes() {
        let cases = [
            (
                "echo \"password=hunter2pass\" > .env",
                "echo \"password=<redacted>\" > .env",
            ),
            (
                "fetch -d 'client_secret=hunter2pass&grant=x'",
                "fetch -d 'client_secret=<redacted>&grant=<redacted>'",
            ),
            (
                "py -c \"d = {'password': 'hunter2pass'}\"",
                "py -c \"d = {'password': '<redacted>'}\"",
            ),
            (
                "if (tokenCount==3 && apiKey=>1) {}",
                "if (tokenCount==3 && apiKey=>1) {}",
            ),
        ];
        for (raw, redacted) in cases {
            assert_eq!(redacted, redact_text(raw), "{raw}");
        }
        for raw in [
            "json={'password': 'hunter2pass'}",
            "DB_PASSWORD=hunter2pass",
            "x='api_token=hunter2pass'",
        ] {
            assert!(!redact_text(raw).contains("hunter2pass"), "{raw}");
        }
    }

    #[test]
    fn secrets_go_and_command_shape_stays() {
        let cases = [
            (
                "API_KEY=abc123 python3 run.py",
                "API_KEY=<redacted> python3 run.py",
            ),
            (
                "export TOKEN='x y'; env A=\"q\" cmd",
                "export TOKEN=<redacted>; env A=<redacted> cmd",
            ),
            (
                "fetch -H 'Authorization: Bearer abcdefgh12' --api-key=zz",
                "fetch -H 'Authorization: Bearer <redacted>' --api-key=<redacted>",
            ),
            (
                "gh --token ghp_aaaaaaaaaaaaaaaaaaaaaaaa x",
                "gh --token <redacted> x",
            ),
            ("echo sk-ant-api03-aaaaaaaaaaaaaaaa", "echo <redacted>"),
            (
                "rm -rf /tmp/x 2>&1 && git -c user.name=me log",
                "rm -rf /tmp/x 2>&1 && git -c user.name=me log",
            ),
            ("if (a==b) { f(x=>x) }", "if (a==b) { f(x=>x) }"),
        ];
        for (raw, redacted) in cases {
            assert_eq!(redacted, redact_text(raw), "{raw}");
        }
    }

    #[test]
    fn file_text_keeps_only_its_size_and_paths_stay() {
        let mut hook = json!({"tool_name": "MultiEdit", "cwd": "/w", "tool_input": {
            "file_path": "/w/a.rs",
            "edits": [{"old_string": "abc", "new_string": "TOKEN=s3cret"}],
            "content": "hello"
        }});
        redact_hook(&mut hook);
        assert_eq!(
            json!({"tool_name": "MultiEdit", "cwd": "/w", "tool_input": {
                "file_path": "/w/a.rs",
                "edits": [{"old_string": "<redacted 3 bytes>", "new_string": "<redacted 12 bytes>"}],
                "content": "<redacted 5 bytes>"
            }}),
            hook
        );
    }
}
