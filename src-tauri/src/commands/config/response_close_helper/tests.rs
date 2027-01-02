use super::*;

#[tokio::test]
async fn preview_reports_valid_broad_and_invalid_patterns() {
    let preview = |pattern: &str| preview_response_close_helper(pattern.to_string());

    let valid = preview("codebase-memory-mcp").await;
    assert_eq!(
        serde_json::to_value(&valid).expect("serialize the valid preview"),
        serde_json::json!({ "error": null, "broad": false })
    );

    let broad = preview(".*").await;
    assert_eq!(
        serde_json::to_value(&broad).expect("serialize the broad preview"),
        serde_json::json!({ "error": null, "broad": true })
    );

    let invalid = preview("(").await;
    assert!(!invalid.broad);
    let error = invalid.error.expect("an open group is invalid");
    assert!(error.contains("unclosed group"), "{error}");
}
