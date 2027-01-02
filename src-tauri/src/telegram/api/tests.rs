use super::*;

#[tokio::test]
async fn every_telegram_api_method_acquires_a_network_permit() {
    let network = OutboundNetwork::new_for_tests(1);
    for method in [
        TelegramApiMethod::SendMessage,
        TelegramApiMethod::GetUpdates,
        TelegramApiMethod::GetFile,
        TelegramApiMethod::DownloadFile,
        TelegramApiMethod::SendPhoto,
        TelegramApiMethod::SendDocument,
    ] {
        let permit = acquire_api_permit(&network, method).await.unwrap();
        assert_eq!(network.available_permits_for_tests(), 0);
        drop(permit);
        assert_eq!(network.available_permits_for_tests(), 1);
    }

    assert_eq!(
        network.acquired_labels_for_tests(),
        vec![
            "telegram.send_message",
            "telegram.get_updates",
            "telegram.get_file",
            "telegram.download_file",
            "telegram.send_photo",
            "telegram.send_document",
        ]
    );
}

/// Every method fails before the request leaves the machine. The real server
/// would answer "Not Found" or "Unauthorized" to this token instead.
#[tokio::test]
async fn no_telegram_api_method_reaches_the_real_server_in_tests() {
    let network = OutboundNetwork::new_for_tests(1);
    let (net, token) = (&network, "123456:FAKE_SECRET_TOKEN");
    let errors = [
        send_message(net, token, 7, "text").await.err(),
        get_updates(net, token, 0, 0).await.err(),
        get_file(net, token, "id").await.err(),
        download_file(net, token, "path").await.err(),
        send_photo(net, token, 7, vec![1], "a.png", "image/png", None)
            .await
            .err(),
        send_document(net, token, 7, vec![1], "a.txt", "text/plain", None)
            .await
            .err(),
    ];
    for (method, error) in errors.into_iter().enumerate() {
        let error = error.expect("the real server answered").to_string();
        assert!(
            error.contains("error sending request for url (https://api.telegram.org/"),
            "method {method}: {error}"
        );
        assert!(!error.contains(token), "method {method}: {error}");
    }
}

#[test]
fn send_photo_error_redacts_fake_token() {
    let fake_token = "123456:FAKE_SECRET_TOKEN";
    let error = telegram_request_error_message(&format!(
        "request failed for https://api.telegram.org/bot{fake_token}/sendPhoto"
    ));
    let AppError::Telegram(message) = error else {
        panic!("expected Telegram error");
    };
    assert!(!message.contains(fake_token));
    assert!(message.contains("/bot***/sendPhoto"));
}

#[test]
fn send_document_error_redacts_fake_token() {
    let fake_token = "123456:FAKE_SECRET_TOKEN";
    let error = telegram_request_error_message(&format!(
        "request failed for https://api.telegram.org/bot{fake_token}/sendDocument"
    ));
    let AppError::Telegram(message) = error else {
        panic!("expected Telegram error");
    };
    assert!(!message.contains(fake_token));
    assert!(message.contains("/bot***/sendDocument"));
}
