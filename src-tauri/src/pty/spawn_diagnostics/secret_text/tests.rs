use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

#[test]
fn mask_text_hides_the_value_after_a_secret_name() {
    for (text, masked) in [
        (
            "codex --api-key abc -m x",
            "codex --api-key <redacted> -m x",
        ),
        (
            "codex --api-key=abc -m x",
            "codex --api-key=<redacted> -m x",
        ),
        (
            "OPENAI_API_KEY=abc codex",
            "OPENAI_API_KEY=<redacted> codex",
        ),
        (
            r#"{"apiKey": "a b", "x": 1}"#,
            r#"{"apiKey": "<redacted>", "x": 1}"#,
        ),
        (r#"-c auth=\"abc\" -m x"#, r#"-c auth=\"<redacted>" -m x"#),
        (
            "Authorization: Bearer abc.def ok",
            "Authorization: <redacted> ok",
        ),
        ("--password 'a b' end", "--password '<redacted>' end"),
        (r"--password a\b;c,d end", "--password <redacted> end"),
        ("--password 1234,abc end", "--password <redacted> end"),
        ("--password ;abc end", "--password <redacted> end"),
        (
            "GET /v1?key=abc&alt=json",
            "GET /v1?key=<redacted>&alt=json",
        ),
        ("--token=cl\u{e9} \u{e9}", "--token=<redacted> \u{e9}"),
        ("secret=", "secret="),
        ("--token", "--token"),
    ] {
        assert_eq!(mask_text(text), masked, "{text}");
    }
}

#[test]
fn mask_text_hides_a_word_that_is_a_known_key() {
    for key in [
        "sk-ant-abcdefgh.ijk",
        "ghp_abcdefghij",
        "ghr_abcdefghij",
        "ghs_abcdefghij",
        "ghu_abcdefghij",
        "gsk_abcdefghij",
        "hf_abcdefghij",
        "xai-abcdefghij",
        "github_pat_abcdefghij",
        "AIzaabcdefghij",
    ] {
        assert_eq!(
            mask_text(&format!("run ({key}) now")),
            "run (<redacted>) now"
        );
    }
}

#[test]
fn mask_text_keeps_what_is_not_a_secret() {
    for text in [
        "codex --model gpt-5.6-sol --max-tokens 8192 resume",
        r#"{"max_tokens":8192,"model":"m"}"#,
        "--api-key --model x",
        "PATH=/usr/bin:/bin task-force sk-short hf_model gsk_x",
        "the token is missing",
        "\u{e9}t\u{e9} \u{276F}",
    ] {
        assert_eq!(mask_text(text), text);
    }
}

#[test]
fn mask_arguments_hides_the_argument_after_a_secret_flag() {
    assert_eq!(
        mask_arguments(&args(&[
            "--api-key",
            "a b c",
            "--max-tokens",
            "8192",
            "--token",
            "--model",
            "m",
            "bash",
            "codex --api-key abc",
        ])),
        args(&[
            "--api-key",
            "<redacted>",
            "--max-tokens",
            "8192",
            "--token",
            "--model",
            "m",
            "bash",
            "codex --api-key <redacted>",
        ])
    );
}
